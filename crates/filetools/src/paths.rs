//! 目的：文件工具对路径的规整与显示——事务要用的绝对路径、回执要用的 `/` 书写形式、重复路径比较键。
//! 管：`resolve`（词法规整 `.` / `..`，取最近已存在祖先的真实路径再补尾段）、`display`（统一 `/`）与 `key`（重复路径判定键）。
//! 不管：沙箱 / 根限制（由调用方的 shell 围栏负责）；锁名派生（在 `solomni_fs::fs::LockSpace`）。
//! 联动：`ops.rs`、`cli.rs` 用 `resolve` 后交给 `solomni-fs` 事务；报错与回执用 `display`。

use crate::error::Fault;
use std::path::{Component, Path, PathBuf};

/// 目的：把用户给的路径变成锁内事务可用的绝对路径：规整 `.` / `..`，尽量取已存在祖先的真实路径再补还不存在的尾段。
/// 错误：取当前目录或读路径失败给 `FS_IO`。
pub(crate) fn resolve(path: &Path) -> Result<PathBuf, Fault> {
    let cwd = std::env::current_dir().map_err(|e| Fault::io(path, e))?;
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let cleaned = clean(&absolute);
    Ok(real_prefix(&cleaned))
}

/// 目的：纯词法规整：去掉 `.`、按 `..` 回退一段；根目录上的 `..` 忽略。
fn clean(path: &Path) -> PathBuf {
    let fallback = path.to_path_buf();
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        fallback
    } else {
        out
    }
}

/// 目的：把绝对路径的已存在前缀换成真实路径（消掉符号链接与大小写别名），再拼上还不存在的尾段。
fn real_prefix(path: &Path) -> PathBuf {
    let fallback = path.to_path_buf();
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&probe) {
            let mut out = real;
            for segment in missing.iter().rev() {
                out.push(segment);
            }
            return out;
        }
        let name = probe.file_name().map(|n| n.to_os_string());
        let parent = probe.parent().map(Path::to_path_buf);
        match (name, parent) {
            (Some(name), Some(parent)) if parent != probe => {
                missing.push(name);
                probe = parent;
            }
            _ => return fallback,
        }
    }
}

/// 目的：回执与报错里显示路径：统一用 `/` 分隔（不改变用户给的是相对还是绝对）。
pub(crate) fn display(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// 目的：判断两个路径是不是同一个落点的比较键：规整后的 `/` 形式；Windows 忽略大小写。
pub(crate) fn key(path: &Path) -> String {
    let text = display(path);
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}
