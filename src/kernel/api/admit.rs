//! 目的：并发准入的对外面——出站、子进程、回环共用的一份配额与排队。
//! 管：重导出单元真正用到的形状与入口（`Limits` / `Lane` / `Wait` / 取名额 / 装配 / 快照）。
//! 不管：实现（在 `detail/io/admit.rs`；内核机制直取它）、设置值与界面文案（在核心与呈现层）。
//! 联动：消费方是 `llm`、`provision`、`presentation`、`runtime` 与设置页。

pub use crate::kernel::detail::io::admit::{
    Lane, Limits, Permit, WAIT_BUDGET, Wait, acquire_outbound, install, snapshot,
};
