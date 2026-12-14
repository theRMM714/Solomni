//! 目的：工作区的生命周期用例——丢失文件、回收、还原、归档与删除。
//! 管：work_lost / restore_lost / recover / gc / restore(_force) / head / rewind_to / archive / delete / archives / restore_archive / restore_point / discard_after。
//! 不管：常规提交（commit.rs）、拉取同步（sync.rs）。
//! 联动：service.rs 的锁与树物化、commit.rs 的归档标记与锚点。

use super::*;

impl VersionService {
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
