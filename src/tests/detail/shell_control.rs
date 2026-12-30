//! 目的：shell-only 工具门在真实落盘与真实子进程上的边界用例。
//! 管：私有 shim 落盘、guest / 宿主前缀选择、bash 语法解析、CLI 工具门 schema 与 BOM 参数文件。
//! 不管：请求队列轮询与工具执行（在 `shell_control.rs` 的生产路径）；命令书面（presentation）。
//! 联动：`src/units/business/agentloop/detail/shell_control.rs`；隔离根 `tests::scratch`。

use crate::presentation::cli::catalog::command_book;
use crate::tests::builders::native_member;
use crate::tests::scratch;
use crate::units::business::agentloop::detail::shell_control::{answer, prepare};
use crate::units::business::agentloop::domain::member_tools::catalog_of;
use crate::units::business::sandbox::api::GuestOs;
use crate::units::pure::registry_model::api::ToolMode;

fn prepared(name: &str, guest_os: Option<GuestOs>, cwd_view: &str) -> (String, std::path::PathBuf) {
    let private = scratch(name).join("private");
    let mut script = "echo ok".to_string();
    prepare(&private, cwd_view, guest_os, &mut script).expect("写 shell-only 前缀");
    assert!(private.join(".solomni").join("solomni.py").is_file());
    (script, private)
}

#[test]
fn linux_guest_gets_posix_prefix_and_guest_visible_shim() {
    let (script, private) = prepared(
        "shell-control-linux-guest",
        Some(GuestOs::Linux),
        "/solomni-host/d/work/private",
    );
    assert!(
        script.starts_with("solomni() {"),
        "Linux guest 必须用 POSIX 函数前缀：{script}"
    );
    assert!(
        script.contains("'/solomni-host/d/work/private/.solomni/solomni.py'"),
        "shim 必须是 guest 可见路径：{script}"
    );
    assert!(
        script.contains("'/opt/solomni/bin/solomni'"),
        "guest filetools 应直通新 mini：{script}"
    );
    assert!(
        script.contains("else python3 '"),
        "guest 只有 python3，不能生成找不到的 python：{script}"
    );
    assert!(script.ends_with("echo ok"));
    assert!(!script.contains("function global:solomni"));
    #[cfg(unix)]
    {
        let out = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .output()
            .expect("调用 bash -n");
        assert!(
            out.status.success(),
            "Linux guest 脚本必须能被 bash 解析：{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(private.parent().expect("私有根"));
}

#[test]
fn windows_guest_gets_powershell_prefix_and_guest_visible_shim() {
    let (script, private) = prepared(
        "shell-control-windows-guest",
        Some(GuestOs::Windows),
        "C:\\work\\private",
    );
    assert!(
        script.starts_with("function global:solomni { python '"),
        "Windows guest 必须用 PowerShell 函数前缀：{script}"
    );
    assert!(
        script.contains("'C:\\work\\private\\.solomni\\solomni.py'"),
        "Windows guest 的 shim 必须是 guest 路径：{script}"
    );
    assert!(script.ends_with("echo ok"));
    assert!(!script.contains("solomni() {"));
    let _ = std::fs::remove_dir_all(private.parent().expect("私有根"));
}

#[test]
fn host_keeps_host_path_prefix() {
    let view = if cfg!(windows) {
        "Z:\\not-the-host-path"
    } else {
        "/not-the-host-path"
    };
    let (script, private) = prepared("shell-control-host", None, view);
    let host_py = private
        .join(".solomni")
        .join("solomni.py")
        .to_string_lossy()
        .into_owned();
    assert!(script.contains(&host_py), "本机档继续用宿主路径：{script}");
    assert!(!script.contains(view), "本机档不能误用视图路径：{script}");
    if cfg!(windows) {
        assert!(
            script.starts_with("function global:solomni { python '"),
            "Windows 本机档只能走 shim，不能再把 filetools 直通到宿主 exe：{script}"
        );
        assert!(!script.contains("if ($args.Count"), "{script}");
    } else {
        assert!(
            script.starts_with("solomni() { python '"),
            "POSIX 本机档只能走 shim，不能再把 filetools 直通到宿主 exe：{script}"
        );
        assert!(!script.contains("= \"filetools\" ]"), "{script}");
    }
    assert!(script.ends_with("echo ok"));
    let _ = std::fs::remove_dir_all(private.parent().expect("私有根"));
}

#[test]
fn shell_cli_gate_routes_filetools_but_not_shell() {
    let mut tools = native_member("a1", Vec::new(), Default::default(), Default::default())
        .tools
        .expect("成员带工具环境");
    let book = command_book().expect("命令簿可构建").clone();
    let allowed = vec![String::from("filetools_read"), String::from("shell")];
    tools.face.mode = ToolMode::ShellOnly;
    tools.face.commands = book.clone();
    tools.face.allowed = allowed.clone();
    tools.face.catalog = catalog_of(&allowed, &tools.face.modules, &book);
    let cancel = std::sync::atomic::AtomicBool::new(false);

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["filetools", "read", "--help"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 0, "{out}");
    let help = out["output"].as_str().unwrap_or_default();
    assert!(
        help.contains("solomni filetools read") && help.contains("参数契约"),
        "filetools 动作应经 CLI 门给同一份帮助：{out}"
    );

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["filetools", "--help"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 0, "{out}");
    let group = out["output"].as_str().unwrap_or_default();
    assert!(
        group.contains("solomni filetools <动作>") && group.contains("read"),
        "filetools 组级帮助应列出可用动作：{out}"
    );

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["filetools"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 2, "{out}");

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["tool", "run", "shell"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 2, "shell 不能被 CLI 门当成命令执行：{out}");
    assert!(
        out["output"]
            .as_str()
            .unwrap_or_default()
            .contains("没有这个 solomni 命令"),
        "{out}"
    );
}

#[test]
fn shell_cli_uses_allowed_face_for_schema_and_execution() {
    let mut tools = native_member("a1", Vec::new(), Default::default(), Default::default())
        .tools
        .expect("成员带工具环境");
    let book = command_book().expect("命令簿可构建").clone();
    let allowed = vec![
        "fork_session".to_string(),
        "tool_search".to_string(),
        "tool_help".to_string(),
    ];
    tools.face.mode = ToolMode::ShellOnly;
    tools.face.commands = book.clone();
    tools.face.allowed = allowed.clone();
    tools.face.catalog = catalog_of(&allowed, &tools.face.modules, &book);
    let cancel = std::sync::atomic::AtomicBool::new(false);

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["session", "fork", "--schema"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 0, "{out}");
    let doc: serde_json::Value = serde_json::from_str(out["output"].as_str().unwrap()).unwrap();
    assert_eq!(doc["id"], "fork_session");
    assert_eq!(doc["params"]["session_id"]["required"], true);
    assert!(
        doc["exit_codes"]["3"].as_str().is_some(),
        "schema 要说明工具执行失败的退出码 3：{doc}"
    );
    assert!(
        doc["bulk_args"]["--args-file"].as_str().is_some(),
        "schema 要说明 --args-json / --args-file 的整段传参：{doc}"
    );

    // 组级帮助：`solomni tool run --help` 应回答整段 JSON 与可用目标，而不是落进未知命令。
    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["tool", "run", "--help"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 0, "{out}");
    let help = out["output"].as_str().unwrap();
    assert!(
        help.contains("--args-json")
            && help.contains("--args-file")
            && help.contains("tool run <id>"),
        "组级帮助要回答整段 JSON 怎么传：{help}"
    );
    assert!(
        help.contains("Windows PowerShell 5.1") && help.contains("优先"),
        "组级帮助要说清 PowerShell 5.1 的引号陷阱并优先 --args-file：{help}"
    );

    // 顶层 --help 给用法与索引入口，不重印整张工具卡。
    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["--help"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 0, "{out}");
    let help = out["output"].as_str().unwrap();
    assert!(
        help.contains("用法：solomni")
            && !help.contains("[工具]")
            && help.contains("solomni --schema"),
        "顶层帮助应给用法与索引入口，不重印工具卡：{help}"
    );

    // PowerShell 5.1 写出的 --args-file 可能带 UTF-8 BOM：读入后要剥掉再解析。
    let bom_dir = scratch("shell-cli-bom");
    let bom = bom_dir.join("fork-args.json");
    let payload = serde_json::json!({ "session_id": "none", "line": 1 }).to_string();
    std::fs::write(&bom, format!("\u{feff}{payload}")).expect("写带 BOM 的 args 文件");
    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["session", "fork", "--args-file", bom.to_string_lossy()] }),
        &cancel,
    );
    let text = out["output"].as_str().unwrap_or_default();
    assert!(
        !text.contains("不是合法 JSON") && !text.contains("不是合法 json"),
        "带 BOM 的 --args-file 要剥掉 BOM 再解析：{out}"
    );

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["tool", "run", "tool_help", "--id", "fork_session"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 2, "{out}");
    assert!(
        out["output"]
            .as_str()
            .unwrap()
            .contains("没有这个 solomni 命令"),
        "{out}"
    );

    let out = answer(
        &mut tools,
        &serde_json::json!({ "argv": ["session", "create", "--kind", "single"] }),
        &cancel,
    );
    assert_eq!(out["exit"], 2, "{out}");
    assert!(
        out["output"]
            .as_str()
            .unwrap()
            .contains("没有这个 solomni 命令"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&bom_dir);
}
