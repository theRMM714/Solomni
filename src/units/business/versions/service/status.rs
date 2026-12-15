//! 目的：work_status 用例——会话工作副本的四参照状态（沙箱 / 暂存 / 分支头 / main 头）。
//! 管：work_status 与提交链计数。
//! 不管：差异内容（diff.rs）、推送与拉取（branch_push.rs）；纯推导在 domain::workstore::status_parts。
//! 联动：service.rs 的底座与 branch_tree；回执渲染在 domain::work_tools。

use super::*;
use crate::units::business::versions::api::{RebaseView, WorkStatus};
use crate::units::business::versions::domain::workstore::status_parts;

impl VersionService {
    /// 目的：会话工作副本状态：已暂存 / 未暂存 / 未跟踪 + ahead/behind + rebase 冲突态 + 外部脏路径。
    /// 约束：只读；暂存只在基准与分支头一致（或冲突态）时计入；沙箱清单遵守 .workignore。
    pub(super) fn work_status(
        &self,
        work: &str,
        agent: &str,
        session: &str,
    ) -> Result<WorkStatus, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (head, main_tree) = self.head_tree(&store)?;
        let (branch, branch_tree) = self.branch_tree(&store, session)?;
        let stage = self.store.read_stage(&store, session)?;
        let merge = self.merge_base(&store, branch, head)?;
        let ahead = self.count_chain(&store, branch, merge)?;
        let behind = self.count_chain(&store, head, merge)?;
        let mut disk: BTreeMap<String, String> = BTreeMap::new();
        for rel in self.store.list(&sandbox)? {
            if let Some(v) = self.store.scan_under(&sandbox, &rel, None)? {
                disk.insert(rel, v.hash);
            }
        }
        let visible: BTreeSet<String> = self.sandbox_files(&store, &sandbox)?.into_iter().collect();
        let active = stage
            .as_ref()
            .filter(|s| s.base == branch || s.rebase.is_some());
        let (staged, unstaged, untracked) =
            status_parts(&branch_tree, active.map(|s| &s.tree), &disk, &visible);
        let rebase = stage
            .as_ref()
            .and_then(|s| s.rebase.as_ref())
            .map(|r| RebaseView {
                remaining: r.remaining.len(),
                conflicts: r.conflicts.iter().cloned().collect(),
            });
        let mut external_dirty = Vec::new();
        if self.places.is_external(&self.workspace_id(work)?) {
            for (rel, hash) in &main_tree {
                if self.disk_hash(&shared, rel)?.as_deref() != Some(hash.as_str()) {
                    external_dirty.push(rel.clone());
                }
            }
        }
        Ok(WorkStatus {
            head,
            branch,
            ahead,
            behind,
            staged,
            unstaged,
            untracked,
            rebase,
            external_dirty,
        })
    }

    /// 目的：从 `from` 回溯到 `until`（不含 until）的提交条数；None 起点 = 0；断链如实报错。
    fn count_chain(
        &self,
        store: &Path,
        from: Option<u64>,
        until: Option<u64>,
    ) -> Result<usize, String> {
        let mut n = 0usize;
        let mut cur = from;
        while cur != until {
            let Some(id) = cur else { break };
            let c = self
                .store
                .read_commit(store, id)?
                .ok_or_else(|| format!("没有提交点 {}", id))?;
            cur = c.parent;
            n += 1;
            if n > 100_000 {
                return Err(format!("提交 {} 的链过深", id));
            }
        }
        Ok(n)
    }
}
