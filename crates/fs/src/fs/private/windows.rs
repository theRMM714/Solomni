//! 目的：`restrict_private_file` 的 Windows 后端——ACL 不由模式位表达，空操作。
//! 管：私密文件权限的空操作。
//! 不管：Windows 的 ACL（在 `solomni-kernel` 的 `detail::acl`）；调用方的错误文案。
//! 联动：由 `crates/fs/src/fs/private.rs` 在 Windows 目标选中。

use std::io;
use std::path::Path;

/// 目的：Windows 的 ACL 不由模式位表达，空操作。
pub(crate) fn restrict_private_file(_path: &Path) -> io::Result<()> {
    Ok(())
}
