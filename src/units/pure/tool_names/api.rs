//! 目的：系统工具保留名词汇的单元契约——导出保留名与内置 / 执行判定及越权拒绝。
//! 管：api 重导出面；实现见 domain/names.rs。
//! 不管：参数校验与回执拼装（tools）、预算截断（kernel）。
//! 联动：agentloop / shell 直接经本 api 向下取用。

pub use crate::units::pure::tool_names::domain::names::{
    REPORT, SHELL, TOOL_CALL, TOOL_HELP, TOOL_SEARCH, is_builtin, is_meta, names, refuse,
};
