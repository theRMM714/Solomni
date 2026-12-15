//! 目的：会话工作副本的暂存与暂存提交——`work_add` 把点名的文件写进暂存树，`work_commit_staged` 提交到会话分支。
//! 管：`work_add`（按路径暂存 / 暂存删除）与 `work_commit_staged`（以暂存树为准写 `refs/heads/<session>` 分支提交）。
//! 不管：拉取、推送合并、冲突与回退（`sync.rs` / `commit.rs` / `reset.rs`）；暂存区落盘（`ports::WorkStore`）。
//! 联动：成员工具 `work_add` / `work_commit`（`service/work_tools.rs`）；文档见 `docs/versions/README.md`。

use super::*;
use crate::units::business::versions::api::{AddReport, CommitReport, CommitRequest};
use crate::units::business::versions::domain::workstore::Stage;

impl VersionService {
    /// 目的：会话还没有自己的分支时，以当前 main 为起点建工作线；空沙箱顺手检出 main 的树。
    /// 约束：只在工作线为空时做；已有本地提交或已有文件的沙箱不被覆盖。
    pub(super) fn ensure_branch_checked_out(
        &self,
        store: &Path,
        sandbox: &Path,
        session: &str,
    ) -> Result<(), String> {
        let (Some(main_id), main_tree) = self.head_tree(store)? else {
            return Ok(());
        };
        let (head, _) = self.branch_tree(store, session)?;
        if head.is_some() {
            return Ok(());
        }
        if self.store.list(sandbox)?.is_empty() {
            for (rel, hash) in &main_tree {
                self.store.copy_object_to_under(store, hash, sandbox, rel)?;
            }
        }
        self.set_line_head(
            store,
            &Self::branch_ref(session),
            RefKind::Branch,
            Some(main_id),
        )
    }

    pub(super) fn work_add(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<AddReport, String> {
        if paths.is_empty() {
            return Err("work_add 要给出要暂存的路径（文件或文件夹）".to_string());
        }
        validate_paths(paths)?;
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        self.ensure_branch_checked_out(&store, &sandbox, session)?;
        let (head, base) = self.branch_tree(&store, session)?;
        let mut stage = match self.store.read_stage(&store, session)? {
            Some(s) if s.rebase.is_some() => s,
            Some(s) if s.base == head => s,
            _ => Stage {
                base: head,
                tree: base.clone(),
                resolved: BTreeSet::new(),
                rebase: None,
                review: None,
            },
        };
        if stage.review.is_some() {
            return Err("合并结果正在等待核心/验收席复核；复核前不能修改或暂存".to_string());
        }
        if let Some(rebase) = &stage.rebase {
            for raw in paths {
                let rel = clean_rel(raw)?;
                if !rebase.conflicts.contains(&rel) {
                    return Err(format!(
                        "rebase 冲突解决中，只能暂存冲突路径：{}（当前冲突：{}）",
                        rel,
                        rebase
                            .conflicts
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("、")
                    ));
                }
                if let Some(scan) = self.store.scan_under(&sandbox, &rel, Some(64 * 1024))?
                    && scan
                        .text
                        .as_deref()
                        .is_some_and(super::branch_push::has_conflict_markers)
                {
                    return Err(format!(
                        "{} 仍含冲突标记，不能暂存；先合并并删除标记，再 work_add",
                        rel
                    ));
                }
            }
        }
        let visible: BTreeSet<String> = self.sandbox_files(&store, &sandbox)?.into_iter().collect();
        let all: BTreeSet<String> = self.store.list(&sandbox)?.into_iter().collect();
        let mut staged = BTreeSet::new();
        let mut deleted = BTreeSet::new();
        let mut unchanged = 0usize;
        for raw in paths {
            let rel = clean_rel(raw)?;
            if visible.contains(&rel) || all.contains(&rel) {
                self.stage_file(
                    &store,
                    &sandbox,
                    &mut stage,
                    &rel,
                    &mut staged,
                    &mut unchanged,
                )?;
                continue;
            }
            let prefix = format!("{}/", rel);
            let visible_sub: Vec<String> = visible
                .iter()
                .filter(|p| p.starts_with(&prefix))
                .cloned()
                .collect();
            let all_sub: Vec<String> = all
                .iter()
                .filter(|p| p.starts_with(&prefix))
                .cloned()
                .collect();
            if !visible_sub.is_empty() {
                for p in visible_sub {
                    self.stage_file(
                        &store,
                        &sandbox,
                        &mut stage,
                        &p,
                        &mut staged,
                        &mut unchanged,
                    )?;
                }
                continue;
            }
            if !all_sub.is_empty() {
                return Err(format!(
                    "目录里没有可见文件（被 .workignore 排除）：{}",
                    rel
                ));
            }
            let remove: Vec<String> = stage
                .tree
                .keys()
                .filter(|p| *p == &rel || p.starts_with(&prefix))
                .cloned()
                .collect();
            if remove.is_empty() {
                let in_base = base.keys().any(|p| p == &rel || p.starts_with(&prefix));
                if in_base {
                    stage.resolved.insert(rel.clone());
                    unchanged += 1;
                    continue;
                }
                return Err(format!("沙箱里没有这个路径：{}", rel));
            }
            for p in remove {
                stage.tree.remove(&p);
                stage.resolved.insert(p.clone());
                deleted.insert(p);
            }
        }
        self.store.write_stage(&store, session, &stage)?;
        Ok(AddReport {
            staged: staged.into_iter().collect(),
            deleted: deleted.into_iter().collect(),
            unchanged,
        })
    }

    fn stage_file(
        &self,
        store: &Path,
        sandbox: &Path,
        stage: &mut Stage,
        rel: &str,
        staged: &mut BTreeSet<String>,
        unchanged: &mut usize,
    ) -> Result<(), String> {
        let size = self
            .store
            .stat_under(sandbox, rel)?
            .ok_or_else(|| format!("沙箱里没有这个路径：{}", rel))?;
        if size > self.max_asset_bytes {
            return Err(render_oversize(
                &[(rel.to_string(), size)],
                self.max_asset_bytes,
            ));
        }
        let scanned = self
            .store
            .scan_under(sandbox, rel, None)?
            .ok_or_else(|| format!("沙箱里没有这个路径：{}", rel))?;
        self.store
            .ingest_under(store, sandbox, rel, &scanned.hash, self.max_asset_bytes)?;
        stage.resolved.insert(rel.to_string());
        match stage.tree.insert(rel.to_string(), scanned.hash.clone()) {
            Some(old) if old == scanned.hash => *unchanged += 1,
            _ => {
                staged.insert(rel.to_string());
            }
        }
        Ok(())
    }

    pub(super) fn work_commit_staged(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<CommitReport, String> {
        let msg = req.message.trim();
        if msg.is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, _sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (head, base) = self.branch_tree(&store, session)?;
        let Some(stage) = self.store.read_stage(&store, session)? else {
            return Err("没有暂存的改动：先用 work_add 暂存文件".to_string());
        };
        if stage.review.is_some() {
            return Err("合并结果正在等待核心/验收席复核；复核前不能提交".to_string());
        }
        if stage.rebase.is_some() {
            return Err(
                "rebase 冲突解决中：先用 work_add 暂存冲突路径，再 work_push 继续".to_string(),
            );
        }
        if stage.base != head {
            return Err("暂存区基于旧提交：请重新 work_add 后再提交".to_string());
        }
        let mut changes: Vec<Change> = Vec::new();
        let paths: BTreeSet<String> = stage.tree.keys().chain(base.keys()).cloned().collect();
        for path in paths {
            match (stage.tree.get(&path), base.get(&path)) {
                (Some(new), Some(old)) if new == old => {}
                (Some(new), Some(_)) => changes.push(Change {
                    path,
                    kind: ChangeKind::Modify,
                    hash: new.clone(),
                }),
                (Some(new), None) => changes.push(Change {
                    path,
                    kind: ChangeKind::Add,
                    hash: new.clone(),
                }),
                (None, Some(_)) => changes.push(Change {
                    path,
                    kind: ChangeKind::Delete,
                    hash: String::new(),
                }),
                (None, None) => {}
            }
        }
        if changes.is_empty() {
            return Err("没有暂存的改动：先 work_add 把改动放进暂存区".to_string());
        }
        for ch in &changes {
            if matches!(ch.kind, ChangeKind::Add | ChangeKind::Modify) {
                self.store.stat_object(&store, &ch.hash)?;
            }
        }
        let id = self.reserve_id(&store)?;
        let depth = self.next_depth(&store, head)?;
        let commit = Commit {
            id,
            parent: head,
            base: head.unwrap_or(0),
            author: agent.to_string(),
            session: session.to_string(),
            time: req.time,
            message: msg.to_string(),
            changes: changes.clone(),
            tree: deltas_tree(&base, &changes, depth),
            depth,
            source: Source::Tool,
            line: CommitLine::Branch,
        };
        let pending = Pending::Commit {
            commit: Box::new(commit.clone()),
            index: None,
            line: CommitLine::Branch,
        };
        self.store.write_pending(&store, &pending)?;
        let result =
            self.apply_commit_pending(work, &shared, &store, &commit, None, CommitLine::Branch);
        self.settle(work, &shared, &store, result)?;
        let (new_head, new_tree) = self.branch_tree(&store, session)?;
        self.store.write_stage(
            &store,
            session,
            &Stage {
                base: new_head,
                tree: new_tree,
                resolved: BTreeSet::new(),
                rebase: None,
                review: None,
            },
        )?;
        Ok(CommitReport { id, changes })
    }
}
