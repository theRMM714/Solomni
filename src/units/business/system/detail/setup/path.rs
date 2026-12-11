//! 目的：便携 PATH 的那一段：把 <root>/bin 接进用户环境，并支持摘除（unset）与按备份还原（undo）。
//! 管：状态事实、备份落点、命令入口；平台实现分到 `path/windows.rs` / `path/unix.rs` / `path/other.rs`。
//! 不管：注册表怎么读写（kernel 的 UserPath 端口）、rc 怎么探测读写（kernel 的 ShellRc 端口）、shim 内容（shim.rs）。
//! 联动：setup 的模式分派（`super`）；测试用替身端口，不碰真实 HKCU 与真实 HOME。

use std::path::{Path, PathBuf};

use crate::units::pure::layout::api as layout;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
// unix 后端以 `pub(crate)` 暴露核心函数名（do_path 等与 rules 的同名），用例经 `path::unix::…` 直调。
#[cfg(unix)]
pub(crate) mod unix;
#[cfg(unix)]
use unix as platform;
#[cfg(not(any(windows, unix)))]
mod other;
#[cfg(not(any(windows, unix)))]
use other as platform;

#[cfg(any(windows, test))]
mod rules;
#[cfg(any(windows, test))]
pub(crate) use rules::*;

/// 目的：备份文件名（放台账目录 data/state；记为「我们第一次改之前」的原串与原类型）。
pub(crate) const BACKUP_FILE: &str = "setup-path.json";

/// 目的：PATH 与 shim 的可观察状态（--setup=status 的 path 段）。
#[derive(serde::Serialize)]
pub(crate) struct PathInfo {
    pub(crate) supported: bool,
    pub(crate) bin: String,
    pub(crate) has_bin: bool,
    pub(crate) shim: String,
    pub(crate) shim_present: bool,
    pub(crate) shim_current: bool,
    pub(crate) backup_present: bool,
    /// 目的：unix 的 shell rc 目标事实（file / dialect / hasBlock / current；探测失败时是一条 error）。Windows 为空。
    pub(crate) targets: Vec<serde_json::Value>,
}

/// 目的：<root>/bin 在 PATH 里的写法（不带尾斜杠）。
pub(crate) fn bin_text(root: &Path) -> String {
    layout::bin(root).display().to_string()
}

/// 目的：备份文件路径（备份只在「真的要改 PATH」时写）。
pub(crate) fn backup_path(home: &Path) -> PathBuf {
    home.join(BACKUP_FILE)
}

pub(crate) use platform::{info, path_line, undo_line, unset_line};
#[cfg(all(windows, test))]
pub(crate) use windows::do_path;
