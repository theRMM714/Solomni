//! 目的：工作台契约单元——一席的工作面形状、寻址根与策略契约。
//! 管：`Area` / `Bench` / `Benches`、寻址根与用量（`roots`）、过滤名单（`filter`）、行差异（`line_diff`）、策略契约（`policy`）。
//! 不管：这些形状由谁实现（布局在 `workspace`，版本化在 `versions`）；工具怎么执行（在 `tools` 与 `agentloop`）。
//! 联动：会话与装配只持 `Arc<dyn ...>`；实现方在组合根登记，本单元自身无状态。

pub mod api;
pub mod domain;
