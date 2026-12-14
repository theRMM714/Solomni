//! 目的：`terminal` 的领域实现——行编辑的状态与规则。
//! 管：模块声明。
//! 不管：IO 与绘制（呈现层）、命令语义（cli）。
//! 联动：api 重导出 editor 的类型。

pub mod editor;
pub mod shell;
