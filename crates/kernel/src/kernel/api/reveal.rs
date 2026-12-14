//! 目的：拉起宿主文件管理器的对外面：单元只从这里取 `reveal_in_folder`。
//! 管：机制入口的重导出。
//! 不管：命令映射与拉起（在 `crates/kernel/src/kernel/detail/reveal.rs`）。
//! 联动：消费方是 runtime 动作「在文件夹显示工作区根」；机制分层见 `docs/kernel/mechanisms.yaml`。

pub use crate::kernel::detail::reveal::reveal_in_folder;
