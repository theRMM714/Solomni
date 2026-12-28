//! 目的：文件原语集成用例的临时落点夹具——只在真实文件系统上跑，不依赖业务替身。
//! 管：`scratch`（工作区 target 下的隔离落点）。
//! 不管：任何业务装配；夹具只造空目录、清理旧落点。
//! 联动：`crates/fs/tests/fs.rs` 与 `crates/fs/tests/lock.rs` 经 `#[path]` 引入。

use std::path::PathBuf;

/// 目的：隔离落点 `<workspace>/target/test-scratch/fs/<name>`。每次先清空再建。
pub fn scratch(name: &str) -> PathBuf {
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
