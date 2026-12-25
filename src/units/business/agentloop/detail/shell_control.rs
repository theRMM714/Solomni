//! 目的：shell-only 的会话工具门——按实际执行目标的 OS 生成 shim 入口，私有目录的请求/响应队列，shim 在 shell 里调用。
//! 管：shim 落盘与 PATH 前缀、队列轮询、用本回合完整工具面执行、响应回写；前端语法与路径按 guest OS 或宿主选。
//! 不管：工具实现、CLI 人类门、围栏（sandbox 执行面）。
//! 联动：`tools::run_shell` 在 ShellOnly 模式调用；队列在 `kernel::api::control`。

mod unix;
mod windows;

use crate::kernel::api::control::{ControlError, Queue};
use crate::kernel::api::fs;
use crate::units::business::agentloop::domain::member_tools::MemberTools;
use crate::units::business::sandbox::api::GuestOs;
use crate::units::business::sandbox::api::{ExecOutcome, ExecRequest};
use crate::units::business::tools::api::{ResultBudget, ToolOutcome};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const SHIM: &str = include_str!("shell_control/solomni.py");

/// 目的：建私有 shim 目录、写 Python shim、按实际执行目标选入口前缀并拼在用户脚本前。
/// 约束：guest 目标按 guest OS 选语法并用 guest 视图路径；本机目标按宿主 OS 与宿主路径选。
pub(crate) fn prepare(
    private: &Path,
    cwd_view: &str,
    guest_os: Option<GuestOs>,
    script: &mut String,
) -> Result<(), String> {
    let dir = private.join(".solomni");
    let _ = fs::remove_tree(&dir);
    fs::ensure_dir(&dir).map_err(|e| format!("建 shell 工具门目录失败：{}", e.message))?;
    fs::write(
        None,
        &dir.join("solomni.py"),
        SHIM.as_bytes(),
        fs::Expect::Any,
    )
    .map_err(|e| format!("写 solomni shim 失败：{}", e.message))?;
    let host_py = dir.join("solomni.py");
    let host_py = host_py.to_string_lossy();
    // guest 视图路径按 guest 方言拼接；不能用宿主 Path，否则跨方言时会混用分隔符。
    let sep = if guest_os == Some(GuestOs::Windows) {
        '\\'
    } else {
        '/'
    };
    let view_py = format!(
        "{}{}.solomni{}{}",
        cwd_view.trim_end_matches(['/', '\\']),
        sep,
        sep,
        "solomni.py"
    );
    let prefix = match guest_os {
        Some(GuestOs::Windows) => windows::prefix(&view_py),
        Some(_) => unix::prefix(&view_py),
        None if crate::kernel::api::platform::IS_WINDOWS => windows::prefix(&host_py),
        None => unix::prefix(&host_py),
    };
    *script = format!("{}{}", prefix, script);
    Ok(())
}

/// 目的：跑一次 shell，并在它存活期间服务 shim 请求。
pub(crate) fn run(ctx: &MemberTools, exec: &ExecRequest<'_>, cancel: &AtomicBool) -> ExecOutcome {
    let dir = ctx.face.bench.private.join(".solomni");
    let queue = match Queue::open(&dir) {
        Ok(q) => q,
        Err(e) => {
            return ExecOutcome::plain(ToolOutcome::new(
                false,
                format!("shell 工具门打不开：{:?}", e),
            ));
        }
    };
    let mut worker = ctx.clone();
    // 能力面（allowed）本来就不随模式收窄；CLI 工具门读同一份即可。
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let stop_for_worker = std::sync::Arc::clone(&stop);
    std::thread::scope(|s| {
        let watcher = s.spawn(|| serve(&mut worker, &queue, &stop_for_worker, cancel));
        let got = ctx.exec.run(exec);
        stop.store(true, Ordering::Relaxed);
        let _ = watcher.join();
        got
    })
}

fn serve(worker: &mut MemberTools, queue: &Queue, stop: &AtomicBool, cancel: &AtomicBool) {
    loop {
        let mut any = false;
        loop {
            match queue.take() {
                Ok(Some(msg)) => {
                    any = true;
                    let resp = match serde_json::from_slice::<serde_json::Value>(&msg.payload) {
                        Ok(req) => answer(worker, &req, cancel),
                        Err(_) => {
                            serde_json::json!({ "ok": false, "output": "请求不是合法 JSON", "exit": 2 })
                        }
                    };
                    let _ = queue.respond(
                        &msg.id,
                        serde_json::to_string(&resp).unwrap_or_default().as_bytes(),
                    );
                }
                Ok(None) => break,
                Err(ControlError::Io(e)) => {
                    let _ = e;
                    break;
                }
                Err(_) => break,
            }
        }
        if stop.load(Ordering::Relaxed) {
            if any {
                continue;
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// 目的：shell-only 的 solomni CLI 入口：只认人类 CLI 词法（资源 / 动作 / 旗语），按本席 allowed 判定后走成员工具执行面。
/// 约束：删除旧的 tool-id / JSON 协议；--schema 只描述不执行，--help 给文本；权限与提示词读同一份 allowed。
struct CliMods {
    help: bool,
    schema: bool,
    json: bool,
    rest: Vec<String>,
}

fn take_cli_mods(argv: &[String]) -> CliMods {
    let mut m = CliMods {
        help: false,
        schema: false,
        json: false,
        rest: Vec::new(),
    };
    let mut flags_done = false;
    for word in argv {
        if !flags_done {
            match word.as_str() {
                "--" => {
                    flags_done = true;
                    m.rest.push(word.clone());
                    continue;
                }
                "--json" => {
                    m.json = true;
                    continue;
                }
                "--help" | "-h" => {
                    m.help = true;
                    continue;
                }
                "--schema" => {
                    m.schema = true;
                    continue;
                }
                _ => {}
            }
        }
        m.rest.push(word.clone());
    }
    m
}

fn cli_path_for(worker: &MemberTools, id: &str) -> String {
    if let Some(info) = worker.face.catalog.iter().find(|i| i.id == id)
        && !info.cli_path.is_empty()
    {
        return info.cli_path.clone();
    }
    crate::units::business::agentloop::domain::member_tools::shell_cli_spelling(
        id,
        Some(&worker.face.commands),
        &worker.face.modules,
    )
}

fn cli_target(worker: &MemberTools, words: &[String]) -> Option<(String, usize)> {
    let mut best: Option<(String, usize)> = None;
    for id in &worker.face.allowed {
        if crate::units::pure::tool_names::api::is_meta(id)
            || crate::units::pure::tool_names::api::is_exec(id)
        {
            continue;
        }
        let path = cli_path_for(worker, id);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        if tokens.is_empty() || tokens.len() > words.len() {
            continue;
        }
        if !tokens
            .iter()
            .zip(words.iter())
            .all(|(p, w)| *p == w.as_str())
        {
            continue;
        }
        if best.as_ref().is_none_or(|(_, n)| tokens.len() > *n) {
            best = Some((id.clone(), tokens.len()));
        }
    }
    best
}

fn op_for_id(worker: &MemberTools, id: &str) -> Option<crate::units::business::tools::api::Op> {
    use crate::units::business::tools::api::{Executor, Op, OpBook, Phase, Runtime, ToolSchema};
    let ops = OpBook::from_commands(&worker.face.commands);
    if let Some(op) = ops.ops().iter().find(|op| op.id == id) {
        return Some(op.clone());
    }
    let (module, name) = id.split_once('.')?;
    let mt = worker.face.modules.get(module)?;
    let desc = mt
        .descs
        .get(name)
        .cloned()
        .or_else(|| mt.services.get(name).map(|s| s.description.clone()))
        .unwrap_or_default();
    let schema = mt.books.get(name).cloned().unwrap_or(ToolSchema {
        desc: desc.clone(),
        params: None,
        parallel: false,
    });
    Some(Op {
        id: id.to_string(),
        aliases: Vec::new(),
        group: format!("模块 {module}"),
        brief: desc.clone(),
        phase: Phase::Core,
        executor: Executor::Core,
        confirm: false,
        cli: Vec::new(),
        tool: true,
        visibility: "user".to_string(),
        runtime: Runtime::Services,
        schema,
        json: None,
    })
}

fn cli_schema_json(
    worker: &MemberTools,
    id: &str,
    op: &crate::units::business::tools::api::Op,
    path: &str,
) -> serde_json::Value {
    let desc = worker
        .face
        .commands
        .commands()
        .iter()
        .find(|c| c.name == id)
        .and_then(|c| c.desc.clone())
        .unwrap_or_else(|| op.schema.desc.clone());
    let mut doc = serde_json::json!({
        "id": id,
        "command": format!("solomni {path}"),
        "summary": op.brief,
        "description": desc,
        "usage": crate::units::business::tools::api::usage_named(op, &format!("solomni {path}")),
        "params": &op.schema.params,
        "json_schema": op.schema.to_json_schema(),
        "exit_codes": { "0": "成功", "1": "执行失败", "2": "用法或确认门槛不对" },
    });
    if let Some(json) = &op.json {
        doc["json"] = serde_json::Value::String(json.clone());
    }
    doc
}

fn cli_help_text(op: &crate::units::business::tools::api::Op, path: &str) -> String {
    let head = format!("solomni {path}");
    let mut out = format!(
        "{}\n  {}\n",
        crate::units::business::tools::api::usage_named(op, &head),
        op.brief.trim()
    );
    if let Some(params) = op.schema.params.as_ref()
        && !params.is_empty()
    {
        out.push_str("参数：\n");
        for (name, p) in params {
            let req = if p.required { "（必填）" } else { "" };
            out.push_str(&format!(
                "  --{} <{}>{}  {}\n",
                name,
                p.ty.name(),
                req,
                p.desc.trim()
            ));
        }
    }
    out.push_str(&format!("参数契约：{head} --schema\n"));
    out
}

fn cli_schema_index(worker: &MemberTools) -> String {
    let mut commands = Vec::new();
    for id in &worker.face.allowed {
        if crate::units::pure::tool_names::api::is_meta(id)
            || crate::units::pure::tool_names::api::is_exec(id)
        {
            continue;
        }
        let path = cli_path_for(worker, id);
        let summary = worker
            .face
            .catalog
            .iter()
            .find(|i| &i.id == id)
            .map(|i| i.summary.clone())
            .unwrap_or_default();
        commands.push(serde_json::json!({
            "command": format!("solomni {path}"),
            "summary": summary,
            "schema": format!("solomni {path} --schema"),
        }));
    }
    serde_json::to_string_pretty(&serde_json::json!({ "command": "solomni", "commands": commands }))
        .unwrap_or_default()
}

fn normalize_relative_paths(worker: &MemberTools, args: &mut serde_json::Value) {
    if let Some(obj) = args.as_object_mut() {
        for key in ["path", "workspace"] {
            if let Some(serde_json::Value::String(raw)) = obj.get_mut(key) {
                let p = std::path::PathBuf::from(&*raw);
                if !p.is_absolute() {
                    *raw = worker
                        .face
                        .bench
                        .private
                        .join(p)
                        .to_string_lossy()
                        .to_string();
                }
            }
        }
    }
}

fn parse_cli_arguments(
    worker: &MemberTools,
    op: &crate::units::business::tools::api::Op,
    path: &str,
    rest: &[String],
) -> Result<serde_json::Value, String> {
    use crate::units::business::tools::api::{arg_fault_text, parse_op};
    // 沿用 tool run 已有的 --args-json / --args-file：patch 这类自由格式工具靠它给 body。
    let mut direct: Option<serde_json::Value> = None;
    let mut i = 0usize;
    while i < rest.len() {
        match rest[i].as_str() {
            "--args-json" => {
                let raw = rest
                    .get(i + 1)
                    .ok_or_else(|| "--args-json 缺值".to_string())?;
                direct = Some(
                    serde_json::from_str(raw)
                        .map_err(|e| format!("--args-json 不是合法 JSON：{e}"))?,
                );
                i += 2;
            }
            "--args-file" => {
                let file = rest
                    .get(i + 1)
                    .ok_or_else(|| "--args-file 缺值".to_string())?;
                let file = std::path::PathBuf::from(file);
                let file = if file.is_absolute() {
                    file
                } else {
                    worker.face.bench.private.join(file)
                };
                let raw = std::fs::read_to_string(&file)
                    .map_err(|e| format!("读 --args-file 失败：{e}"))?;
                direct = Some(
                    serde_json::from_str(&raw)
                        .map_err(|e| format!("--args-file 不是合法 JSON：{e}"))?,
                );
                i += 2;
            }
            "--stdin" => {
                return Err(
                    "shell 里的 solomni 不支持 --stdin；用 --args-file 或 --args-json".to_string(),
                );
            }
            _ => i += 1,
        }
    }
    let value = match direct {
        Some(v) => {
            if !v.is_object() {
                return Err("--args-json / --args-file 必须以 JSON 对象开头".to_string());
            }
            if let Err(fault) = op.schema.check(&v) {
                return Err(format!(
                    "[用法] {}",
                    arg_fault_text(&format!("solomni {path}"), &op.schema, &fault)
                ));
            }
            v
        }
        None => {
            let words: Vec<&str> = rest.iter().map(String::as_str).collect();
            parse_op(op, &words).map_err(|fault| {
                format!(
                    "[用法] {}",
                    arg_fault_text(&format!("solomni {path}"), &op.schema, &fault)
                )
            })?
        }
    };
    Ok(value)
}

fn cli_answer(worker: &mut MemberTools, m: &CliMods, cancel: &AtomicBool) -> (bool, String, i32) {
    if m.rest.is_empty() {
        if m.schema {
            return (true, cli_schema_index(worker), 0);
        }
        return (true, worker.tool_card_block(), 0);
    }
    let Some((id, used)) = cli_target(worker, &m.rest) else {
        return (
            false,
            format!(
                "这一席没有这个 solomni 命令：solomni {}（看【本会话工具卡】里列出的命令）",
                m.rest.join(" ")
            ),
            2,
        );
    };
    let path = cli_path_for(worker, &id);
    let Some(op) = op_for_id(worker, &id) else {
        return (false, format!("没有可解析的命令实现：solomni {path}"), 2);
    };
    if m.schema {
        let doc = cli_schema_json(worker, &id, &op, &path);
        return (
            true,
            serde_json::to_string_pretty(&doc).unwrap_or_default(),
            0,
        );
    }
    if m.help {
        return (true, cli_help_text(&op, &path), 0);
    }
    let mut args = match parse_cli_arguments(worker, &op, &path, &m.rest[used..]) {
        Ok(v) => v,
        Err(e) => return (false, e, 2),
    };
    normalize_relative_paths(worker, &mut args);
    let (module, name) = id
        .split_once('.')
        .map(|(m, n)| (Some(m.to_string()), n.to_string()))
        .unwrap_or((None, id.clone()));
    let args_json = if crate::units::pure::tool_names::api::is_freeform(&name) {
        match args.get("body").and_then(|v| v.as_str()) {
            Some(body) => body.to_string(),
            None => return (false, "patch 需要 args.body（补丁正文）".to_string(), 2),
        }
    } else {
        serde_json::to_string(&args).unwrap_or_else(|_| "{}".to_string())
    };
    let ctl = crate::units::business::agentloop::engine::tools::CallCtl {
        ask: None,
        cancel,
        gate_facts: &[],
        budget: ResultBudget::full(),
    };
    let (_, outcome, _, _) = crate::units::business::agentloop::engine::tools::run_one(
        worker,
        module.as_deref(),
        &name,
        &args_json,
        &ctl,
    );
    let exit = if outcome.ok { 0 } else { 3 };
    if m.json {
        let text = serde_json::json!({ "ok": outcome.ok, "output": outcome.output, "exit": exit });
        return (
            outcome.ok,
            serde_json::to_string_pretty(&text).unwrap_or_default(),
            exit,
        );
    }
    (outcome.ok, outcome.output, exit)
}

fn answer(
    worker: &mut MemberTools,
    req: &serde_json::Value,
    cancel: &AtomicBool,
) -> serde_json::Value {
    let argv: Vec<String> = req
        .get("argv")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mods = take_cli_mods(&argv);
    let (ok, output, exit) = cli_answer(worker, &mods, cancel);
    serde_json::json!({ "ok": ok, "output": output, "exit": exit })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::business::sandbox::api::GuestOs;

    fn prepared(
        name: &str,
        guest_os: Option<GuestOs>,
        cwd_view: &str,
    ) -> (String, std::path::PathBuf) {
        let private = crate::tests::scratch(name).join("private");
        let mut script = "echo ok".to_string();
        prepare(&private, cwd_view, guest_os, &mut script).expect("写 shell-only 前缀");
        assert!(private.join(".solomni").join("solomni.py").is_file());
        (script, private)
    }

    #[test]
    fn linux_guest_gets_posix_prefix_and_guest_visible_shim() {
        let (script, _) = prepared(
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
    }

    #[test]
    fn windows_guest_gets_powershell_prefix_and_guest_visible_shim() {
        let (script, _) = prepared(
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
        assert!(script.ends_with("echo ok"));
    }

    #[test]
    fn shell_cli_uses_allowed_face_for_schema_and_execution() {
        use std::sync::Arc;
        let io = Arc::new(crate::tests::doubles::InMemorySysIo::new());
        io.seed(&["demo", "a1", "hello.txt"], "hello from memory");
        let file = crate::tests::doubles::p(&["demo", "a1", "hello.txt"]);
        let mut tools = crate::tests::builders::native_member(
            "a1",
            Arc::clone(&io),
            Vec::new(),
            Default::default(),
            Default::default(),
        )
        .tools
        .expect("成员带工具环境");
        let book = crate::presentation::cli::catalog::command_book()
            .expect("命令簿可构建")
            .clone();
        let allowed = vec![
            "read".to_string(),
            "fork_session".to_string(),
            "tool_help".to_string(),
        ];
        tools.face.mode = crate::units::pure::registry_model::api::ToolMode::ShellOnly;
        tools.face.commands = book.clone();
        tools.face.allowed = allowed.clone();
        tools.face.catalog = crate::units::business::agentloop::domain::member_tools::catalog_of(
            &allowed,
            &tools.face.modules,
            &book,
        );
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

        let out = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "read", "--path", file] }),
            &cancel,
        );
        assert_eq!(out["exit"], 0, "{out}");
        assert!(
            out["output"]
                .as_str()
                .unwrap()
                .contains("hello from memory"),
            "{out}"
        );

        let out = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "tool_help", "--id", "read"] }),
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
    }
}
