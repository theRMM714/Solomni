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
}
