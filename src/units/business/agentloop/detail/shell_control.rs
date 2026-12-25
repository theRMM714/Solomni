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
use crate::units::business::tools::api::{
    ObservationFact, Observations, ResultBudget, ToolOutcome,
};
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
/// 参数：`gate_facts` 是这一批调用发出前的观察快照——shim 里的读写调用必须用同一份批前证据，
///   同一次 shell 里的 read 不能授权它后面的 edit（结果还没回给模型）。
/// 返回：执行结果 + 这次 shell 期间 worker 的观察账本；调用方按基线增量并回外层账本
///   （否则 shim 里的 read 只活在这个临时克隆里，下一次 edit 仍然看不到）。
pub(crate) fn run(
    ctx: &MemberTools,
    exec: &ExecRequest<'_>,
    cancel: &AtomicBool,
    gate_facts: &[ObservationFact],
) -> (ExecOutcome, Observations) {
    let dir = ctx.face.bench.private.join(".solomni");
    let queue = match Queue::open(&dir) {
        Ok(q) => q,
        Err(e) => {
            return (
                ExecOutcome::plain(ToolOutcome::new(
                    false,
                    format!("shell 工具门打不开：{:?}", e),
                )),
                Observations::default(),
            );
        }
    };
    let mut worker = ctx.clone();
    // 能力面（allowed）本来就不随模式收窄；CLI 工具门读同一份即可。
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let stop_for_worker = std::sync::Arc::clone(&stop);
    let (got, observations) = std::thread::scope(|s| {
        let watcher = s.spawn(move || {
            serve(&mut worker, &queue, &stop_for_worker, cancel, gate_facts);
            worker.observations
        });
        let got = ctx.exec.run(exec);
        stop.store(true, Ordering::Relaxed);
        let observed = watcher.join().unwrap_or_else(|_| Observations::default());
        (got, observed)
    });
    (got, observations)
}

fn serve(
    worker: &mut MemberTools,
    queue: &Queue,
    stop: &AtomicBool,
    cancel: &AtomicBool,
    gate_facts: &[ObservationFact],
) {
    loop {
        let mut any = false;
        loop {
            match queue.take() {
                Ok(Some(msg)) => {
                    any = true;
                    let resp = match serde_json::from_slice::<serde_json::Value>(&msg.payload) {
                        Ok(req) => answer(worker, &req, cancel, gate_facts),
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
    let name = id.split_once('.').map(|(_, n)| n).unwrap_or(id);
    if crate::units::pure::tool_names::api::is_freeform(name) {
        doc["freeform"] = serde_json::Value::String(
            "自由格式正文放 args.body；用 --args-file <JSON 文件> 传（优先；文件可带 UTF-8 BOM）；Windows PowerShell 5.1 会剥 --args-json 里的双引号。"
                .to_string(),
        );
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
    let name = op
        .id
        .split_once('.')
        .map(|(_, n)| n)
        .unwrap_or(op.id.as_str());
    if crate::units::pure::tool_names::api::is_freeform(name) {
        out.push_str("自由格式正文放 args.body：--args-file <JSON 文件>（优先；文件可带 UTF-8 BOM），或 --args-json（Windows PowerShell 5.1 会剥双引号）。\n");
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
         自由格式工具（如 patch）的正文放 args.body；用 --args-file <JSON 文件> 传（文件可带 UTF-8 BOM）。\n\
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

fn cli_answer(
    worker: &mut MemberTools,
    m: &CliMods,
    cancel: &AtomicBool,
    gate_facts: &[ObservationFact],
) -> (bool, String, i32) {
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
                    "note": "自由格式工具（如 patch）的正文放 args.body；单个工具的契约用 `solomni tool run <id> --schema`。",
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
        gate_facts,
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
    gate_facts: &[ObservationFact],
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
    let (ok, output, exit) = cli_answer(worker, &mods, cancel, gate_facts);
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
            "patch".to_string(),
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
            &[],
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

        // 自由格式工具（patch）必须说明正文怎么传。
        let out = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "patch", "--schema"] }),
            &cancel,
            &[],
        );
        assert_eq!(out["exit"], 0, "{out}");
        let doc: serde_json::Value = serde_json::from_str(out["output"].as_str().unwrap()).unwrap();
        assert!(
            doc["freeform"]
                .as_str()
                .is_some_and(|s| s.contains("args.body")),
            "patch schema 要说明 args.body 怎么传：{doc}"
        );

        // 组级帮助：`solomni tool run --help` 应回答整段 JSON 与可用目标，而不是落进未知命令。
        let out = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "--help"] }),
            &cancel,
            &[],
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
            &[],
        );
        assert_eq!(out["exit"], 0, "{out}");
        let help = out["output"].as_str().unwrap();
        assert!(
            help.contains("用法：solomni")
                && !help.contains("[工具]")
                && help.contains("solomni --schema"),
            "顶层帮助应给用法与索引入口，不重印工具卡：{help}"
        );

        let out = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "read", "--path", file] }),
            &cancel,
            &[],
        );
        assert_eq!(out["exit"], 0, "{out}");
        assert!(
            out["output"]
                .as_str()
                .unwrap()
                .contains("hello from memory"),
            "{out}"
        );

        // PowerShell 5.1 写出的 --args-file 可能带 UTF-8 BOM：读入后要剥掉再解析。
        let bom_dir = crate::tests::scratch("shell-cli-bom");
        let bom = bom_dir.join("read-args.json");
        let payload = serde_json::json!({ "path": file }).to_string();
        std::fs::write(&bom, format!("\u{feff}{payload}")).expect("写带 BOM 的 args 文件");
        let out = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "read", "--args-file", bom.to_string_lossy()] }),
            &cancel,
            &[],
        );
        assert_eq!(out["exit"], 0, "带 BOM 的 --args-file 应成功：{out}");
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
            &[],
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
            &[],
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

    /// 目的：shell-only 的写门禁只认批前快照；上一次 shell 的 read 必须能授权下一次 edit，
    /// 而同一次 shell 里 read 完立刻 edit（模型还没看到结果）仍要被拒。
    /// 边界：驱动的是 shim 的 answer 契约（与 CLI 子进程同一入口）；外层 run_branch 的合并由
    /// absorb_since 的账本测试与 run_batch 覆盖。
    #[test]
    fn shell_cli_read_authorizes_next_edit_but_not_same_snapshot() {
        use std::sync::Arc;
        let io = Arc::new(crate::tests::doubles::InMemorySysIo::new());
        io.seed(&["demo", "a1", "hello.txt"], "hello from memory\n");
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
        let allowed = vec!["read".to_string(), "edit".to_string()];
        tools.face.mode = crate::units::pure::registry_model::api::ToolMode::ShellOnly;
        tools.face.commands = book.clone();
        tools.face.allowed = allowed.clone();
        tools.face.catalog = crate::units::business::agentloop::domain::member_tools::catalog_of(
            &allowed,
            &tools.face.modules,
            &book,
        );
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let before: Vec<ObservationFact> = Vec::new();

        let read = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "read", "--path", file] }),
            &cancel,
            &before,
        );
        assert_eq!(read["exit"], 0, "{read}");
        assert!(
            read["output"]
                .as_str()
                .unwrap()
                .contains("hello from memory"),
            "{read}"
        );
        assert!(
            tools
                .observations
                .facts()
                .iter()
                .any(|f| f.source == crate::units::business::tools::api::ObservationSource::Read),
            "read 必须记观察事实：{:?}",
            tools.observations.facts()
        );

        // 同一次 shell 仍用批前空快照：read 的结果还没回给模型，不能授权紧随其后的 edit。
        let same = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "edit", "--path", file,
                "--old_string", "from", "--new_string", "to"] }),
            &cancel,
            &before,
        );
        assert_eq!(same["exit"], 3, "{same}");
        assert!(
            same["output"].as_str().unwrap().contains("FS_NOT_OBSERVED"),
            "{same}"
        );
        assert_eq!(
            io.get(&["demo", "a1", "hello.txt"]).as_deref(),
            Some("hello from memory\n"),
            "被拒时不能写盘"
        );

        // 下一次 shell 的批前快照带上了上一次的 read 事实 → edit 放行。
        let snapshot = tools.observations.facts().to_vec();
        let edit = answer(
            &mut tools,
            &serde_json::json!({ "argv": ["tool", "run", "edit", "--path", file,
                "--old_string", "from", "--new_string", "to"] }),
            &cancel,
            &snapshot,
        );
        assert_eq!(edit["exit"], 0, "{edit}");
        assert_eq!(
            io.get(&["demo", "a1", "hello.txt"]).as_deref(),
            Some("hello to memory\n"),
            "edit 应基于已观察版本落盘"
        );
        assert!(
            tools.observations.facts().len() > snapshot.len(),
            "edit 产生的新观察事实要留在账本：{:?}",
            tools.observations.facts()
        );
    }

    fn io_key(parts: &[&str]) -> String {
        crate::tests::doubles::p(parts)
    }

    /// 目的：用不依赖 Python 的沙箱替身走完整 run_batch → shell_control → shim 请求环：
    /// 同一 shell 里 read 后立刻 edit 必须被拒，run_batch 返回后 read 事实要回并外层账本，
    /// 下一次 shell 的 edit 才能看到它。
    struct ShimStub {
        runs: std::sync::Mutex<Vec<Vec<Vec<String>>>>,
        next: std::sync::atomic::AtomicUsize,
    }

    impl crate::units::business::sandbox::api::Sandbox for ShimStub {
        fn run(
            &self,
            req: &crate::units::business::sandbox::api::ExecRequest<'_>,
        ) -> crate::units::business::sandbox::api::ExecOutcome {
            let seq = self.runs.lock().expect("锁").remove(0);
            let queue = crate::kernel::api::control::Queue::open(req.cwd.join(".solomni"))
                .expect("打开 shim 队列");
            let mut ok = true;
            let mut output = String::new();
            for argv in seq {
                let id = format!("t{}", self.next.fetch_add(1, Ordering::Relaxed));
                let body = serde_json::json!({ "argv": argv }).to_string();
                queue.send(&id, body.as_bytes()).expect("发送 shim 请求");
                let raw = queue
                    .wait_response(&id, std::time::Duration::from_secs(5))
                    .expect("等 shim 响应");
                let v: serde_json::Value = serde_json::from_slice(&raw).expect("响应是 JSON");
                ok &= v["exit"].as_i64() == Some(0);
                output.push_str(v["output"].as_str().unwrap_or_default());
                output.push('\n');
            }
            crate::units::business::sandbox::api::ExecOutcome::plain(ToolOutcome::new(ok, output))
        }
    }

    #[test]
    fn shell_only_run_batch_merges_shim_observations_and_uses_batch_snapshot() {
        use crate::units::business::agentloop::api::{Planned, run_batch};
        use std::sync::Arc;
        let io = Arc::new(crate::tests::doubles::InMemorySysIo::new());
        let name = "shell-only-gate";
        let root = crate::tests::scratch(name);
        let private = root.join("private");
        std::fs::create_dir_all(&private).expect("建私有目录");
        let file_parts = [
            "target",
            "test-scratch",
            "contract",
            name,
            "private",
            "hello.txt",
        ];
        let file = io_key(&file_parts);
        io.seed(&file_parts, "hello from memory\n");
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
        let allowed = vec!["shell".to_string(), "read".to_string(), "edit".to_string()];
        tools.face.mode = crate::units::pure::registry_model::api::ToolMode::ShellOnly;
        tools.face.commands = book.clone();
        tools.face.allowed = allowed.clone();
        tools.face.catalog = crate::units::business::agentloop::domain::member_tools::catalog_of(
            &allowed,
            &tools.face.modules,
            &book,
        );
        let mut bench = tools.face.bench.clone();
        bench.private = private.clone();
        bench.shared = root.join("shared");
        tools.face.bench = bench;
        let stub = Arc::new(ShimStub {
            runs: std::sync::Mutex::new(vec![
                vec![
                    vec![
                        "tool".into(),
                        "run".into(),
                        "read".into(),
                        "--path".into(),
                        file.clone(),
                    ],
                    vec![
                        "tool".into(),
                        "run".into(),
                        "edit".into(),
                        "--path".into(),
                        file.clone(),
                        "--old_string".into(),
                        "from".into(),
                        "--new_string".into(),
                        "to".into(),
                    ],
                ],
                vec![vec![
                    "tool".into(),
                    "run".into(),
                    "edit".into(),
                    "--path".into(),
                    file.clone(),
                    "--old_string".into(),
                    "from".into(),
                    "--new_string".into(),
                    "to".into(),
                ]],
            ]),
            next: std::sync::atomic::AtomicUsize::new(0),
        });
        tools.exec = Arc::clone(&stub) as Arc<dyn crate::units::business::sandbox::api::Sandbox>;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let shell = || {
            vec![Planned::new(
                None,
                "shell".to_string(),
                serde_json::json!({ "command": "echo test" }).to_string(),
            )]
        };

        // 第一批：同一脚本先 read 再 edit，门禁只能看到批前空快照 → edit 被拒。
        let done = run_batch(
            &mut tools,
            &shell(),
            None,
            &cancel,
            crate::units::business::tools::api::ResultBudget::full(),
        );
        assert!(
            done[0].1.output.contains("FS_NOT_OBSERVED"),
            "同批 read 不能授权同批 edit：{:?}",
            done[0].1.output
        );
        assert_eq!(
            io.get(&file_parts).as_deref(),
            Some("hello from memory\n"),
            "被拒时不能写盘"
        );
        assert!(
            tools
                .observations
                .facts()
                .iter()
                .any(|f| f.source == crate::units::business::tools::api::ObservationSource::Read),
            "shim 里的 read 必须回并外层账本：{:?}",
            tools.observations.facts()
        );
        assert!(
            done[0].2.iter().any(|f| {
                f.source == crate::units::business::tools::api::ObservationSource::Read
            }),
            "这条 shell 工具行自己的 observations 也要带 shim read 的事实：{:?}",
            done[0].2
        );

        // 第二批：批前快照现在带上 read 事实 → edit 放行。
        let done = run_batch(
            &mut tools,
            &shell(),
            None,
            &cancel,
            crate::units::business::tools::api::ResultBudget::full(),
        );
        assert!(
            !done[0].1.output.contains("FS_NOT_OBSERVED"),
            "{:?}",
            done[0].1.output
        );
        assert_eq!(
            io.get(&file_parts).as_deref(),
            Some("hello to memory\n"),
            "上一批 read 的观察必须授权这一次 edit：{:?}",
            tools.observations.facts()
        );
        assert!(
            stub.runs.lock().expect("锁").is_empty(),
            "两次 shell 各消费一段脚本"
        );
    }
}
