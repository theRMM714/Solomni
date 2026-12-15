//! 目的：`solomni work` 独立 CLI 的进程级验收：不启动产品、不产生产品目录，实例与根分离。
//! 管：独立分派、init/status/add/commit、根占用与无产品副作用。
//! 不管：产品工作区/会话接入（产品单元测试）。
//! 联动：crates/work、src/main.rs。

use std::fs;
use std::process::Command;

use crate::probe::{bin, scratch};

fn run(cwd: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("跑 solomni work")
}

/// 目的：在空目录里用独立 work CLI 完成 init/add/commit/status；不生成 `.home`、日志或产品目录。
#[test]
fn work_cli_runs_before_product_boot() {
    let base = scratch("work-cli");
    let cwd = base.join("cwd");
    let root = base.join("project");
    let home = base.join("config").join(".work");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&root).unwrap();
    let out = run(
        &cwd,
        &[
            "work",
            "init",
            "--home",
            &home.to_string_lossy(),
            "--root",
            &root.to_string_lossy(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(home.join("config.yaml").is_file());
    assert!(!root.join(".work").exists());
    fs::write(root.join("a.txt"), "v1").unwrap();
    for args in [
        vec!["work", "add", "--home", &home.to_string_lossy(), "a.txt"],
        vec![
            "work",
            "commit",
            "--home",
            &home.to_string_lossy(),
            "-m",
            "v1",
        ],
        vec!["work", "status", "--home", &home.to_string_lossy()],
    ] {
        let out = run(&cwd, &args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = run(&cwd, &["work", "log", "--home", &home.to_string_lossy()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success());
    assert!(text.contains("v1"), "{text}");
    // 没有产品根/设置/日志等启动副作用。
    let entries: Vec<String> = fs::read_dir(&cwd)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        entries.is_empty(),
        "独立命令不应在 cwd 产生产品文件：{entries:?}"
    );
    assert!(!base.join(".home").exists());
}

/// 目的：产品顶层帮助把 work 列为一级资源，但 work 自己由 crate 帮助提供。
#[test]
fn product_help_lists_work_resource() {
    let base = scratch("work-help");
    let out = run(&base, &["--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("work"), "{text}");
}
