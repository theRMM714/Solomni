//! 目的：并发准入的对外面——出站、子进程、回环共用的一份配额与排队。
//! 管：重导出机制的形状与入口（`Limits` / `Lane` / `Wait` / `Permit` / `LimitError` / 快照）。
//! 不管：实现（在 `detail/io/admit.rs`）、设置值与界面文案（在核心与呈现层）。
//! 联动：消费方是 `llm`、`provision`、`presentation`、`runtime` 与设置页。

pub use crate::kernel::detail::io::admit::{
    Admission, GateSnapshot, Lane, LimitError, Limits, LoopGuard, MAX_WAITERS, Permit, Reason,
    Snapshot, WAIT_BUDGET, Wait, acquire_outbound, acquire_process, global, install, snapshot,
    try_loopback,
};
