//! 目的：版本库单元——一次工作里的共享区怎么变：提交、推送、拉取、状态、差异、外部采纳、恢复、消息锚点与 fork。
//! 管：`api`（入站契约 `Versions` 与版本化视图）、`domain`（DTO 形状与回执拼装）、`service`（对 solomni-work crate 的产品适配）。
//! 不管：目录布局与文件寻址（问 `workspace`）；哪一席能碰哪些路径（`workspace` 的权限语义）；工具面与授权（`agentloop`）。
//! 联动：组合根注入 `Arc<dyn workspace::api::Workspace>`（回答"在哪儿"）与 `WorkService`（版本控制语义）；`work`、`turn`、`tools` 经 `api` 取。

pub mod api;
pub mod detail;
pub mod domain;
pub mod ports;
pub mod service;
pub(crate) mod work_cli;
mod work_cli_schema;
