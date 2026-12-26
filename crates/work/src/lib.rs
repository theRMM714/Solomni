//! 目的：Solomni 的一级版本控制资源——work 是本分支实例（工作根 + .work 实例目录 + 上游）。
//! 管：公开 API（WorkService / DTO / Backend 契约）、内置本地后端、endpoint 与 clone 功能。
//! 不管：Solomni 产品的工作区、会话、工具、权限与服务；本 crate 可脱离产品独立使用。
//! 联动：backend.rs -> local.rs；`solomni work` 的 CLI 执行层在产品的 versions 单元（work_cli.rs），库只暴露功能 API。

pub mod api;
mod asset;
pub mod backend;
pub mod clone;
pub mod endpoint;
mod local;
mod merge;
mod rules;
mod service;
mod util;

pub use backend::Backend;
pub use local::LocalBackend;
pub use service::WorkService;
