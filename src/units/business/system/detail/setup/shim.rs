//! 目的：便携启动 shim 模块的门面——Windows 写 `bin/solomni.cmd`，unix 写 `bin/solomni`；其余平台为空模块。
//! 管：按平台选中 `shim/windows.rs` / `shim/unix.rs` 并重导出其公开项。
//! 不管：PATH 怎么改（path.rs）、围栏授权（fence.rs）。
//! 联动：path 后端在改 PATH 前先调用 ensure，保证 PATH 指向的入口存在。

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;
