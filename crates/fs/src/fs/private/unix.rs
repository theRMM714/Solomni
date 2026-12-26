//! 目的：`restrict_private_file` 的 Unix 后端——把文件模式收紧为 0600。
//! 管：私密文件权限。
//! 不管：可执行位与软链（在 `solomni-kernel` 的 `detail::fs_meta`）；调用方的错误文案。
//! 联动：由 `crates/fs/src/fs/private.rs` 在 Unix 目标选中。

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// 目的：把文件收紧为 0600。
pub(crate) fn restrict_private_file(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}
