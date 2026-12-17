//! 目的：`solomni version` 独立入口的进程级验收：不启产品、无产品资产也能出结果，帮助走同一注册表。
//! 管：version 文本、`--help version`、全局 `--version` 与前置旗语的用法错误。
//! 不管：TUI 的本地 `/version` 动作（由 shell 的本地分支保持）。
//! 联动：src/presentation/cli/standalone.rs、src/main.rs。

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use crate::probe::{bin, scratch};

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("跑 solomni version")
}

/// 目的：version 在空目录里直接出结果，帮助来自 standalone 注册表，前置旗语明确报用法错误。
#[test]
fn version_is_standalone_and_needs_no_product_assets() {
    let base = scratch("version-standalone");
    let cwd = base.join("cwd");
    fs::create_dir_all(&cwd).unwrap();

    let out = run(&cwd, &["version"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("solomni "), "{text}");
    assert!(!base.join(".home").exists(), "version 不应建立产品目录");
    assert_eq!(fs::read_dir(&cwd).unwrap().count(), 0);

    let help = run(&cwd, &["--help", "version"]);
    assert!(
        help.status.success(),
        "{}",
        String::from_utf8_lossy(&help.stderr)
    );
    assert!(String::from_utf8_lossy(&help.stdout).contains("版本与构建档位"));

    let global = run(&cwd, &["--version"]);
    assert!(global.status.success());
    assert!(String::from_utf8_lossy(&global.stdout).starts_with("solomni "));

    let flagged = run(&cwd, &["--json", "version"]);
    assert_eq!(flagged.status.code(), Some(2));
    let err = String::from_utf8_lossy(&flagged.stderr);
    assert!(err.contains("独立入口 version 要写在最前面"), "{err}");
}
