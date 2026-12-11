//! 目的：字符设备（终端）的对外面——本进程的 stdio 是不是终端、多大、降级到哪一档。
//! 管：`Stream`（stdin / stdout / stderr）、`is_tty`、`size`、`is_dumb`（`TERM=dumb`）。
//! 不管：raw mode 的进出、按键解码、帧绘制与屏幕模型（这些在呈现层与终端单元，设备本身只回答事实）。
//! 联动：实现在 `detail/tty`；入口与呈现层不再各自 `IsTerminal` / 读 `TERM`。

pub use crate::kernel::detail::tty::{Stream, is_dumb, is_tty, size};
