//! 目的：会话身份与声明的定义——按概念分文件：元信息、类型声明、落盘策略。
//! 管：`access`（权限链派生）、`history`（元信息与历史视图、运行态、累计用量）、`decls`（类型声明聚合与校验）、`profile`（会话类型表与解析后声明）、`persist`（留档策略与系统会话约定）、`workspace`（工作台声明）。
//! 不管：落盘 IO 与会话对象（在会话单元）；回合驱动（在 turn）；声明装载（在 `detail`）。
//! 联动：由本单元的 `api` 重导出；种类依据见 rules/architecture/direction.md（`mechanism`：元信息里嵌工作台声明——会话只说策略与参数，不解释工作台的内部模型）。

pub mod access;
pub mod decls;
pub mod history;
pub mod persist;
pub mod profile;
pub mod workspace;
