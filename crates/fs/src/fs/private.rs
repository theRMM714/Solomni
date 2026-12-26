//! 目的：私密文件权限的平台原语——把已落盘文件收紧为仅所有者可读写。
//! 管：`restrict_private_file` 门面与按平台选中的后端。
//! 不管：谁该是私密的（在事务的 `stage_private` / `write_private`）；可执行位、软链与占用（仍在 `solomni-kernel` 的 `detail::fs_meta`）。
//! 联动：`crates/fs/src/fs/detail.rs` 的 `stage_temp` 在发布私密文件前调用；`solomni-kernel` 的 `detail::fs_meta` 经 `solomni_fs::fs` 转发。

use std::io;
use std::path::Path;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as backend;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as backend;
#[cfg(not(any(unix, windows)))]
mod other;
#[cfg(not(any(unix, windows)))]
use other as backend;

/// 目的：把文件收紧为「仅所有者可读写」（不具备该概念的平台为空操作）。
pub fn restrict_private_file(path: &Path) -> io::Result<()> {
    backend::restrict_private_file(path)
}
