//! 目的：上下文管理单元——过期读取判定、先读后写门禁、约定文档变化判定；不依赖版本库与版本驱动。
//! 管：`api`（入站契约）、`ports`（内容读取端口）、`domain`（行窗口判定）、`service`（用例与门禁）、`detail`（文件读取）。
//! 不管：版本库/提交（`versions`）、工具落盘（`tools`）、消息发送与压缩（`agentloop`）。
//! 联动：组合根构造后注入 `Turn`；`agentloop` 与 `tools` 只认 `api`。

pub mod api;
pub mod detail;
pub mod domain;
pub mod ports;
pub mod service;
