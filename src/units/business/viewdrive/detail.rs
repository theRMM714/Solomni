//! 目的：视图盘单元的机制实现入口。
//! 管：`view_drive`（盘符分配、记录、清扫、编解码）与 `lifecycle`（按平台选后端）两个子模块。
//! 不管：对外契约（api.rs）与视图值形状（domain.rs）。
//! 联动：api.rs 从这里重导出。

pub mod lifecycle;
pub mod view_drive;
