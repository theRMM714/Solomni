//! 目的：`cow` 的 Windows 后端——ReFS 块克隆 `FSCTL_DUPLICATE_EXTENTS_TO_FILE`（同卷；NTFS 不支持）。
//! 管：源只读打开、目标新建并置同长，再克隆 extent；任一步失败清理目标给 false。
//! 不管：全量拷贝回退、余量守卫与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/cow.rs` 按平台选中。

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_END_OF_FILE_INFO, FILE_SHARE_READ,
    FileEndOfFileInfo, GetFileSizeEx, OPEN_EXISTING, SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{DUPLICATE_EXTENTS_DATA, FSCTL_DUPLICATE_EXTENTS_TO_FILE};

// CreateFileW 的期望访问掩码（windows-sys 未在此面导出 GENERIC_*，按 Win32 标准值就地声明）。
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 目的：ReFS 同卷块克隆；不支持（NTFS / 跨卷）或任一步失败给 false，并清掉新建的目标。
pub(crate) fn clone_file(from: &Path, to: &Path) -> bool {
    let src_path = wide(from);
    let dst_path = wide(to);
    // 安全前提：路径是合法 NUL 结尾宽串；两个句柄由本函数独占，所有出口都 CloseHandle。
    let src = unsafe {
        CreateFileW(
            src_path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if src == INVALID_HANDLE_VALUE {
        return false;
    }
    let dst = unsafe {
        CreateFileW(
            dst_path.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if dst == INVALID_HANDLE_VALUE {
        unsafe { CloseHandle(src) };
        return false;
    }
    let mut size: i64 = 0;
    // 空文件不值得克隆（ByteCount=0 无意义），直接回退全量拷贝。
    let ok = unsafe { GetFileSizeEx(src, &mut size) } != 0
        && size > 0
        && set_len(dst, size)
        && duplicate(src, dst, size);
    unsafe {
        CloseHandle(src);
        CloseHandle(dst);
    }
    if !ok {
        let _ = std::fs::remove_file(to);
    }
    ok
}

/// 目的：把目标长度置成与源一致（块克隆要求目标先有同长）。
fn set_len(dst: HANDLE, size: i64) -> bool {
    let info = FILE_END_OF_FILE_INFO { EndOfFile: size };
    // 安全前提：info 是栈上合法结构，指针与缓冲长度匹配；dst 有效。
    unsafe {
        SetFileInformationByHandle(
            dst,
            FileEndOfFileInfo,
            &info as *const FILE_END_OF_FILE_INFO as *const std::ffi::c_void,
            std::mem::size_of::<FILE_END_OF_FILE_INFO>() as u32,
        ) != 0
    }
}

/// 目的：对目标发块克隆控制码，把源的 extent 共享过来（同步调用）。
fn duplicate(src: HANDLE, dst: HANDLE, size: i64) -> bool {
    let data = DUPLICATE_EXTENTS_DATA {
        FileHandle: src,
        SourceFileOffset: 0,
        TargetFileOffset: 0,
        ByteCount: size,
    };
    let mut returned: u32 = 0;
    // 安全前提：data 合法、src / dst 有效且同卷；lpoverlapped=null 表示同步，返回时调用已完成。
    unsafe {
        DeviceIoControl(
            dst,
            FSCTL_DUPLICATE_EXTENTS_TO_FILE,
            &data as *const DUPLICATE_EXTENTS_DATA as *const std::ffi::c_void,
            std::mem::size_of::<DUPLICATE_EXTENTS_DATA>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        ) != 0
    }
}
