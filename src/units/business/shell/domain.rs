//! 目的：shell 资源的纯领域分区入口。
//! 管：`shell` 纯规则模块。
//! 不管：执行、围栏与工具装配（在 `sandbox` / `agentloop`）。
//! 联动：`api.rs` 重导出本分区的规则，供 agentloop 与转录调用。

pub mod shell;
