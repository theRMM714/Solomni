//! 目的：`cow` 的 macOS 后端——`clonefile(2)` 在 APFS 上克隆整文件。
//! 管：把源克隆成目标（目标须不存在）；不支持或失败给 false。
//! 不管：全量拷贝回退、余量守卫与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/cow.rs` 按平台选中。

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// 目的：`clonefile` 克隆整文件；失败给 false（clonefile 失败不落半成品，无需清理）。
pub(crate) fn clone_file(from: &Path, to: &Path) -> bool {
    let Ok(src) = CString::new(from.as_os_str().as_bytes()) else {
        return false;
    };
    let Ok(dst) = CString::new(to.as_os_str().as_bytes()) else {
        return false;
    };
    // 安全前提：src / dst 是合法 NUL 结尾 C 串；clonefile 要求目标不存在，flags=0 表示整文件克隆。
    unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) == 0 }
}
