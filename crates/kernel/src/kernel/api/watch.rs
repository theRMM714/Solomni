//! 目的：文件/目录变更提示的对外面——重导出内核 `io::watch` 的句柄与配置。
//! 管：`WatchOptions` / `WatchHint` 与 `Watch::start` / `start_filtered` / `is_degraded` / `cancel`；提示只表示“可能变了”，不是事实。
//! 不管：事件订阅与防抖（在 `detail/io/watch.rs`）；消费方如何对账与缓存（归各领域所有者）。
//! 联动：单元经本面取变更提示；唯一实现与归属见 docs/architecture/io.md。

pub use crate::kernel::detail::io::watch::{Watch, WatchHint, WatchOptions};
