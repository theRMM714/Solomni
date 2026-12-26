//! 目的：工具单元——系统工具（shell / submit_report / 元工具）的总表与参数契约、工具面与围栏策略。
//! 管：`domain` 纯逻辑、`ports` 出站端口、`service` 用例与端口持有、`detail` 适配器四块。
//! 不管：机制实现（拉进程、释放授权）在 `detail/` 与 kernel 共享端口后面。
//! 联动：其它单元只经 `api` 提问；装配在 `main.rs`。

pub mod api;
pub mod detail;
pub mod domain;
pub mod ports;
pub mod service;
