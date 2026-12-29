//! 目的：`space` 的 Unix 后端——`statvfs` 读卷总量与可用量。
//! 管：路径所在的卷的 (total, free) 字节。
//! 不管：预算、回收与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/space.rs` 按平台选中。

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// 目的：`statvfs` 的薄封装；调用失败给 None。
pub(crate) fn total_free(path: &Path) -> Option<(u64, u64)> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: libc::statvfs 是纯整数字段的 C 结构体，全零是合法位模式（无引用、无 NonZero 字段），
    // mem::zeroed 的前提成立。
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: c 是 CString，NUL 结尾且调用期间存活；&mut st 指向本栈上已完整初始化的 statvfs，
    // statvfs 只写 *st，不保存指针。
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let total = (st.f_blocks as u64).saturating_mul(st.f_frsize as u64);
    let free = (st.f_bavail as u64).saturating_mul(st.f_frsize as u64);
    Some((total, free))
}
