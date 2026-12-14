//! 目的：工作区的生命周期用例——丢失文件、回收、还原、归档与删除。
//! 管：work_lost / restore_lost / recover / gc / restore(_force) / head / rewind_to / archive / delete / archives / restore_archive / restore_point / discard_after。
//! 不管：常规提交（commit.rs）、拉取同步（sync.rs）。
//! 联动：service.rs 的锁与树物化、commit.rs 的归档标记与锚点。

use super::*;
use crate::units::business::versions::api::{LostEntry, LostReport, RestoreLostReport};

impl VersionService {
    pub(super) fn work_lost(
        &self,
        work: &str,
        agent: &str,
        path: Option<&str>,
    ) -> Result<LostReport, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (_shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &_shared, &store)?;
        let lost = lost_root(&store, agent)?;
        // 备份目录里存的是 `@<来源>/<原路径>`：过滤与当前指纹都按原路径判，回执里把两边都报出来。
        let filter = match path {
            Some(p) => Some(clean_rel(p)?),
            None => None,
        };
        let mut rels = self.store.list(&lost)?;
        rels.retain(|r| !is_lost_temp(r));
        if let Some(f) = &filter {
            rels.retain(|r| {
                let (_, original) = split_backup(r);
                r == f || original == f || original.starts_with(&format!("{}/", f))
            });
        }
        // 同一路径的多份备份挨在一起（按原路径排，再按备份位置排）。
        rels.sort_by(|a, b| {
            let (_, pa) = split_backup(a);
            let (_, pb) = split_backup(b);
            pa.cmp(pb).then_with(|| a.cmp(b))
        });
        let total = rels.len();
        let truncated = total > MAX_LOST;
        rels.truncate(MAX_LOST);
        let mut entries = Vec::new();
        for rel in rels {
            let Some(v) = self.store.scan_under(&lost, &rel, None)? else {
                continue;
            };
            let (origin, path) = split_backup(&rel);
            let current = self.store.scan_under(&sandbox, path, None)?;
            entries.push(LostEntry {
                path: path.to_string(),
                backup: rel.clone(),
                origin: origin.map(str::to_string),
                hash: v.hash,
                size: v.size,
                current_hash: current.map(|c| c.hash),
            });
        }
        Ok(LostReport {
            agent: agent.to_string(),
            total,
            entries,
            truncated,
        })
    }

    pub(super) fn work_restore_lost(
        &self,
        work: &str,
        agent: &str,
        path: &str,
        expect_current: &str,
    ) -> Result<RestoreLostReport, String> {
        let raw = clean_rel(path)?;
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (_shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &_shared, &store)?;
        let lost = lost_root(&store, agent)?;
        // path 认两种写法：原路径（唯一一份时直取）、备份位置 `@<来源>/<原路径>`（同一路径有多份备份时点名）。
        let mut hits: Vec<String> = Vec::new();
        for stored in self.store.list(&lost)? {
            if is_lost_temp(&stored) {
                continue;
            }
            let (_, original) = split_backup(&stored);
            if stored == raw || original == raw {
                hits.push(stored);
            }
        }
        let stored = match hits.len() {
            0 => {
                return Err(format!(
                    "没有这个被覆盖的本地版本：{}（先用 work_lost 看可恢复清单）",
                    raw
                ));
            }
            1 => hits.remove(0),
            _ => {
                return Err(format!(
                    "{} 有 {} 份备份：{}。恢复要指明一份：把 path 传成备份位置（`@<来源>/<路径>`，work_lost 的清单里有）",
                    raw,
                    hits.len(),
                    hits.join("、")
                ));
            }
        };
        let rel = split_backup(&stored).1.to_string();
        let Some(backup) = self.store.scan_under(&lost, &stored, None)? else {
            return Err(format!("备份文件不存在：{}", stored));
        };
        let current = self.store.scan_under(&sandbox, &rel, None)?;
        let current_hash = current.as_ref().map(|v| v.hash.clone());
        let matches = match current_hash.as_deref() {
            None => expect_current.is_empty(),
            Some(hash) => hash == expect_current,
        };
        if !matches {
            return Err(format!(
                "当前沙箱内容与 expect_current 不符：当前={}；先 work_lost 重新看当前 hash，确认后再恢复。",
                current_hash.as_deref().unwrap_or("不存在")
            ));
        }
        let size = self
            .store
            .copy_under_to_under(&lost, &stored, &sandbox, &rel, &backup.hash)?;
        Ok(RestoreLostReport {
            path: rel,
            backup: stored,
            hash: backup.hash,
            size,
            previous: current_hash,
        })
    }

    pub(super) fn work_recover(&self, work: &str) -> Result<(), String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)
    }

    #[allow(dead_code)]
    pub(super) fn work_head(&self, work: &str) -> Result<Option<u64>, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        self.store.head(&store)
    }
}
