//! 目的：执行与作业模型的入站面——别的单元与呈现层只准用这里。
//! 管：重导出 `Side` / `TargetSpec` / `JobState` / 前置要求与补法（`Requirement` / `Fix` / `Fixer` 等），以及回执预算（`ResultBudget` / `Continuation` / `cap_result_with` / 上限常量）。
//! 不管：这些类型怎么被使用（各自的端口与业务流程在 `mechanism` / `usecase`）。
//! 联动：sandbox、vm、provision、runtime、maintenance、system、presentation 都经这里取类型。

pub use crate::units::pure::exec_model::domain::audit::action_audit;
#[allow(unused_imports)] // 入站面：进度通道的消费方都经这里取类型
pub use crate::units::pure::exec_model::domain::budget::{
    Continuation, MAX_RESULT_CHARS, MIN_RESULT_CHARS, ResultBudget, cap_result_with,
    continuation_for,
};
#[allow(unused_imports)] // 入站面：其它单元与测试都经这里取类型
pub use crate::units::pure::exec_model::domain::exec_selection::{Side, TargetSpec};
pub use crate::units::pure::exec_model::domain::job::JobState;
#[allow(unused_imports)] // 入站面：sandbox / vm / provision / work 与呈现层都经这里取形状
pub use crate::units::pure::exec_model::domain::need::{
    Fix, FixKind, FixStep, Fixer, Machine, Readiness, Requirement,
};

#[allow(unused_imports)] // 入站面：tools 与 agentloop 经这里取认领契约
pub use crate::units::pure::exec_model::domain::handler::{ToolCtx, ToolHandler};
