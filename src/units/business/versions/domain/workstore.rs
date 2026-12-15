//! 目的：工作区版本库的领域形态——记录、路径、三方比较与暂存/锚点/回执形状。
//! 管：`record` / `path` / `merge` / `status` 四个子模块，并在这里统一重导出，供 `api.rs` 与 `service` 取用。
//! 不管：落盘与 IO（`workspace::detail::fs_workstore`）、入站面契约（`workspace::api`）。
//! 联动：`api.rs` 重导出这些类型；`src/tests` 只经入站面引用（docs/workspace/README.md）。

mod merge;
mod path;
mod record;
mod status;

pub use merge::*;
pub use path::*;
pub use record::*;
pub use status::*;
