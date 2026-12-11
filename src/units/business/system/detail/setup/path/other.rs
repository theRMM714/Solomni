//! 目的：`path` 的其它平台后端（既非 Windows 也非 unix）——不自动改 PATH，只打印指引。
//! 管：状态段如实标 unsupported；三个命令入口打印同一份指引。
//! 不管：注册表（Windows 后端）、shell rc（unix 后端）。
//! 联动：由 `setup/path.rs` 在既非 Windows 也非 unix 的目标选中。

use super::*;
use crate::units::pure::layout::api as layout;

/// 目的：状态段（只读；该平台如实标 unsupported）。
pub(crate) fn info(root: &Path) -> PathInfo {
    PathInfo {
        supported: false,
        bin: bin_text(root),
        has_bin: false,
        shim: String::new(),
        shim_present: false,
        shim_current: false,
        backup_present: backup_path(&layout::state(root)).exists(),
        targets: Vec::new(),
    }
}

/// 目的：该平台的统一指引：把 <root>/bin 加进 shell 的 PATH（不是失败，如实说明没有自动机制）。
fn guidance(root: &Path) -> String {
    format!(
        "本平台不自动改 PATH：请把 {} 加进 shell 的 PATH 即可",
        layout::bin(root).display()
    )
}

/// 目的：path 模式的一句话结果（没有可写机制，`confirm` 用不上）。
pub(crate) fn path_line(
    root: &Path,
    _confirm: &mut dyn FnMut(&str) -> bool,
) -> Result<String, String> {
    Ok(guidance(root))
}

/// 目的：unset 模式的一句话结果。
pub(crate) fn unset_line(root: &Path) -> Result<String, String> {
    Ok(guidance(root))
}

/// 目的：undo 模式的一句话结果。
pub(crate) fn undo_line(root: &Path) -> Result<String, String> {
    Ok(guidance(root))
}
