//! 目的：长驻子进程台账的只读适配——把 kernel 的进程簿翻成本单元要的条目。
//! 管：列条目并逐条问系统"还活着吗"，以及"有没有 guest 在跑"。
//! 不管：起停进程（在 vm / tool 执行）；对账与清理（在各自的编排里）。
//! 联动：组合根构造 `BookProcs` 注入 service；`processes` 与 `reset_guest` 经它看进程事实。

use crate::units::pure::layout::api as layout;
use std::path::{Path, PathBuf};

use crate::units::business::provision::api::ProcInfo;
use crate::units::business::provision::ports::Procs;

/// 目的：进程簿的适配器——台账目录（`data/state`）是进程簿的归属。
pub struct BookProcs {
    state: PathBuf,
}

impl BookProcs {
    pub fn new(root: &Path) -> BookProcs {
        BookProcs {
            state: layout::state(root),
        }
    }

    fn book(&self) -> std::sync::Arc<crate::kernel::detail::procs::ProcessBook> {
        crate::kernel::detail::procs::ProcessBook::open(&self.state)
    }
}

impl Procs for BookProcs {
    fn entries(&self) -> Vec<ProcInfo> {
        self.book()
            .list()
            .into_iter()
            .map(|e| ProcInfo {
                alive: crate::kernel::detail::procs::alive(e.pid),
                pid: e.pid,
                purpose: e.purpose,
                owner: e.owner,
                since: e.since,
                orphan_risk: e.guard_note.is_some(),
                guard_note: e.guard_note,
            })
            .collect()
    }

    fn guest_running(&self) -> bool {
        self.book().has_live("guest")
    }
}
