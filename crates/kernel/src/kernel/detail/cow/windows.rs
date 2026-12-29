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
    // SAFETY: src_path 是 wide() 生成的 NUL 结尾 UTF-16 串，在整个调用期间存活；
    // 安全属性与模板句柄传 null 是 CreateFileW 契约允许的缺省。返回句柄先对照
    // INVALID_HANDLE_VALUE 检查，成功后由本函数独占，所有出口都 CloseHandle。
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
    // SAFETY: dst_path 同样是存活的 NUL 结尾宽串；安全属性与模板句柄传 null 为契约允许。
    // 共享模式 0 即独占打开，CREATE_ALWAYS 新建目标；返回句柄先查 INVALID_HANDLE_VALUE，
    // 失败出口关闭 src，成功后与 src 一起在函数末尾关闭。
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
        // SAFETY: src 是已排除 INVALID_HANDLE_VALUE 的有效句柄，由本函数独占且尚未关闭；
        // 此出口之后不再使用它。
        unsafe { CloseHandle(src) };
        return false;
    }
    let mut size: i64 = 0;
    // 空文件不值得克隆（ByteCount=0 无意义），直接回退全量拷贝。
    // SAFETY: src 有效且未关闭；&mut size 指向本栈上存活的 i64，GetFileSizeEx 只写它。
    let ok = unsafe { GetFileSizeEx(src, &mut size) } != 0
        && size > 0
        && set_len(dst, size)
        && duplicate(src, dst, size);
    // SAFETY: src 与 dst 都是本函数打开、独占且尚未关闭的有效句柄，各关闭恰好一次；
    // 关闭后不再使用（失败清理走路径 remove_file，不碰句柄）。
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
    // SAFETY: info 是本栈上完整初始化的 FILE_END_OF_FILE_INFO，指针在同步调用期间有效，
    // 缓冲长度按 size_of 给出、与 FileEndOfFileInfo 类别匹配；dst 是带 GENERIC_WRITE
    // 打开的有效句柄（置长度需要写权限），调用不保存该指针。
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
    // SAFETY: data 是本栈上完整初始化的 DUPLICATE_EXTENTS_DATA，输入缓冲长度按 size_of 给出；
    // src / dst 是有效句柄，同卷 ReFS 由调用方保证（不满足时调用失败返回 false，回退全量拷贝）；
    // lpOverlapped 传 null 即同步调用，返回时操作已完成，栈上指针与 returned 不会逃逸。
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
