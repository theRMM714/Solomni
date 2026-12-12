//! 目的：工作区的纯逻辑——实体形状、目录布局、共享区路径归属与席的工作面组装。
//! 管：`entity`（工作区记录）、`topology`（工作区目录内的路径）、`scope`（会话参数 → 生效共享区归属）、
//!   `seats`（每席工作面清单的唯一构造点）。
//! 不管：工作面与寻址的**形状与语义**（`mechanism` 契约单元 `workbench`）；版本化规则（在 `versions`）；IO（在 `detail/`）。
//! 联动：由本单元 `service.rs` 消费；`api.rs` 对外重导出其中的共享类型。

pub mod entity;
pub mod scope;
pub mod seats;
pub mod topology;
