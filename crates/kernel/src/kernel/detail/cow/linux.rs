//! 目的：`cow` 的 Linux 后端——`ioctl(FICLONE)` 整文件 reflink（btrfs / xfs 等支持，ext4 不支持）。
//! 管：把源整文件克隆进新建的目标；不支持或失败清理目标给 false。
//! 不管：全量拷贝回退、余量守卫与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/cow.rs` 按平台选中。

use std::os::unix::io::AsRawFd;
use std::path::Path;

/// 目的：FICLONE 把源整文件克隆进目标；任一步失败给 false（目标已建则清掉）。
pub(crate) fn clone_file(from: &Path, to: &Path) -> bool {
    let Ok(src) = std::fs::File::open(from) else {
        return false;
    };
    let Ok(dst) = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(to)
    else {
        return false;
    };
    // 安全前提：两个 fd 都由 File 持有、有效且会在退出时关闭；FICLONE 第三参是源 fd（int），
    // 内核据此把源的 extent 整份克隆进目标（同卷、支持 reflink 才成功）。
    let ok = unsafe { libc::ioctl(dst.as_raw_fd(), libc::FICLONE, src.as_raw_fd()) } == 0;
    if !ok {
        let _ = std::fs::remove_file(to);
    }
    ok
}
