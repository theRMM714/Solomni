//! 目的：shell-only 的会话工具门——按实际执行目标的 OS 生成 shim 入口，私有目录的请求/响应队列，shim 在 shell 里调用。
//! 管：shim 落盘与 PATH 前缀、队列轮询、用本回合完整工具面执行、响应回写；前端语法与路径按 guest OS 或宿主选。
//! 不管：工具实现、CLI 人类门、围栏（sandbox 执行面）。
//! 联动：`tools::run_shell` 在 ShellOnly 模式调用；队列在 `kernel::api::control`。

mod unix;
mod windows;

use crate::kernel::api::control::{ControlError, Queue};
use crate::kernel::api::fs;
use crate::kernel::api::types::ToolOutcome;
use crate::units::business::agentloop::domain::member_tools::MemberTools;
use crate::units::business::sandbox::api::GuestOs;
use crate::units::business::sandbox::api::{ExecOutcome, ExecRequest};
use crate::units::pure::exec_model::api::ResultBudget;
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
        Some(_) => unix::prefix(
            &view_py,
            Some(crate::units::business::vm::api::MINI_GUEST_PATH),
            "python3",
        ),
        None if crate::kernel::api::platform::IS_WINDOWS => windows::prefix(&host_py),
        None => unix::prefix(&host_py, None, "python"),
    };
    *script = format!("{}{}", prefix, script);
    Ok(())
}

/// 目的：跑一次 shell，并在它存活期间服务 shim 请求。
/// 返回：执行结果。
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
        let watcher = s.spawn(move || {
            serve(&mut worker, &queue, &stop_for_worker, cancel);
        });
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
        if cli_gate_skips(worker, id) {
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

fn op_for_id(worker: &MemberTools, id: &str) -> Option<solomni_cli::Op> {
    use solomni_cli::{Executor, Op, OpBook, Phase, Runtime, ToolSchema};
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
        boundary: solomni_cli::Boundary::FencedProcess,
        confirm: false,
        cli: Vec::new(),
        human: true,
        agent: true,
        engine: false,
        visibility: "user".to_string(),
        runtime: Runtime::Services,
        schema,
        json: None,
    })
}

fn cli_schema_json(
    worker: &MemberTools,
    id: &str,
    op: &solomni_cli::Op,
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
        "usage": solomni_cli::usage_named(op, &format!("solomni {path}")),
        "params": &op.schema.params,
        "json_schema": op.schema.to_json_schema(),
        "exit_codes": {
            "0": "成功",
            "1": "执行失败",
            "2": "用法或确认门槛不对",
            "3": "工具执行失败（参数解析通过，但结果 ok=false）",
        },
        "bulk_args": {
            "--args-json": "<JSON 对象：整段参数，省掉逐旗语；Windows PowerShell 5.1 会剥双引号>",
            "--args-file": "<路径：从文件读同一份 JSON 对象；可带 UTF-8 BOM；优先用这个>",
        },
    });
    if let Some(json) = &op.json {
        doc["json"] = serde_json::Value::String(json.clone());
    }
    doc
}

fn cli_help_text(op: &solomni_cli::Op, path: &str) -> String {
    let head = format!("solomni {path}");
    let mut out = format!(
        "{}\n  {}\n",
        solomni_cli::usage_named(op, &head),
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
    out.push_str("通用旗语：--schema（JSON 契约）/ --help（本帮助）/ --json（结果包成 JSON）；");
    out.push_str(
        "--args-file <路径> 可传整段 JSON（文件可带 UTF-8 BOM，优先）；--args-json '<JSON 对象>' 在 Windows PowerShell 5.1 会剥掉内嵌双引号。\n",
    );
    out.push_str(
        "退出码：0 成功 / 1 执行失败 / 2 用法或确认门槛不对 / 3 工具执行失败（ok=false）。\n",
    );
    out.push_str(&format!("参数契约：{head} --schema\n"));
    out
}

/// 目的：`solomni tool run --help` 的组级帮助——说明用法、整段 JSON 传参与可用目标，
///   避免模型想确认 --args-json / --args-file 时只得到“没有这个命令”。
fn cli_tool_run_help(worker: &MemberTools) -> String {
    let mut out = String::from(
        "用法：solomni tool run <id> [参数…] [--schema | --help | --json]\n\
         整段 JSON：--args-file <路径> 优先（文件可带 UTF-8 BOM）；--args-json 在 Windows PowerShell 5.1 会剥掉内嵌双引号。\n\
         退出码：0 成功 / 1 执行失败 / 2 用法或确认门槛不对 / 3 工具执行失败（结果 ok=false）。\n\
         单个工具的参数契约用 `solomni tool run <id> --schema`（JSON）或 --help（文本）；两者是同一份契约，不必都查。\n\
         本席可用 tool run 目标：\n",
    );
    for id in &worker.face.allowed {
        let path = cli_path_for(worker, id);
        if path.starts_with("tool run ") {
            out.push_str(&format!("  - solomni {path}\n"));
        }
    }
    out
}

/// 目的：顶层 `solomni --help` 给用法与索引入口；命令清单仍在【本会话工具卡】。
fn cli_root_help() -> String {
    "用法：solomni <命令路径> [参数…] [--schema | --help | --json]\n\
     本席可用命令与一句话摘要见【本会话工具卡】；机器可读的命令索引用 `solomni --schema`。\n\
     单个命令的契约用 `solomni <命令路径> --schema`；整段 JSON 优先用 --args-file <路径>（--args-json 在 Windows PowerShell 5.1 会剥双引号）。\n\
     退出码：0 成功 / 1 执行失败 / 2 用法或确认门槛不对 / 3 工具执行失败（结果 ok=false）。\n"
        .to_string()
}

fn cli_schema_index(worker: &MemberTools) -> String {
    let mut commands = Vec::new();
    for id in &worker.face.allowed {
        if cli_gate_skips(worker, id) {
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

/// 目的：这条能力是否不进入 shell-only 的 CLI 门。
/// 约束：元工具不投影成 CLI；`fenced_process` 里只有 filetools 可由 CLI 门经 `run_one` 交给
///   `ExecKind::FileTools` 受围 helper，`shell` 不提供 CLI 入口（模型只用 shell 工具本身）。
fn cli_gate_skips(worker: &MemberTools, id: &str) -> bool {
    crate::units::pure::tool_names::api::is_meta(id)
        || (worker.face.commands.boundary_of(id) == Some(solomni_cli::Boundary::FencedProcess)
            && !id.starts_with("filetools_"))
}

/// 目的：`solomni filetools --help` 的组级帮助——列出本席可用的 filetools 动作。
fn cli_filetools_help(worker: &MemberTools) -> String {
    let mut out = String::from(
        "用法：solomni filetools <动作> [参数…] [--help | --schema] [--json]\n  文件工具：读、列、搜、比较、写、改、补丁、删、移\n\n动作\n",
    );
    for id in &worker.face.allowed {
        if !id.starts_with("filetools_") {
            continue;
        }
        let path = cli_path_for(worker, id);
        let action = path.strip_prefix("filetools ").unwrap_or(&path);
        let summary = worker
            .face
            .catalog
            .iter()
            .find(|i| &i.id == id)
            .map(|i| i.summary.clone())
            .unwrap_or_else(|| {
                worker
                    .face
                    .commands
                    .commands()
                    .iter()
                    .find(|c| &c.name == id)
                    .map(|c| c.brief.clone())
                    .unwrap_or_default()
            });
        out.push_str(&format!("  {action:<20} {summary}\n"));
    }
    out.push_str(
        "\n查看参数：solomni filetools <动作> --help\n契约：solomni filetools <动作> --schema\n",
    );
    out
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
    op: &solomni_cli::Op,
    path: &str,
    rest: &[String],
) -> Result<serde_json::Value, String> {
    use solomni_cli::parse;
    // 沿用 tool run 已有的 --args-json / --args-file 整段参数入口。
    let mut direct: Option<serde_json::Value> = None;
    let mut i = 0usize;
    while i < rest.len() {
        match rest[i].as_str() {
            "--args-json" => {
                let raw = rest
                    .get(i + 1)
                    .ok_or_else(|| "--args-json 缺值".to_string())?;
                direct = Some(
                    serde_json::from_str(raw).map_err(|e| {
                        format!(
                            "--args-json 不是合法 JSON：{e}。Windows PowerShell 5.1 会剥掉参数里的双引号：改用 --args-file <路径> 或逐旗语（文件可带 UTF-8 BOM）"
                        )
                    })?,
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
                // Windows PowerShell 5.1 的 `Set-Content -Encoding UTF8` 会写 BOM；它不属于 JSON 正文。
                let raw = raw.trim_start_matches('\u{feff}');
                direct = Some(
                    serde_json::from_str(raw)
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
                    solomni_cli::fault_text(&format!("solomni {path}"), &op.schema, &fault)
                ));
            }
            v
        }
        None => {
            let words: Vec<&str> = rest.iter().map(String::as_str).collect();
            parse(op, &words).map_err(|fault| {
                format!(
                    "[用法] {}",
                    solomni_cli::fault_text(&format!("solomni {path}"), &op.schema, &fault)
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
        if m.help {
            return (true, cli_root_help(), 0);
        }
        return (true, worker.tool_card_block(), 0);
    }
    if m.rest.iter().map(String::as_str).eq(["tool", "run"]) {
        if m.help {
            return (true, cli_tool_run_help(worker), 0);
        }
        if m.schema {
            return (
                true,
                serde_json::json!({
                    "command": "solomni tool run",
                    "usage": "solomni tool run <id> [参数…] [--schema | --help | --json]",
                    "bulk_args": {
                        "--args-json": "<JSON 对象：整段参数，省掉逐旗语；Windows PowerShell 5.1 会剥双引号>",
                        "--args-file": "<路径：从文件读同一份 JSON 对象；可带 UTF-8 BOM；优先用这个>",
                    },
                    "note": "单个工具的契约用 `solomni tool run <id> --schema`。",
                    "exit_codes": { "0": "成功", "1": "执行失败", "2": "用法或确认门槛不对", "3": "工具执行失败（结果 ok=false）" },
                })
                .to_string(),
                0,
            );
        }
        return (
            false,
            "用法：solomni tool run <id> [参数…]；帮助用 solomni tool run --help，契约用 solomni tool run <id> --schema".to_string(),
            2,
        );
    }
    if m.rest.iter().map(String::as_str).eq(["filetools"]) {
        if m.help {
            return (true, cli_filetools_help(worker), 0);
        }
        if m.schema {
            let mut commands = Vec::new();
            for id in &worker.face.allowed {
                if !id.starts_with("filetools_") {
                    continue;
                }
                let path = cli_path_for(worker, id);
                commands.push(serde_json::json!({
                    "command": format!("solomni {path}"),
                    "schema": format!("solomni {path} --schema"),
                }));
            }
            return (
                true,
                serde_json::to_string_pretty(&serde_json::json!({
                    "command": "solomni filetools",
                    "commands": commands,
                }))
                .unwrap_or_default(),
                0,
            );
        }
        return (
            false,
            "用法：solomni filetools <动作> [参数…]；动作清单用 solomni filetools --help"
                .to_string(),
            2,
        );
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
    let args_json = serde_json::to_string(&args).unwrap_or_else(|_| "{}".to_string());
    let ctl = crate::units::business::agentloop::engine::tools::CallCtl {
        ask: None,
        cancel,
        budget: ResultBudget::full(),
    };
    let (_, outcome, _) = crate::units::business::agentloop::engine::tools::run_one(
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

pub(crate) fn answer(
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
