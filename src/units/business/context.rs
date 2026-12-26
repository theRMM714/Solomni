//! 目的：上下文管理单元——约定文档变化判定；不依赖版本库与版本驱动。
//! 管：`api`（入站契约）、`ports`（内容读取端口）、`service`（用例实现）、`detail`（文件读取）。
//! 不管：版本库/提交（`versions`）、消息发送与压缩（`agentloop`）。
//! 联动：组合根构造后注入 `Turn`；`agentloop` 只认 `api`。

pub mod api;
pub mod detail;
pub mod ports;
pub mod service;
