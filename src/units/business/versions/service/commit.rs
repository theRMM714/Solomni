//! 目的：工作区的提交用例——把沙箱改写落成提交、落整棵树或增量、维护三条线各自的头、推送与归档标记。
//! 管：commit_locked 与 work_commit / work_commit_auto / work_commit_user / work_push 四个用例、`refs/agents/<agent>`（工作线）与 `refs/agents/<agent>/saves`（存档线）的读写、归档标记的写入与修剪。
//! 不管：三方比较的纯规则（domain::workstore）、目录布局与共享区落盘（ports::WorkStore）。
//! 联动：service.rs 提供锁、工作根与树物化；sync 与 lifecycle 会调用本文件的提交与锚点方法。

use super::*;
use crate::units::business::versions::api::{Change, ChangeKind, CommitReport, CommitRequest};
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
    /// 目的：提交的唯一实现（调用方已持 gate、shared、store 锁并已恢复事务）。
    /// 约束：`line` 决定提交落到哪条线——主线会改共享区与 `refs/main`，存档线只写提交与 `refs/agents/<agent>/saves`。
    #[allow(clippy::too_many_arguments)]
    #[allow(dead_code)]
    pub(super) fn commit_locked(
        &self,
        work: &str,
        shared: &Path,
        store: &Path,
        sandbox: &Path,
        agent: &str,
        session: &str,
        req: &CommitRequest,
        source: Source,
        anchor: Option<CommitAnchor>,
        line: CommitLine,
    ) -> Result<CommitReport, String> {
        let msg = req.message.trim();
        if msg.is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        validate_paths(&req.paths)?;
        let shared = shared.to_path_buf();
        let store = store.to_path_buf();
        let sandbox = sandbox.to_path_buf();
        let (parent, tree) = match line {
            CommitLine::Main => self.head_tree(&store)?,
            CommitLine::Branch => self.branch_tree(&store, session)?,
        };
        let index: Index = match line {
            CommitLine::Main => self.store.read_index(&store, agent)?,
            // 工作线与存档线的基线都是它自己头上那一版：本地提交不做准入比较，只按点名路径落改动。
            CommitLine::Branch => tree.clone(),
        };
        // 沙箱里的文件全集（paths 里的文件夹据此展开）。
        let sandbox_files: BTreeSet<String> =
            self.sandbox_files(&store, &sandbox)?.into_iter().collect();
        // 存档线记的是**整棵沙箱快照**：回档要把沙箱铺回它当时的样子，只记调用方点名的路径会漏。
        let (want, missing) = match line {
            CommitLine::Main | CommitLine::Branch => {
                self.expand_forced(&sandbox, &sandbox_files, &req.paths)?
            }
        };
        if !missing.is_empty() {
            return Err(format!(
                "沙箱里没有这些路径（要删除共享区的文件请放进 deletes）：{}",
                missing.join("、")
            ));
        }
        let mut locals: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut oversize: Vec<(String, u64)> = Vec::new();
        for rel in want {
            let size = self
                .store
                .stat_under(&sandbox, &rel)?
                .ok_or_else(|| format!("沙箱里没有：{}", rel))?;
            if size > self.max_asset_bytes {
                oversize.push((rel, size));
                continue;
            }
            let scanned = self
                .store
                .scan_under(&sandbox, &rel, None)?
                .ok_or_else(|| format!("沙箱里没有：{}", rel))?;
            locals.insert(rel, Some(scanned.hash));
        }
        if !oversize.is_empty() {
            return Err(render_oversize(&oversize, self.max_asset_bytes));
        }
        for raw in &req.deletes {
            let rel = clean_rel(raw)?;
            if locals.contains_key(&rel) {
                return Err(format!("{} 同时出现在 paths 与 deletes 里", rel));
            }
            locals.insert(rel, None);
        }
        if locals.is_empty() {
            return Err("没有可提交的改动：paths 与 deletes 都是空的".to_string());
        }
        // 外部工作区的磁盘是真相：写共享区前要核对外部改动。
        if line == CommitLine::Main && self.places.is_external(&self.workspace_id(work)?) {
            self.reject_external_changes(&shared, &tree, &locals)?;
        }
        let plan = match plan_commit(&index, &tree, &locals) {
            Ok(p) => p,
            Err(conflicts) => return Err(render_conflicts(&conflicts)),
        };
        let mut changes = plan.changes;
        if changes.is_empty() {
            return Err(render_unchanged(&plan.unchanged));
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        // 先落对象，再写事务日志；主副本与元数据由事务统一应用/恢复。
        let id = self.reserve_id(&store)?;
        for ch in &changes {
            if matches!(ch.kind, ChangeKind::Add | ChangeKind::Modify) {
                self.store.ingest_under(
                    &store,
                    &sandbox,
                    &ch.path,
                    &ch.hash,
                    self.max_asset_bytes,
                )?;
            }
        }
        let pending_index = match line {
            CommitLine::Main => {
                let mut new_index = index;
                for ch in &changes {
                    match ch.kind {
                        ChangeKind::Delete => {
                            new_index.remove(&ch.path);
                        }
                        _ => {
                            new_index.insert(ch.path.clone(), ch.hash.clone());
                        }
                    }
                }
                Some(PendingIndex {
                    agent: agent.to_string(),
                    index: new_index,
                })
            }
            // 会话分支不改「从主副本拉过什么」的基线：本地提交不等于拉取。
            CommitLine::Branch => None,
        };
        let depth = self.next_depth(&store, parent)?;
        let commit = Commit {
            id,
            parent,
            base: parent.unwrap_or(0),
            author: agent.to_string(),
            session: session.to_string(),
            time: req.time,
            message: msg.to_string(),
            changes: changes.clone(),
            tree: deltas_tree(&tree, &changes, depth),
            depth,
            source,
            line,
            // 主线提交才 squash 工作线；本地提交与快照没有来源集合。
            sources: Vec::new(),
            anchor,
        };
        let pending = Pending::Commit {
            commit: Box::new(commit.clone()),
            index: pending_index.clone(),
            line,
        };
        self.store.write_pending(&store, &pending)?;
        let result =
            self.apply_commit_pending(work, &shared, &store, &commit, pending_index.as_ref(), line);
        self.settle(work, &shared, &store, result)?;
        Ok(CommitReport { id, changes })
    }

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
        line: u64,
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
            anchor: Some(CommitAnchor {
                agent: String::new(),
                session: String::new(),
                line,
            }),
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
