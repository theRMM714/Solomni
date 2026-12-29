//! 目的：跨层共享的形状（DTO）——只有数据与纯函数，没有业务决策与面向用户的文案。
//! 管：执行档位与计划、工具结果、提问与收场、围栏描述符、一次进程执行的中性结果。
//! 不管：带领域逻辑的类型（归各自单元）；机制实现（在 `detail/`）；业务怎么解释这些形状（在单元里）。
//! 联动：由 `crates/kernel/src/kernel/api.rs` 重导出；判据见 docs/architecture.md 的「硬要求清单」R6。

pub mod fence;
pub mod note;
pub mod run;
pub mod types;
pub mod view;
