//! 目的：工作区的提交用例——把沙箱改写落成提交、落整棵树或增量、维护三条线各自的头、推送与归档标记。
//! 管：commit_locked 与 work_commit / work_commit_auto / work_commit_user / work_push 四个用例、`refs/agents/<agent>`（工作线）与 `refs/agents/<agent>/saves`（存档线）的读写、归档标记的写入与修剪。
//! 不管：三方比较的纯规则（domain::workstore）、目录布局与共享区落盘（ports::WorkStore）。
//! 联动：service.rs 提供锁、工作根与树物化；sync 与 lifecycle 会调用本文件的提交与锚点方法。

use super::*;
use crate::units::business::versions::api::{Change, ChangeKind};
use crate::units::business::versions::domain::workstore::MergePlan;

/// 目的：一次推送判定的全部事实——「有没有待推送的东西」只有一个口径。
/// 约束：`plan` 与 `conflicts` 互斥；`pending` 只在 `plan` 存在时可能非零。
#[allow(dead_code)]
pub(super) struct PushPlan {
    /// 目的：这次推送会落进主线的改动数（0 = 内容已与主线一致）。
    pub(super) pending: usize,
    /// 目的：这次推送会撞上的冲突（空 = 不冲突）。
    pub(super) conflicts: Vec<ConflictAt>,
    /// 目的：合并计划（有冲突时为 None）。
    pub(super) plan: Option<MergePlan>,
    /// 目的：工作线上还没进主线的提交条数。
    pub(super) unpushed: usize,
    /// 目的：工作线头与它的树。
    pub(super) work_id: Option<u64>,
    pub(super) mine: Tree,
    /// 目的：主线的头与树。
    pub(super) head: Option<u64>,
    pub(super) theirs: Tree,
}

impl VersionService {
    /// 目的：会话分支的引用名——一个会话一条独立提交线。
    pub(super) fn branch_ref(session: &str) -> String {
        format!("heads/{}", session)
    }

    /// 目的：会话分支的头与整棵树（未建分支 = `(None, 空树)`）。
    pub(super) fn branch_tree(
        &self,
        store: &Path,
        session: &str,
    ) -> Result<(Option<u64>, Tree), String> {
        let Some(r) = self.store.read_ref(store, &Self::branch_ref(session))? else {
            return Ok((None, Tree::new()));
        };
        match r.target {
            Some(id) => Ok((Some(id), Self::tree_of(self.store.as_ref(), store, id)?)),
            None => Ok((None, Tree::new())),
        }
    }

    /// 目的：把一条线的头挪到 `target`；引用不存在就建。
    /// 约束：只改 `target`。
    pub(super) fn set_line_head(
        &self,
        store: &Path,
        name: &str,
        kind: RefKind,
        target: Option<u64>,
    ) -> Result<(), String> {
        let mut r = self
            .store
            .read_ref(store, name)?
            .unwrap_or(Ref { kind, target: None });
        r.kind = kind;
        r.target = target;
        self.store.write_ref(store, name, &r)
    }

    /// 目的：推送成功后把沙箱里**没被本地改过**的路径快进到合并结果（与 git 的 checkout 同一语义）。
    /// 约束：沙箱与我的工作线头不一致的路径有未提交改动，一律不动，如实留给调用方。
    pub(super) fn fast_forward_sandbox(
        &self,
        store: &Path,
        sandbox: &Path,
        mine: &Tree,
        merged: &Tree,
    ) -> Result<(), String> {
        for (rel, hash) in merged {
            let local = self.store.scan_under(sandbox, rel, None)?.map(|v| v.hash);
            if local.as_deref() == Some(hash.as_str()) {
                continue;
            }
            if local.as_deref() != mine.get(rel).map(String::as_str) {
                continue;
            }
            self.store.copy_object_to_under(store, hash, sandbox, rel)?;
        }
        for (rel, hash) in mine {
            if merged.contains_key(rel) {
                continue;
            }
            let local = self.store.scan_under(sandbox, rel, None)?.map(|v| v.hash);
            if local.as_deref() != Some(hash.as_str()) {
                continue;
            }
            self.store.remove_under(sandbox, rel)?;
        }
        Ok(())
    }
}

impl VersionService {
    /// 目的：两条线最近的分叉提交（主的祖先链上、我的祖先链里离我最近的那个）。
    /// 返回：None = 没有共同祖先，分叉点按空树算。
    pub(super) fn merge_base(
        &self,
        store: &Path,
        mine: Option<u64>,
        theirs: Option<u64>,
    ) -> Result<Option<u64>, String> {
        let theirs_ancestors = self.head_ancestors(store, theirs)?;
        let mut cur = mine;
        while let Some(id) = cur {
            if theirs_ancestors.contains(&id) {
                return Ok(Some(id));
            }
            cur = self.store.read_commit(store, id)?.and_then(|c| c.parent);
        }
        Ok(None)
    }

    pub(super) fn work_commit_user(
        &self,
        work: &str,
        path: &str,
        bytes: &[u8],
        time: i64,
        _line: u64,
    ) -> Result<u64, String> {
        let rel = clean_rel(path)?;
        if rel.contains('/') {
            return Err(format!("用户投喂只收顶层文件名：{}", rel));
        }
        if bytes.len() as u64 > self.max_asset_bytes {
            return Err(render_oversize(
                &[(rel.clone(), bytes.len() as u64)],
                self.max_asset_bytes,
            ));
        }
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (head_id, tree) = self.head_tree(&store)?;
        let hash = content_hash(bytes);
        self.store.write_object(&store, &hash, bytes)?;
        let kind = if tree.contains_key(&rel) {
            ChangeKind::Modify
        } else {
            ChangeKind::Add
        };
        let id = self.reserve_id(&store)?;
        let changes = vec![Change {
            path: rel.clone(),
            kind,
            hash,
        }];
        let depth = self.next_depth(&store, head_id)?;
        let commit = Commit {
            id,
            parent: head_id,
            base: head_id.unwrap_or(0),
            author: "user".to_string(),
            session: String::new(),
            time,
            message: format!("用户投喂：{}", rel),
            changes: changes.clone(),
            tree: deltas_tree(&tree, &changes, depth),
            depth,
            source: Source::User,
            line: CommitLine::Main,
            sources: Vec::new(),
        };
        let pending = Pending::Commit {
            commit: Box::new(commit.clone()),
            index: None,
            line: CommitLine::Main,
        };
        self.store.write_pending(&store, &pending)?;
        let result =
            self.apply_commit_pending(work, &shared, &store, &commit, None, CommitLine::Main);
        self.settle(work, &shared, &store, result)?;
        Ok(id)
    }
}
