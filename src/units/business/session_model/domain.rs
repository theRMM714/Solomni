//! 目的：会话身份与声明的定义——按概念分文件：元信息、工具快照、落盘策略。
//! 管：`access`（权限链派生）、`history`（元信息与历史视图、运行态、累计用量）、`spec`（工具快照）、`persist`（留档策略与系统会话约定）、`workspace`（工作台声明）。
//! 不管：落盘 IO 与会话对象（在会话单元）；回合驱动（在 turn）。
//! 联动：由本单元的 `api` 重导出；种类依据见 rules/architecture/direction.md（`mechanism`：元信息里嵌工作台声明——会话只说策略与参数，不解释工作台的内部模型）。

pub mod access;
pub mod history;
pub mod persist;
pub mod spec;
pub mod workspace;
