//! 目的：隐藏模式 `--build-guest-image`——CI 用的 guest 虚拟根构建入口（固定 Debian 快照 → 统一虚根目录）。
//! 管：把进度写 stderr、失败写退出码；构建本身在 provision 的入站面里。
//! 不管：发布资产打包 / 上传（在 workflow）、日常 `--provision` 的归档安装。
//! 联动：`entry::args::after_root` 字面量分派；`provision::api::build_guest_image` 实现。

use std::path::Path;

/// 目的：跑一次固定快照构建；0 = 成功，1 = 构建失败。
pub(crate) fn build(root: &Path) -> i32 {
    let mut on_line = |line: &str| eprintln!("[虚拟根构建] {line}");
    match crate::units::business::provision::api::build_guest_image(root, &mut on_line) {
        Ok(()) => {
            eprintln!("[虚拟根构建] 完成：guest 就是当前清单共用的那格 virtual root 目录");
            0
        }
        Err(e) => {
            eprintln!("[虚拟根构建] 失败：{e}");
            1
        }
    }
}
