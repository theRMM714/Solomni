//! 目的：工具结果的续读办法——按工具种类挑「怎么接着取」，预算与截断本身在纯层 `exec_model`。
//! 管：`continuation_for`（模块工具与 shell 属执行类，文件类可按 offset/limit 接着读）与 kernel 预算面的重导出。
//! 不管：截断与说明（`exec_model::api`）；各工具自己的分页（`systool`）。
//! 联动：`tools::api` 从这里重导出 `ResultBudget` / `cap_result_with` / `continuation_for`，调用点不必改道。

pub use crate::units::pure::exec_model::api::{Continuation, ResultBudget, cap_result_with};

/// 目的：按「模块 id + 声明的执行边界」判这次调用怎么续读：模块工具与 fenced_process 属执行类，其余按文件类。
pub fn continuation_for(
    module: &str,
    boundary: Option<crate::units::business::tools::api::Boundary>,
) -> Continuation {
    if !module.is_empty()
        || boundary == Some(crate::units::business::tools::api::Boundary::FencedProcess)
    {
        Continuation::Command
    } else {
        Continuation::Read
    }
}
