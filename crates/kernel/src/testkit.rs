//! 目的：内核 crate 自带的测试夹具——不依赖主程序的业务替身，内核测试可独立编译。
//! 管：`scratch`（工作区 target 下的隔离落点）与 `fence_acl_guard`（真机 ACL 用例的串行闸）。
//! 不管：任何业务装配；夹具只造空目录与一把进程内锁。
//! 联动：只在 `#[cfg(test)]` 下编译，内核各测试模块经 `crate::testkit` 取。

use std::path::PathBuf;

/// 目的：隔离落点 `<workspace>/target/test-scratch/kernel/<name>`。每次先清空再建。
pub(crate) fn scratch(name: &str) -> PathBuf {
    // 先把工作区根规范化，再去掉 Windows 的 \\?\ 前缀——用例按产品平时的写法比较路径。
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let workspace = plain(std::fs::canonicalize(&workspace).unwrap_or(workspace));
    let d = workspace
        .join("target")
        .join("test-scratch")
        .join("kernel")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("建内核测试隔离根");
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

#[cfg(not(windows))]
fn plain(path: PathBuf) -> PathBuf {
    path
}

/// 目的：真机围栏用例的串行闸。写/还原目录 DACL 是本机全局副作用，并发跑会互相打断。
#[cfg(windows)]
pub(crate) fn fence_acl_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
