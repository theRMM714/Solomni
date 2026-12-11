//! 目的：字符设备事实的唯一读取面——谁是不是终端、终端多大、是否显式降级。
//! 管：`std::io::IsTerminal` 与 `TERM` 的读取；跨平台尺寸查询（经 crossterm 的终端层）。
//! 不管：raw mode、事件解码与绘制（呈现层）；命令行与产品开关（入口）。
//! 联动：`kernel::api::tty` 重导出；`src/main.rs` 与 `presentation/cli/term.rs` 经它判终端能力。

use std::io::IsTerminal;

/// 目的：本进程的哪一路标准流——两路的终端事实各自独立（stdout 接管道不等于 stdin 不是终端）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdin,
    Stdout,
}

/// 目的：这一路标准流现在是不是终端。
pub fn is_tty(stream: Stream) -> bool {
    match stream {
        Stream::Stdin => std::io::stdin().is_terminal(),
        Stream::Stdout => std::io::stdout().is_terminal(),
    }
}

/// 目的：终端的列 × 行；读不到（不是终端 / 查询失败）给 `None`。
pub fn size() -> Option<(u16, u16)> {
    crossterm::terminal::size().ok()
}

/// 目的：是不是 `TERM=dumb`——显式要求纯文本的终端（画框与动画都要退回 ASCII）。
pub fn is_dumb() -> bool {
    crate::kernel::detail::io::env::var("TERM")
        .map(|term| term == "dumb")
        .unwrap_or(false)
}
