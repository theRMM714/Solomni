//! 目的：写时复制（reflink / clone）快路径——同卷共享 extent，省掉整份字节搬运。
//! 管：按平台选中 FICLONE / clonefile / FSCTL_DUPLICATE_EXTENTS 的薄封装；克隆成功 true，不支持或失败 false。
//! 不管：全量拷贝回退（`fs::copy_file`）、父目录建立、余量守卫与回执（在 tools）。
//! 联动：经 `kernel::api::fs` 给 tools 的写时复制与 work clone 用；调用方先建好父目录、失败再走全量拷贝。

use std::path::Path;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod other;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use other as platform;

/// 目的：尝试把 `from` 写时复制成 `to`（同卷共享 extent）；成功 true，不支持 / 失败 false。
/// 约束：`to` 的父目录须已存在；false 时调用方回退全量拷贝，本函数不留半成品。
pub fn clone_file(from: &Path, to: &Path) -> bool {
    platform::clone_file(from, to)
}

#[cfg(test)]
mod tests {
    //! 目的：写时复制快路径的契约——成功逐字节保真、失败不留半成品、缺源不 panic（内核用真实文件系统）。
    //! 管：只覆盖 `clone_file` 的公开契约；reflink 是否真成立随宿主文件系统（NTFS / ext4 回退，APFS / ReFS / btrfs 成功）。
    //! 不管：全量拷贝回退的正确性（在 `fs.rs`）、余量守卫与回执（在 tools）。
    //! 联动：与 `crates/kernel/src/kernel/detail/cow.rs` 同模块。

    use super::*;

    /// 目的：克隆成功时目标与源逐字节相同（含非 UTF-8 二进制）；不支持时不留半成品。
    #[test]
    fn clone_is_byte_faithful_or_leaves_nothing() {
        let dir = crate::testkit::scratch("cow-faithful");
        let from = dir.join("src.bin");
        let to = dir.join("dst.bin");
        let bytes: Vec<u8> = (0u8..=255).collect();
        std::fs::write(&from, &bytes).expect("铺源");
        if clone_file(&from, &to) {
            assert_eq!(
                std::fs::read(&to).expect("读回"),
                bytes,
                "reflink 须逐字节保真"
            );
        } else {
            assert!(!to.exists(), "不支持时不留半成品");
        }
        let _ = crate::kernel::detail::fs::remove_tree(&dir);
    }

    /// 目的：源不存在时如实 false，不 panic、不建目标。
    #[test]
    fn clone_of_a_missing_source_is_false() {
        let dir = crate::testkit::scratch("cow-missing");
        let to = dir.join("dst.bin");
        assert!(!clone_file(&dir.join("nope.bin"), &to), "缺源应回退");
        assert!(!to.exists(), "缺源不建目标");
        let _ = crate::kernel::detail::fs::remove_tree(&dir);
    }
}
