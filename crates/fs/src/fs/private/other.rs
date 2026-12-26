//! 目的：`restrict_private_file` 的兜底后端——没有权限位概念的平台空操作。
//! 管：私密文件权限的空操作。
//! 不管：Windows / Unix 的具体机制。
//! 联动：由 `crates/fs/src/fs/private.rs` 在非 Unix / 非 Windows 目标选中。

use std::io;
use std::path::Path;

/// 目的：没有权限位概念，空操作。
pub(crate) fn restrict_private_file(_path: &Path) -> io::Result<()> {
    Ok(())
}
