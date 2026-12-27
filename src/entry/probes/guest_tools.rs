//! 目的：隐藏模式 `--build-guest-tools`——在 Linux CI 上从基础虚拟根造独立 guest-tools qcow2 层。
//! 管：定位 `data/.vm/guest-cli/solomni` 的 mini、写进度行、退出码。
//! 不管：实际构建（provision::detail::guest_tools）；频道发布（workflow）。
//! 联动：`entry::args::before_root` 字面量分派。

use std::path::Path;

/// 目的：跑一次 guest-tools 构建；0 = 成功，1 = 失败。
pub(crate) fn build(root: &Path) -> i32 {
    let mut on_line = |line: &str| eprintln!("[guest-tools 构建] {line}");
    let mini = crate::units::pure::layout::api::vm(root)
        .join("guest-cli")
        .join("solomni");
    match crate::units::business::provision::detail::guest_tools::build_guest_tools_artifact(
        root,
        &mini,
        &mut on_line,
    ) {
        Ok(()) => {
            eprintln!("[guest-tools 构建] 完成：tools/current.json 已切到新版本");
            0
        }
        Err(e) => {
            eprintln!("[guest-tools 构建] 失败：{e}");
            1
        }
    }
}
