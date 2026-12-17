//! 目的：`solomni module-run` 独立直跑器的进程级验收：不启动产品、只读 module.yaml、参数/退出码与 stdin JSON 契约。
//! 管：list、工具 --help、参数 JSON 直跑、向上发现、缺参用法错误与无产品副作用。
//! 不管：产品内模块工具的动作面（runtime / tools 单元已有用例）。
//! 联动：src/presentation/cli/module_run.rs、src/presentation/cli/standalone.rs、crates/kernel/src/kernel/api/process.rs。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::probe::{bin, scratch};

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("跑 solomni module-run")
}

/// 目的：建一个只含 `module.yaml` 与一个 Node 工具的最小模块；目录名与 id 一致。
fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let base = scratch(tag);
    let module = base.join("probe");
    fs::create_dir_all(module.join("tools")).unwrap();
    fs::write(
        module.join("module.yaml"),
        [
            "id: probe",
            "version: 0.1.0",
            "brief: 直跑器测试模块",
            "system: 这是 module-run 的测试夹具。",
            "tools:",
            "  greet:",
            "    command: node tools/echo.js",
            "    desc: 回显参数",
            "    params:",
            "      name:",
            "        type: string",
            "        positional: 1",
            "        required: true",
            "        desc: 名字",
            "  echo:",
            "    command: node tools/echo.js",
            "    desc: 收整段 JSON",
            "",
        ]
        .join("\n"),
    )
    .unwrap();
    fs::write(
        module.join("tools/echo.js"),
        [
            "let s = '';",
            "process.stdin.setEncoding('utf8');",
            "process.stdin.on('data', (c) => { s += c; });",
            "process.stdin.on('end', () => {",
            "  const args = s ? JSON.parse(s) : {};",
            "  process.stdout.write(JSON.stringify(args) + '\\n');",
            "});",
            "",
        ]
        .join("\n"),
    )
    .unwrap();
    (base, module)
}

/// 目的：list、--help 与直跑经同一份 module.yaml；cwd 不出现产品目录，stdout 只留工具自己的输出。
#[test]
fn module_run_lists_helps_and_runs_without_product_boot() {
    let (base, module) = fixture("module-run-smoke");
    let cwd = base.join("cwd");
    fs::create_dir_all(&cwd).unwrap();
    let module = module.to_string_lossy().into_owned();

    let list = run(&cwd, &["module-run", "--module", &module, "list"]);
    assert!(
        list.status.success(),
        "{}",
        String::from_utf8_lossy(&list.stderr)
    );
    let listing = String::from_utf8_lossy(&list.stdout);
    assert!(
        listing.contains("probe") && listing.contains("greet"),
        "{listing}"
    );

    let help = run(
        &cwd,
        &["module-run", "--module", &module, "greet", "--help"],
    );
    assert!(
        help.status.success(),
        "{}",
        String::from_utf8_lossy(&help.stderr)
    );
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_text.contains("module-run") && help_text.contains("name"),
        "{help_text}"
    );

    let top = run(&cwd, &["--help"]);
    assert!(
        top.status.success(),
        "{}",
        String::from_utf8_lossy(&top.stderr)
    );
    assert!(String::from_utf8_lossy(&top.stdout).contains("module-run"));
    let flag_help = run(&cwd, &["--help", "module-run"]);
    assert!(
        flag_help.status.success(),
        "{}",
        String::from_utf8_lossy(&flag_help.stderr)
    );
    assert!(String::from_utf8_lossy(&flag_help.stdout).contains("--module"));

    let run_out = run(&cwd, &["module-run", "--module", &module, "greet", "Ada"]);
    assert!(
        run_out.status.success(),
        "{}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let value: serde_json::Value =
        serde_json::from_slice(&run_out.stdout).expect("工具 stdout 是 JSON");
    assert_eq!(value["name"], "Ada");
    assert!(!base.join(".home").exists(), "module-run 不应建立产品目录");
    assert_eq!(fs::read_dir(&cwd).unwrap().count(), 0, "cwd 不应被写入");
}

/// 目的：省略 --module 时从当前目录向上找最近的 module.yaml。
#[test]
fn module_run_discovers_manifest_upwards() {
    let (_base, module) = fixture("module-run-up");
    let cwd = module.join("a").join("b");
    fs::create_dir_all(&cwd).unwrap();
    let out = run(&cwd, &["module-run", "list"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("probe") && text.contains("greet"), "{text}");
}

/// 目的：缺参时走声明的用法错误（exit 2）且不启动工具。
#[test]
fn module_run_missing_required_argument_is_usage_error() {
    let (base, module) = fixture("module-run-missing");
    let cwd = base.join("cwd");
    fs::create_dir_all(&cwd).unwrap();
    let module = module.to_string_lossy().into_owned();
    let out = run(&cwd, &["module-run", "--module", &module, "greet"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        out.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("name"), "{err}");
}

/// 目的：目录里没有 module.yaml 时是用法错误而不是产品装配。
#[test]
fn module_run_without_manifest_is_usage_error() {
    let base = scratch("module-run-no-manifest");
    let empty = base.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let out = run(
        &base,
        &["module-run", "--module", &empty.to_string_lossy(), "list"],
    );
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("module.yaml"), "{err}");
    assert!(!base.join(".home").exists());

    let help = run(&base, &["module-run", "--help"]);
    assert!(
        help.status.success(),
        "{}",
        String::from_utf8_lossy(&help.stderr)
    );
    assert!(String::from_utf8_lossy(&help.stdout).contains("--module"));
}
