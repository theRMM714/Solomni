//! 目的：solomni-mini 复用产品 filetools 单元的原实现（api + service），不另复制命令/文案。
//! 管：把原 `api.rs` / `service.rs` / `local_cli.rs` 作为 mini 里的 filetools 模块引入，子模块 `super::api` 的层级保持一致。
//! 不管：命令与参数声明（`src/units/business/filetools/commands.yaml`）；核心 / 宿主沙箱；功能语义（`solomni-filetools`）。
//! 联动：mini 的 `local_cli::local_book` 取 `api::commands`；`run_filetools` 调 `api::run`；产品 bin 与产品测试由原单元路径走同一实现。

#[path = "../units/business/filetools/api.rs"]
pub mod api;
#[path = "../units/business/filetools/local_cli.rs"]
pub mod local_cli;
#[path = "../units/business/filetools/service.rs"]
mod service;
