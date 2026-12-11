//! 目的：`terminal` 的对外面——行编辑的语义类型与编辑器。
//! 管：重导出 `Key` / `Step` / `Editor` 与 `clear_history`。
//! 不管：键盘读取与绘制（呈现层）。
//! 联动：`presentation/cli` 用它在输入框里做行编辑。

#[cfg(test)]
pub use crate::units::business::terminal::domain::editor::clear_history;
pub use crate::units::business::terminal::domain::editor::{Editor, Key, Step};
