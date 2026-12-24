//! 目的：shell-only 的会话工具门——私有目录的请求/响应队列，shim 在 shell 里调用。
//! 管：shim 落盘与 PATH 前缀、队列轮询、用本回合完整工具面执行、响应回写；平台 shim 由 backend 选。
//! 不管：工具实现、CLI 人类门、围栏（sandbox 执行面）。
//! 联动：`tools::run_shell` 在 ShellOnly 模式调用；队列在 `kernel::api::control`。

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use unix as backend;
#[cfg(windows)]
use windows as backend;

use crate::kernel::api::control::{ControlError, Queue};
use crate::kernel::api::fs;
use crate::units::business::agentloop::domain::member_tools::MemberTools;
use crate::units::business::sandbox::api::{ExecOutcome, ExecRequest};
use crate::units::business::tools::api::{ResultBudget, ToolOutcome};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const SHIM: &str = include_str!("shell_control/solomni.py");

/// 目的：建私有 shim 目录、写 Python shim、调平台 backend 写入口并给 PATH 前缀。
pub(crate) fn prepare(private: &Path, cwd_view: &str, script: &mut String) -> Result<(), String> {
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
    let shim_view = Path::new(cwd_view).join(".solomni");
    let prefix = backend::prepare(&dir, &shim_view.to_string_lossy())?;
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

fn answer(
    worker: &mut MemberTools,
    req: &serde_json::Value,
    cancel: &AtomicBool,
) -> serde_json::Value {
    let tool = req.get("tool").and_then(|v| v.as_str()).unwrap_or("");
    if tool == "__tools__" {
        // 只列这一席**真能调**的能力（按组：id / summary）——与 tool_search 同一份能力面。
        let query = req
            .get("args")
            .and_then(|a| a.get("query"))
            .and_then(|q| q.as_str())
            .unwrap_or("");
        return serde_json::json!({
            "ok": true,
            "output": worker.search_json(query),
            "exit": 0,
        });
    }
    if tool == "__help__" {
        let id = req
            .get("args")
            .and_then(|a| a.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        return match worker.help_json(id) {
            Ok(text) => serde_json::json!({ "ok": true, "output": text, "exit": 0 }),
            Err(e) => serde_json::json!({ "ok": false, "output": e, "exit": 2 }),
        };
    }
    if tool.is_empty() {
        return serde_json::json!({ "ok": false, "output": "没有工具 id", "exit": 2 });
    }
    if crate::units::pure::tool_names::api::is_exec(tool) {
        return serde_json::json!({ "ok": false, "output": "shell 不能经 CLI 嵌套调用", "exit": 2 });
    }
    let mut args = req
        .get("args")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    // shell 里的相对路径按她的 cwd（私有沙箱）归一；内置文件工具只收绝对路径。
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
    let (module, name) = tool
        .split_once('.')
        .map(|(m, n)| (Some(m.to_string()), n.to_string()))
        .unwrap_or((None, tool.to_string()));
    // 自由格式工具（patch）要的是**正文**，不是 JSON 外壳；CLI 用 {"body":"..."} 传。
    let args_json = if crate::units::pure::tool_names::api::is_freeform(&name) {
        match args.get("body").and_then(|v| v.as_str()) {
            Some(body) => body.to_string(),
            None => {
                return serde_json::json!({
                    "ok": false,
                    "output": "patch 需要 args.body（补丁正文）",
                    "exit": 2
                });
            }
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
    serde_json::json!({
        "ok": outcome.ok,
        "output": outcome.output,
        "exit": if outcome.ok { 0 } else { 3 },
    })
}
