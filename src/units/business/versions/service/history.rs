//! 目的：工作区的读取用例——状态、日志、提交详情与文件版本。
//! 管：work_status、work_log、work_commit_view、work_commit_file、work_versions。
//! 不管：写操作（commit / sync / lifecycle）；回执文案由 api 定义。
//! 联动：service.rs 的底座与 domain::workstore 的 status_of 与树回溯。

use super::*;
use crate::units::business::versions::api::{
    ChangeKind, ChangeView, CommitDetail, CommitFileView, CommitSummary, VERSION_TEXT_LIMIT,
    WorkLog, WorkLogEntry, media_hint,
};

impl VersionService {
    pub(super) fn work_log(
        &self,
        work: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<WorkLog, String> {
        let limit = limit.clamp(1, MAX_LOG_LIMIT);
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let head_id = self.store.head(&store)?;
        let head = match head_id {
            Some(id) => Some(CommitSummary::from(
                &self
                    .store
                    .read_commit(&store, id)?
                    .ok_or_else(|| format!("head 指向不存在的提交 {}", id))?,
            )),
            None => None,
        };
        let on_head = self.head_ancestors(&store, head_id)?;
        // 只列主线提交：会话分支与锚点快照是各自的本地历史，进不了共享区历史。
        let mut main_ids: Vec<u64> = Vec::new();
        for id in self.store.list_commits(&store)? {
            if let Some(c) = self.store.read_commit(&store, id)?
                && c.line == CommitLine::Main
            {
                main_ids.push(id);
            }
        }
        let total = main_ids.len();
        let mut commits: Vec<WorkLogEntry> = Vec::new();
        let mut truncated = false;
        for id in main_ids.into_iter().rev() {
            if before.is_some_and(|b| id >= b) {
                continue;
            }
            if commits.len() >= limit {
                truncated = true;
                break;
            }
            let Some(c) = self.store.read_commit(&store, id)? else {
                continue;
            };
            commits.push(WorkLogEntry {
                id: c.id,
                parent: c.parent,
                author: c.author,
                session: c.session,
                time: c.time,
                message: c.message,
                changes: c.changes.len(),
                on_head: on_head.contains(&id),
                pushed: true,
            });
        }
        Ok(WorkLog {
            head,
            commits,
            total,
            truncated,
        })
    }

    pub(super) fn work_commit_view(&self, work: &str, commit: u64) -> Result<CommitDetail, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let c = self
            .store
            .read_commit(&store, commit)?
            .ok_or_else(|| format!("没有提交点 {}", commit))?;
        let mut changes = Vec::new();
        let mut changes_truncated = false;
        for ch in &c.changes {
            if changes.len() >= MAX_COMMIT_CHANGES {
                changes_truncated = true;
                break;
            }
            let size = match ch.kind {
                ChangeKind::Delete => 0,
                ChangeKind::Add | ChangeKind::Modify => self.store.stat_object(&store, &ch.hash)?,
            };
            changes.push(ChangeView {
                path: ch.path.clone(),
                kind: ch.kind,
                hash: ch.hash.clone(),
                size,
                media_type: media_hint(&ch.path).map(|h| h.mime.to_string()),
            });
        }
        Ok(CommitDetail {
            id: c.id,
            parent: c.parent,
            author: c.author,
            session: c.session,
            time: c.time,
            message: c.message,
            changes,
            changes_truncated,
        })
    }

    pub(super) fn work_commit_file(
        &self,
        work: &str,
        commit: u64,
        path: &str,
    ) -> Result<CommitFileView, String> {
        let rel = clean_rel(path)?;
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let tree = Self::tree_of(self.store.as_ref(), &store, commit)?;
        let hash = tree
            .get(&rel)
            .ok_or_else(|| format!("提交 {} 里没有路径：{}", commit, rel))?;
        let binary = media_hint(&rel).map(|h| h.binary).unwrap_or(false);
        let scanned = self.store.scan_object(
            &store,
            hash,
            if binary {
                None
            } else {
                Some(VERSION_TEXT_LIMIT)
            },
        )?;
        Ok(CommitFileView {
            path: rel.clone(),
            hash: hash.clone(),
            size: scanned.size,
            media_type: media_hint(&rel).map(|h| h.mime.to_string()),
            text: scanned.text,
            truncated: scanned.truncated,
            too_large: scanned.size > self.max_asset_bytes,
        })
    }
}
