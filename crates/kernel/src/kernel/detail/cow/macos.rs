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
    // SAFETY: src / dst 是 CString，保证 NUL 结尾且在调用期间存活；clonefile 只读这两个路径串。
    // flags=0 表示整文件克隆；目标须不存在是 clonefile 的调用前提，不满足时返回 -1 且不落半成品。
    unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) == 0 }
}
