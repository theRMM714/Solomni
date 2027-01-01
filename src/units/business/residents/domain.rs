//! 目的：常驻服务的纯逻辑入口——操作定义的规范化 / 摘要 / 差异与信任记录模型。
//! 管：声明 `operations`、`trust` 与 `connection` 三个子模块。
//! 不管：协议实现（在 `detail/`）；运行态与持久化协调（在 `service.rs`）。
//! 联动：`service.rs` 消费；`api.rs` 暴露观察面；契约见 docs/residents/README.md。

pub mod connection;
pub mod operations;
pub mod trust;
