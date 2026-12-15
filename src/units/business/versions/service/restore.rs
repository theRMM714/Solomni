//! 目的：work_restore 用例——按路径从会话分支头丢弃工作副本的未提交改动。
//! 管：work_restore。
//! 不管：暂存与提交（stage.rs）、推送与拉取（branch_push.rs）。
//! 联动：service.rs 的底座与 branch_tree；只动沙箱，不动暂存 / 分支 / main。

use super::*;
use crate::units::business::versions::api::RestoreReport;

impl VersionService {
    /// 目的：把点名路径的沙箱内容恢复成会话分支头那一版；不在分支里的路径整次拒绝。
    /// 约束：冲突态拒绝（先 work_add → work_push 续做）；暂存区不动（同 git restore --source=HEAD --worktree）。
    pub(super) fn work_restore(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<RestoreReport, String> {
        if paths.is_empty() {
            return Err("work_restore 要给出要恢复的路径（文件）".to_string());
        }
        validate_paths(paths)?;
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let stage = self.store.read_stage(&store, session)?;
        if stage.as_ref().is_some_and(|s| s.rebase.is_some()) {
            return Err("冲突态不能 restore：先 work_add 冲突路径 → work_push 续做".to_string());
        }
        let (branch_id, branch_tree) = self.branch_tree(&store, session)?;
        if branch_id.is_none() {
            return Err(
                "还没有会话分支：没有可恢复的版本（首次 work_add 会建分支并检出主线）".to_string(),
            );
        }
        let mut rels = Vec::new();
        let mut unknown = Vec::new();
        for raw in paths {
            let rel = clean_rel(raw)?;
            if branch_tree.contains_key(&rel) {
                rels.push(rel);
            } else {
                unknown.push(rel);
            }
        }
        if !unknown.is_empty() {
            return Err(format!(
                "这些路径不在会话分支里，无法恢复（未跟踪文件用 delete 工具清理）：{}",
                unknown.join("、")
            ));
        }
        let mut restored = Vec::new();
        let mut unchanged = 0usize;
        for rel in rels {
            let hash = branch_tree.get(&rel).expect("已查在分支里");
            let local = self.store.scan_under(&sandbox, &rel, None)?.map(|v| v.hash);
            if local.as_deref() == Some(hash.as_str()) {
                unchanged += 1;
                continue;
            }
            self.store
                .copy_object_to_under(&store, hash, &sandbox, &rel)?;
            restored.push(rel);
        }
        Ok(RestoreReport {
            restored,
            unchanged,
        })
    }
}
