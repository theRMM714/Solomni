//! 目的：上下文单元的纯规则——按内容判定读过的行窗口还在不在。
//! 管：`freshness`。
//! 不管：读事实从哪来（workbench 契约）、当前文件怎么读（service + ports）。
//! 联动：`context::api` 重导出判定类型。

pub mod freshness;
