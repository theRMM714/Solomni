//! 目的：启动相步骤表的对外面——阶段表、步骤与执行入口。
//! 管：重导出 domain 的 `PHASES` / `Phase` / `Step` / `Status` / `Summary` / `run`。
//! 不管：具体步骤做什么（入口装配）。
//! 联动：`src/main.rs` 的启动相。

#[allow(unused_imports)] // 阶段表与结论类型是入站面的一部分，入口暂未逐项引用
pub use crate::units::pure::boot::domain::{
    PHASES, Phase, Status, Step, StepWith, Summary, run, run_with,
};
