//! 目的：上下文单元的落盘实现。
//! 管：`content`（按相对路径读当前文件）。
//! 不管：判定（在 `service` / `domain`）。
//! 联动：组合根把 `FsContentReader` 注入 `ContextService`。

pub mod content;
