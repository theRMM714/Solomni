//! 目的：版本库的纯逻辑——共享 DTO 形状与 `work_*` 回执拼装。
//! 管：`types`（请求 / 回执 / 变更形状）与 `work_tools`（工具名、取参与回执文本）。
//! 不管：版本控制语义（在 solomni-work crate）；产品适配（在 service）；目录布局（问 workspace）。
//! 联动：api.rs 重导出这里的形状与回执；service.rs 只经它们与产品面交换。

pub mod types;
pub mod work_tools;
