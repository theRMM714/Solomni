//! 目的：本 crate 自带的临时落点夹具——文件原语用例只在真实文件系统上跑，不依赖业务替身。
//! 管：`scratch`（工作区 target 下的隔离落点）与 `symlink`（建悬空软链的测试夹具；平台不支持时如实失败）。
//! 不管：任何业务装配；夹具只造空目录、清理旧落点与测试用链接。
//! 联动：只在 `#[cfg(test)]` 下编译，`fs` / `lock` 的用例经 `crate::testkit` 取。

use std::io;
use std::path::{Path, PathBuf};

/// 目的：隔离落点 `<workspace>/target/test-scratch/fs/<name>`。每次先清空再建。
pub(crate) fn scratch(name: &str) -> PathBuf {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let workspace = plain(std::fs::canonicalize(&workspace).unwrap_or(workspace));
    let d = workspace
        .join("target")
        .join("test-scratch")
        .join("fs")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("建文件原语测试隔离根");
    d
}

/// 目的：去掉 Windows 规范化路径的 verbatim 前缀；其它平台原样返回。
#[cfg(windows)]
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix("\\\\?\\") {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

/// 目的：去掉 Windows 规范化路径的 verbatim 前缀；其它平台原样返回。
#[cfg(not(windows))]
fn plain(path: PathBuf) -> PathBuf {
    path
}

/// 目的：建一条测试用软链；Unix 上用 std 真建，其它平台如实返回 Unsupported。
#[cfg(unix)]
pub(crate) fn symlink(target: &str, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// 目的：建一条测试用软链；Unix 上用 std 真建，其它平台如实返回 Unsupported。
#[cfg(not(unix))]
pub(crate) fn symlink(_target: &str, _link: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "本平台不支持软链",
    ))
}
