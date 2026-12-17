//! 目的：`solomni help` 独立入口的进程级验收：空目录出静态目录与 topic 详情，不启产品。
//! 管：`help` / `help --all` / `help <topic>` / `help --help` / 未知 topic 与无产品副作用。
//! 不管：带 Faces 的模块/工具 topic（TUI 路径保留）。
//! 联动：src/presentation/cli/standalone.rs、src/presentation/cli/catalog.rs。

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use crate::probe::{bin, scratch};

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("跑 solomni help")
}

/// 目的：help 的静态目录与 topic 详情不取产品根、不读设置，空目录可答。
#[test]
fn help_and_static_topics_run_without_product_boot() {
    let base = scratch("help-standalone");
    let cwd = base.join("cwd");
    fs::create_dir_all(&cwd).unwrap();

    let out = run(&cwd, &["help"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("终端转录工作台"), "{text}");
    assert!(
        text.contains("module-run") && text.contains("work"),
        "{text}"
    );

    let all = run(&cwd, &["help", "--all"]);
    assert!(
        all.status.success(),
        "{}",
        String::from_utf8_lossy(&all.stderr)
    );
    assert!(String::from_utf8_lossy(&all.stdout).contains("--probe-tools"));

    let detail = run(&cwd, &["help", "session", "create"]);
    assert!(
        detail.status.success(),
        "{}",
        String::from_utf8_lossy(&detail.stderr)
    );
    assert!(String::from_utf8_lossy(&detail.stdout).contains("session create"));

    let version = run(&cwd, &["help", "version"]);
    assert!(
        version.status.success(),
        "{}",
        String::from_utf8_lossy(&version.stderr)
    );
    assert!(String::from_utf8_lossy(&version.stdout).contains("版本与构建档位"));

    let help_flag = run(&cwd, &["help", "--help"]);
    assert!(help_flag.status.success());
    assert!(String::from_utf8_lossy(&help_flag.stdout).contains("命令手册与旗语规范"));

    let bad = run(&cwd, &["help", "definitely-nope"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("没有这个资源"));

    assert!(!base.join(".home").exists(), "help 不应建立产品目录");
    assert_eq!(fs::read_dir(&cwd).unwrap().count(), 0);
}
