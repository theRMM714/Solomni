//! 目的：用户 shell rc 模块的门面——只有 unix 有实现，其余平台为空模块。
//! 管：按平台选中 `shell_rc/unix.rs` 并重导出其公开项。
//! 不管：PATH 标记块的内容、幂等与备份策略（system 单元便携维护的 path 后端）。
//! 联动：`crates/kernel/src/kernel/detail.rs` 只在 unix 重导出 `UnixShellRc`；端口契约见 `crates/kernel/src/kernel/ports.rs` 的 ShellRc。

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
