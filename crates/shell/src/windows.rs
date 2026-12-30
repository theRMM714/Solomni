//! 目的：shell 库的 Windows 后端——读文件的重解析标签，给应用执行别名做精确判据。
//! 管：`reparse_tag(path)`：打开文件本身（不跟随重解析点）并返回其 reparse tag，失败给 None。
//! 不管：候选扫描、解释器选择与宿主描述（在 lib.rs）；进程创建（调用方）。
//! 联动：由 lib.rs 按平台选中，只供 `exe_fact` 使用。

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileAttributeTagInfo, GetFileInformationByHandleEx, OPEN_EXISTING,
};

/// 目的：读一个路径本身的重解析标签；不是重解析点给 Some(0)，打不开或读不到给 None。
/// 约束：打开时带 FILE_FLAG_OPEN_REPARSE_POINT，不能跟随别名到目标；句柄在返回前关闭。
pub fn reparse_tag(path: &Path) -> Option<u32> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: wide 是 NUL 结尾的 UTF-16 缓冲且活到调用结束；其余参数是常量/空指针，符合 CreateFileW 契约。
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: handle 是上面成功打开的有效句柄；info 是本地 out 缓冲，尺寸与 API 要求一致。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileAttributeTagInfo,
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    // SAFETY: handle 自此不再使用，恰好关闭一次。
    unsafe { CloseHandle(handle) };
    if ok == 0 { None } else { Some(info.ReparseTag) }
}
