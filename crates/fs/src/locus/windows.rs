//! 目的：`locus` 的 Windows 后端——卷序列号 + 文件 id，映射盘的网络判定。
//! 管：取落点身份、判 UNC 与映射盘。
//! 不管：逐级祖先比较（在门面）；路径文本规范化。
//! 联动：由 `crates/fs/src/locus.rs` 按平台选中。

use super::Locus;
use std::path::Path;

/// 目的：取路径的落点身份（跟随符号链接）。
pub(super) fn locus_of(path: &Path) -> std::io::Result<Locus> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };

    // 目录要 FILE_FLAG_BACKUP_SEMANTICS 才打得开；文件同样可用。
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = std::mem::MaybeUninit::<FILE_ID_INFO>::zeroed();
    // SAFETY: 句柄来自刚成功打开且仍在作用域内的 file（调用期间有效）；info 是本地
    // MaybeUninit<FILE_ID_INFO>，as_mut_ptr 给出按 FILE_ID_INFO 对齐、可写 size_of 字节的独占缓冲，
    // 传入长度恰为结构体大小，满足 FileIdInfo 类的缓冲契约；调用是同步的，缓冲活过整个调用。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: 仅在 GetFileInformationByHandleEx 返回非零（成功）后到达：按 Win32 契约此时
    // FILE_ID_INFO 已被完整写入；该类型只有 u64 与 [u8; 16] 纯数据，任意位模式均合法、无 Drop。
    let info = unsafe { info.assume_init() };
    Ok(Locus {
        volume: info.VolumeSerialNumber,
        id: u128::from_le_bytes(info.FileId.Identifier),
    })
}

/// 目的：判 UNC 或映射到网络共享的盘符（按盘符类型判，不触网）。
pub(super) fn network_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;

    if crate::path::is_unc(path) {
        return true;
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let letter = match prefix.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        _ => return false,
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: root 是栈上 [u16; 4] 的盘符根串（字母 + 冒号 + 反斜杠 + NUL），NUL 结尾 UTF-16、
    // 活过整个调用；字母来自路径前缀解析，GetDriveTypeW 只读到 NUL 为止，无其它前置条件。
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}
