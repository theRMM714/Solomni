//! 目的：Web 转录中心：回环 HTTP 服务（`crates/kernel/src/kernel/detail/io/net/loopback.rs`）+ 长轮询增量事件推送。
//! 管：HTTP 协议适配（请求分发、静态资源、长轮询与**入站面**之间的转译）、服务器生命周期；只绑 127.0.0.1，密钥永不进任何响应（入站面只给 id）。
//! 不管：渲染（在浏览器 `src/presentation/web/assets/app/main.js` 起的分层模块）；路由目录与匹配（`src/presentation/web/routes.rs`）。
//! 联动：核心状态在核心自己的线程上——这里拿不到它、也拿不到任何核心锁，「停止」直接说给核心听；请求经 `Faces`（`src/units/*/api.rs`）进入。

use crate::kernel::api::net::{self, Answer, Call};
use crate::presentation::faces::Faces;
use crate::units::business::catalog::secrets::api::VaultStateView;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult};
use crate::units::business::transcript::api::SessionEvent;
use crate::units::business::turn::turn::api::Output;
use crate::units::business::versions::api::CHUNK_BYTES;
pub(crate) mod assets;
mod host_fs;
pub mod routes;
mod ws;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 目的：默认监听端口（CLI 的 web 命令与启动参数共用这一个来源）。
pub const DEFAULT_PORT: u16 = 3081;

/// 请求体上限：上传分片一次走 base64，按单片上限的编码体积留一点余量。
/// 超过就在读入前挡掉，不把整个 body 读进内存。
const MAX_BODY_BYTES: usize = ((CHUNK_BYTES / 3 + 1) * 4) as usize + 256 * 1024;

/// 目的：本机工具围栏能力（由组合根注入；呈现层如实显示，不假装）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FenceInfo {
    /// 目的：本机能力——这台机器**能不能**强制文件系统围栏。
    pub fs: bool,
    /// 目的：本机能力——这台机器**能不能**按 `net` 控制出站网络（断/放）。
    pub net: bool,
    /// 目的：本机能力——进程树围栏（未授权时段同样生效）。
    pub tree: bool,
    /// 目的：如实说明（机制名 + 限制）。
    pub note: String,
    /// 目的：**本次实际**生效的文件系统围栏（只有 Windows 未授权时为假：容器围栏要写目录 ACL；Unix 围栏自足）。
    pub effective_fs: bool,
    /// 目的：**本次实际**生效的网络控制（只有 Windows 受授权影响）。
    pub effective_net: bool,
    /// 目的：用户有没有授权在本机写权限项（只影响 Windows 的容器围栏）。
    pub write_allowed: bool,
    /// 目的：机器级授权的阶段（off / preparing / ready / failed）。
    pub phase: String,
    /// 目的：后台预授失败的原因（没失败时为 null）。
    pub error: Option<String>,
    /// 目的：运行期授权事实；有它时每次请求按当前授权重算上面几个字段。
    /// 约束：O(1) 读，不把启动快照当成永远的事实。
    #[serde(skip)]
    pub authority: Option<Arc<crate::kernel::api::fence::FenceAuthority>>,
}

impl FenceInfo {
    /// 目的：按这一刻的机器级授权重算「本次实际」；没有运行期授权时就是构造时的那份快照。
    pub fn current(&self) -> FenceInfo {
        let Some(authority) = &self.authority else {
            return self.clone();
        };
        let allowed = authority.authorized();
        let ok = !crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP || allowed;
        FenceInfo {
            fs: self.fs,
            net: self.net,
            tree: self.tree,
            note: self.note.clone(),
            effective_fs: self.fs && ok,
            effective_net: self.net && ok,
            write_allowed: allowed,
            phase: authority.phase_label().to_string(),
            error: authority.error(),
            authority: None,
        }
    }
}

/// 目的：启动转录中心服务器：**可中断**——收到 Ctrl+C / SIGINT 就正常关闭回到 CLI（进程仍在）。
/// 参数：`faces` 是入站面，`port` 默认 3081，`fence` 是本机围栏能力。
/// 约束：只绑本机回环；中断处理器是进程级的（`presentation::signal`），装一次之后一直有效，
///   这里只负责把「按过 Ctrl+C」翻译成「离开服务器」。
pub fn serve(faces: Faces, port: u16, fence: FenceInfo) -> Result<(), String> {
    crate::presentation::signal::install()?;
    let stopped = std::cell::Cell::new(false);
    let stop = || {
        if crate::presentation::signal::take() {
            stopped.set(true);
        }
        stopped.get()
    };
    serve_until(&faces, port, &fence, &stop)
}

/// 目的：服务器主循环（可注入中断判据，便于测试）：入站服务在后台收请求，主线程只盯中断、到点收摊。
/// 约束：每个请求仍是一线独立线程——长连接绝不阻塞其它请求（转录中心是多端并用的）。
pub(crate) fn serve_until(
    faces: &Faces,
    port: u16,
    fence: &FenceInfo,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    // 日志经**入站面**（faces.log）取——呈现层不持有端口对象。
    let log = Arc::clone(&faces.log);
    let fence = Arc::new(fence.clone());
    // WS 服务（隔离 async 适配器）：独占回环端口，地址与进程代次经 /api/ws 与 /api/state 广播。
    let boot_id = new_boot_id();
    let ws_faces = faces.clone();
    let ws_boot = boot_id.clone();
    let mut ws_server = net::serve_ws(0, "web-ws", move |ws| {
        let f = ws_faces.clone();
        let boot = ws_boot.clone();
        async move { ws::handle(ws, f, boot).await }
    })?;
    let ws_url = ws_server.url();
    let transport = WebTransport { ws_url, boot_id };
    let handler = {
        let faces = faces.clone();
        let fence = Arc::clone(&fence);
        let log = Arc::clone(&log);
        let transport = transport.clone();
        move |call: Call| {
            log.info("web::request", &format!("{} {}", call.method, call.path));
            let (code, headers, body) = route_with_transport(
                &faces,
                &fence,
                &log,
                &call.method,
                &call.path,
                &call.body,
                &transport,
            );
            Answer {
                code,
                headers: headers
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
                body,
            }
        }
    };
    let mut server = net::serve(port, MAX_BODY_BYTES, "web", handler)?;
    log.info(
        "web::serve",
        &format!("转录中心启动，端口 {}", server.port()),
    );
    println!("Solomni 转录中心：{}（只监听本机）", server.url());
    while !stop() {
        std::thread::sleep(Duration::from_millis(100));
    }
    server.stop();
    ws_server.stop();
    faces.terminal.close_all();
    println!("[提示] 已离开转录中心，回到终端。");
    Ok(())
}

/// 目的：传输层事实——当前 WS 地址与服务进程代次；不承载业务状态。
#[derive(Clone, Default)]
pub(crate) struct WebTransport {
    /// 目的：当前进程提供的 WebSocket 根地址。
    pub(crate) ws_url: String,
    /// 目的：进程启动时生成的连接代次；重启后变化，前端据此重置事件游标。
    pub(crate) boot_id: String,
}

fn new_boot_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{:x}-{:x}-{:x}",
        nanos,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

type Reply = (u16, Vec<(&'static str, String)>, String);

fn json_head() -> Vec<(&'static str, String)> {
    vec![(
        "Content-Type",
        "application/json; charset=utf-8".to_string(),
    )]
}

fn static_head(kind: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Content-Type", format!("{}; charset=utf-8", kind)),
        // 静态资源一律 no-store：避免浏览器拿到旧脚本（改了却不生效的经典陷阱）
        ("Cache-Control", "no-store".to_string()),
    ]
}

/// 静态资源：只从编译期嵌入表里取；表里没有就是 404，不碰文件系统。
fn static_asset(path: &str) -> Reply {
    match assets::lookup(path) {
        Some((mime, body)) => (200, static_head(mime), body.to_string()),
        None => complaint(404, "无此资源"),
    }
}

/// 统一错误响应：形状 `{error}`；版本冲突额外带稳定 `code: "version_conflict"`（前端只认码，不解析文案）。
fn complaint(code: u16, msg: impl Into<String>) -> Reply {
    let raw = msg.into();
    let body = match crate::units::business::catalog::modules::api::version_conflict_message(&raw) {
        Some(detail) => json!({
            "error": detail,
            "code": crate::units::business::catalog::modules::api::VERSION_CONFLICT_CODE,
        }),
        None => json!({ "error": raw }),
    };
    (code, json_head(), body.to_string())
}

/// 统一成功响应（JSON 体）。
fn ok_json(v: serde_json::Value) -> Reply {
    (200, json_head(), v.to_string())
}

/// 解析请求体；失败即给出统一错误文案。
fn parse_body(body: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str::<serde_json::Value>(body).map_err(|e| format!("请求不是 JSON：{}", e))
}

fn str_field(v: &serde_json::Value, key: &str) -> String {
    v.get(key)
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string()
}

/// 长轮询最长等待：有新事件立刻回，否则到点回空（客户端随即再问一次）。
const POLL_WAIT: Duration = Duration::from_secs(20);
/// 补齐作业长轮询的节拍（作业进度无事件台通知，仍按节拍查；事件台已通知化，不用它）。
const POLL_TICK: Duration = Duration::from_millis(300);

/// 目的：分发一次请求。**契约测试直接调它**（不经过 socket），逐条路由验成功/错误/空/边界。
#[cfg(test)]
pub(crate) fn route(
    faces: &Faces,
    fence: &FenceInfo,
    log: &Arc<dyn crate::units::business::runtime::api::LogOps + Send + Sync>,
    method: &str,
    url: &str,
    body: &str,
) -> Reply {
    route_with_transport(
        faces,
        fence,
        log,
        method,
        url,
        body,
        &WebTransport::default(),
    )
}

/// 目的：按路由目录分发，并把传输层事实（WS 地址 / 进程代次）附进状态与发现响应。
pub(crate) fn route_with_transport(
    faces: &Faces,
    fence: &FenceInfo,
    log: &Arc<dyn crate::units::business::runtime::api::LogOps + Send + Sync>,
    method: &str,
    url: &str,
    body: &str,
    transport: &WebTransport,
) -> Reply {
    // 匹配交给路由目录；`id` 是分发键，所以代码与目录不会各写一份路径规则。
    let Some(m) = routes::matches(method, url) else {
        return complaint(404, "无此路由");
    };
    let sid = m.param("sid");
    let id = m.param("id");
    let name = m.param("name");
    let resident_module = m.param("module");

    match m.route.id {
        "index" => static_asset("index.html"),
        "asset" => static_asset(&m.param("path")),

        "events" => {
            // 长轮询：?sid= 会话，&since= 客户端已见序号。最多等 20s；有新事件立即回。
            let q = url.split('?').nth(1).unwrap_or("");
            let mut sid: Option<String> = None;
            let mut since = 0u64;
            for pair in q.split('&') {
                let mut kv = pair.splitn(2, '=');
                match (kv.next(), kv.next()) {
                    // 查询参数和路径段一样是百分号编码的：会话名常带中文（<工作>--<agent>），
                    // 不解回来就永远匹配不到任何事件（真机 sid 就是中文）。
                    (Some("sid"), Some(v)) if !v.is_empty() => sid = Some(routes::url_decode(v)),
                    (Some("since"), v) => {
                        since = v.and_then(|x| x.parse::<u64>().ok()).unwrap_or(0)
                    }
                    _ => {}
                }
            }
            let deadline = Instant::now() + POLL_WAIT;
            // 通知化长轮询：有新事件由事件台 Condvar 立即唤醒回包，否则到点回空（客户端随即再问）。
            let (lines, head, oldest) = faces.events.wait_snapshot(sid.as_deref(), since, deadline);
            let snap: Vec<serde_json::Value> = lines
                .iter()
                .map(|l| json!({ "seq": l.seq, "sid": l.sid, "events": ev_json(&l.events) }))
                .collect();
            // oldest = 事件台里还留着的最老序号：客户端发现"since 之后那段已裁掉"时据此重新对齐。
            ok_json(json!({ "lines": snap, "head": head, "oldest": oldest }))
        }

        "ws" => ok_json(json!({
            "ws_url": transport.ws_url,
            "boot_id": transport.boot_id,
        })),

        "state" => match state_json(faces, fence) {
            Ok(mut v) => {
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("ws_url".to_string(), json!(transport.ws_url));
                    obj.insert("boot_id".to_string(), json!(transport.boot_id));
                }
                ok_json(v)
            }
            Err(e) => complaint(400, e),
        },

        "domain.state" => {
            let q = url.split('?').nth(1).unwrap_or("");
            let mut since_workspace: Option<u64> = None;
            let mut since_registry: Option<u64> = None;
            let mut since_modules: Option<u64> = None;
            let mut since_residents: Option<u64> = None;
            let mut bad: Option<String> = None;
            for pair in q.split('&').filter(|p| !p.is_empty()) {
                let mut kv = pair.splitn(2, '=');
                let parse =
                    |v: Option<&str>, label: &str, bad: &mut Option<String>| -> Option<u64> {
                        match v {
                            Some(v) if !v.is_empty() => match v.parse::<u64>() {
                                Ok(n) => Some(n),
                                Err(_) => {
                                    *bad = Some(format!("{label} 必须是领域快照版本号"));
                                    None
                                }
                            },
                            _ => None,
                        }
                    };
                match kv.next() {
                    Some("since_workspace") => {
                        since_workspace = parse(kv.next(), "since_workspace", &mut bad)
                    }
                    Some("since_registry") => {
                        since_registry = parse(kv.next(), "since_registry", &mut bad)
                    }
                    Some("since_modules") => {
                        since_modules = parse(kv.next(), "since_modules", &mut bad)
                    }
                    Some("since_residents") => {
                        since_residents = parse(kv.next(), "since_residents", &mut bad)
                    }
                    _ => {}
                }
            }
            if let Some(e) = bad {
                complaint(400, e)
            } else {
                match domain_state_json(
                    faces,
                    since_workspace,
                    since_registry,
                    since_modules,
                    since_residents,
                ) {
                    Ok(v) => ok_json(v),
                    Err(e) => complaint(400, e),
                }
            }
        }

        "session.state" => {
            let q = url.split('?').nth(1).unwrap_or("");
            let mut since: Option<u64> = None;
            let mut only: Option<String> = None;
            let mut bad: Option<String> = None;
            for pair in q.split('&').filter(|p| !p.is_empty()) {
                let mut kv = pair.splitn(2, '=');
                match (kv.next(), kv.next()) {
                    (Some("since"), Some(v)) if !v.is_empty() => match v.parse::<u64>() {
                        Ok(n) => since = Some(n),
                        Err(_) => bad = Some("since 必须是历史目录版本号".to_string()),
                    },
                    (Some("sid"), Some(v)) if !v.is_empty() => {
                        only = Some(routes::url_decode(v));
                    }
                    _ => {}
                }
            }
            if let Some(e) = bad {
                complaint(400, e)
            } else {
                match session_state_json(faces, since, only.as_deref()) {
                    Ok(v) => ok_json(v),
                    Err(e) => complaint(400, e),
                }
            }
        }

        // ---- 动作目录与动作分发（唯一路径：声明在 各单元的 commands.yaml） ----
        // 目录：这个调用者此刻能做什么（含可用性）。前端据此渲染，不写第二份动作清单。
        "module.config" => match module_config_json(faces, &id) {
            Ok(v) => ok_json(v),
            Err(e) => complaint(400, e),
        },
        "resident.detail" => match faces.residents.service_detail(&resident_module, &name) {
            Ok(detail) => ok_json(json!({ "service": detail.to_json() })),
            Err(e) => complaint(400, e),
        },
        "mcp_connection.detail" => match faces.residents.connection_detail(&id) {
            Ok(detail) => ok_json(json!({ "connection": detail.to_json() })),
            Err(e) => complaint(400, e),
        },
        "commands" => {
            let sid = url
                .split('?')
                .nth(1)
                .unwrap_or("")
                .split('&')
                .find_map(|kv| kv.strip_prefix("sid="))
                .map(routes::url_decode)
                .filter(|s| !s.is_empty());
            match faces.commands.list(&Caller::User, sid.as_deref()) {
                Ok(list) => ok_json(json!({ "commands": list })),
                Err(e) => complaint(400, e),
            }
        }
        // 分发：一次动作 = 人的命令面 + 参数按声明校验 + 身份授权 + 执行 + 审计（各只有一处）。
        "command" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            // 流式是呈现层的意愿：Web 永远想逐片上屏；要不要真的流式由核心按设置判定
            // （设置是上限，判据只在回合的 `llm_opts` 一处），这里不再为每条命令去核心读一次设置。
            let out = Output::Stream;
            let call = CommandCall {
                id: id.clone(),
                args: req,
                caller: Caller::User,
                out,
            };
            match faces.commands.execute(call) {
                // 生成类只回**事件台头部序号**：事实由长轮询按 since 订阅。
                Ok(CommandResult::Advanced(adv)) => ok_json(json!({ "head": adv.head })),
                // 其余给一份结构化结果（{ok:true} / {sid,agents} …）。
                Ok(CommandResult::Done(v)) => {
                    // 设置保存后把最新的 storage 策略推给存储面（不重启；下次构建/回收生效）。
                    if id == "set_settings"
                        && let Ok(s) = faces.registry.settings()
                    {
                        faces.storage.set_policy(
                            crate::units::business::maintenance::storage::api::StoragePolicy::from(
                                &s.storage,
                            ),
                        );
                    }
                    ok_json(v)
                }
                Err(e) => {
                    log.error("web::action", &format!("动作 {} 失败：{}", id, e));
                    complaint(400, e)
                }
            }
        }

        // 配置视图（会话界面之外）：能改什么、现在是什么、缺什么，一次性如实给出。
        "session.config" => match faces.session_ops.config(&sid) {
            Ok(config) => ok_json(json!({ "config": config })),
            Err(e) => complaint(400, e),
        },
        // 会话文件清单 + 真实根（前端 @ 菜单与长路径缩写）。
        "session.files" => match faces.session_ops.files(&sid) {
            Ok(v) => ok_json(
                json!({ "work": v.work, "agents": v.agents, "roots": v.roots, "usage": v.usage }),
            ),
            Err(e) => complaint(404, e),
        },
        // ---- 设置→安装与更新：guest-tools 独立层（仅用户主动操作时才下载） ----
        "guest_tools.status" => match faces.provision.guest_tools_status() {
            Ok(mut v) => {
                if let Ok(s) = faces.registry.settings() {
                    v["check_updates"] = serde_json::json!(s.check_updates);
                }
                ok_json(v)
            }
            Err(e) => complaint(400, e),
        },
        "guest_tools.install" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let confirm = req
                .get("confirm")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut lines: Vec<String> = Vec::new();
            let outcome = faces
                .provision
                .guest_tools_install(confirm, &mut |line| lines.push(line.to_string()));
            match outcome {
                Ok(v) => ok_json(json!({ "ok": true, "result": v, "lines": lines })),
                Err(e) => complaint(400, e),
            }
        }
        "solomni_mini.install" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let confirm = req
                .get("confirm")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut lines: Vec<String> = Vec::new();
            let outcome = faces
                .provision
                .solomni_mini_install(confirm, &mut |line| lines.push(line.to_string()));
            match outcome {
                Ok(v) => ok_json(json!({ "ok": true, "result": v, "lines": lines })),
                Err(e) => complaint(400, e),
            }
        }
        // ---- 基本设置 ----
        "settings.get" => match faces.registry.settings() {
            Ok(s) => ok_json(json!({ "settings": s })),
            Err(e) => complaint(400, e),
        },
        // ---- 会话历史 ----
        "history.list" => match faces.history.list() {
            Ok(sessions) => ok_json(json!({ "sessions": sessions })),
            Err(e) => complaint(400, e),
        },
        // 历史与实时**一次给全**：盘上转录 + 事件台上**它之外**的实时尾巴 + 合流时的头部序号。
        // 前端因此只有一条带序号的流（只按序 append），不自己合并两个来源，避免重复与乱序。
        "history.open" => match faces.history.open(&name) {
            Ok((meta, events)) => {
                let (live, head) = faces.events.tail_excluding(&name, &events);
                // 状态栏的 shell 快照按转录派生：回放 / 重建 / 重启后前端不再"没有 chip 可画"。
                let shell = crate::units::business::agentloop::api::last_shell(
                    &crate::units::business::transcript::api::Content::of_events(&events),
                );
                ok_json(
                    json!({ "meta": meta, "events": events, "live": live, "head": head, "shell": shell }),
                )
            }
            Err(e) => complaint(404, e),
        },
        "history.delete" => match faces.history.delete(&name) {
            Ok(ok) => ok_json(json!({ "ok": ok })),
            Err(e) => complaint(400, e),
        },

        // ---- 新建工作的档位选择（创建向导用） ----
        "dirs" => {
            let q = url.split('?').nth(1).unwrap_or("");
            let picked = q
                .split('&')
                .find_map(|kv| kv.strip_prefix("path="))
                .map(routes::url_decode)
                .filter(|s| !s.is_empty());
            let base = picked
                .or_else(|| std::env::var("USERPROFILE").ok())
                .or_else(|| std::env::var("HOME").ok())
                .or_else(|| {
                    std::env::current_dir()
                        .ok()
                        .map(|p| p.display().to_string())
                });
            let Some(base) = base else {
                return complaint(400, "没有可浏览的目录");
            };
            let dir = std::path::PathBuf::from(&base);
            let mut dirs: Vec<(String, String)> = Vec::new();
            match std::fs::read_dir(&dir) {
                Ok(rd) => {
                    for e in rd.flatten() {
                        let p = e.path();
                        let name = e.file_name().to_string_lossy().to_string();
                        // 目录选择器不列隐藏 / 系统目录（$RECYCLE.BIN、System Volume Information 等）。
                        if host_fs::is_hidden_or_system(&e) {
                            continue;
                        }
                        if p.is_dir() {
                            dirs.push((name, p.display().to_string()));
                        }
                    }
                }
                Err(e) => return complaint(400, format!("读目录失败（{}）：{}", dir.display(), e)),
            }
            dirs.sort_by(|a, b| a.0.cmp(&b.0));
            let parent = dir.parent().map(|p| p.display().to_string());
            // 盘符根（Windows）/ 文件系统根（Unix）：只靠“上一级”到不了别的盘。
            let roots = host_fs::volume_roots();
            ok_json(json!({
                "path": dir.display().to_string(),
                "parent": parent,
                "roots": roots,
                "dirs": dirs.into_iter().map(|(name, path)| json!({"name": name, "path": path})).collect::<Vec<_>>()
            }))
        }

        "tiers" => {
            // 带 ?workspace=<id> = 按这个工作区的共享区根判逐档可用性（外部根 × 目标 ACL 围栏不可选）；
            // ?worktree=1 表示这次会话要独立工作树（围栏要求不同）。不带 = 只按机器级判。
            let query = url.split('?').nth(1).unwrap_or("");
            let ws_id = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("workspace="))
                .map(routes::url_decode)
                .filter(|s| !s.is_empty());
            let worktree = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("worktree="))
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            let (root, worktree) = match ws_id {
                Some(id) => {
                    let list = match faces.session_ops.workspaces() {
                        Ok(list) => list,
                        Err(e) => return complaint(400, e),
                    };
                    match list.into_iter().find(|w| w.id == id) {
                        Some(w) => (w.root.map(std::path::PathBuf::from), worktree),
                        None => return complaint(404, format!("没有这个工作区：{}", id)),
                    }
                }
                None => (None, worktree),
            };
            match faces.session_ops.sandbox_choices(root.as_deref(), worktree) {
                Ok(v) => ok_json(json!({ "tiers": v })),
                Err(e) => complaint(400, e),
            }
        }

        // ---- 存储空间：盘点 / 回收 / 显式清理 ----
        "storage" => match faces.storage.report() {
            Ok(report) => ok_json(json!({ "report": report })),
            Err(e) => complaint(400, e),
        },
        "storage.gc" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let apply = req.get("apply").and_then(|v| v.as_bool()).unwrap_or(false);
            match faces.storage.gc(apply) {
                Ok(report) => ok_json(json!({ "ok": true, "report": report })),
                Err(e) => complaint(400, e),
            }
        }
        "storage.clean" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let kind = match crate::units::business::maintenance::storage::api::CleanKind::parse(
                &str_field(&req, "kind"),
            ) {
                Ok(k) => k,
                Err(e) => return complaint(400, e),
            };
            let id = req
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let module = req
                .get("module")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let confirm = req
                .get("confirm")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let req = crate::units::business::maintenance::storage::api::CleanRequest {
                kind,
                id,
                module,
                confirm,
            };
            match faces.storage.clean(&req) {
                Ok(outcome) => ok_json(json!({ "ok": true, "result": outcome })),
                Err(e) => complaint(400, e),
            }
        }

        // ---- 运行包：列已装 / 安装 / 卸载（人用；不走 /api/commands 的模型工具表） ----
        "runtimes" => match faces.runtime_packages.runtime_package_list() {
            Ok(v) => ok_json(v),
            Err(e) => complaint(400, e),
        },
        "runtimes.install" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let source = req
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let sha = req
                .get("sha256")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let yes = req.get("yes").and_then(|v| v.as_bool()).unwrap_or(false);
            match faces.runtime_packages.runtime_install(source, sha, yes) {
                Ok(v) => ok_json(v),
                Err(e) => complaint(400, e),
            }
        }
        "runtimes.remove" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let id = req.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let version = req
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let yes = req.get("yes").and_then(|v| v.as_bool()).unwrap_or(false);
            match faces.runtime_packages.runtime_remove(id, version, yes) {
                Ok(v) => ok_json(v),
                Err(e) => complaint(400, e),
            }
        }

        // ---- 现在在跑什么（长驻子进程的账：QEMU / 共享进程） ----
        "processes" => match faces.provision.processes() {
            Ok(procs) => ok_json(json!({ "procs": procs })),
            Err(e) => complaint(400, e),
        },

        // ---- 依赖补齐（开箱即用的 setup 面） ----
        "setup.status" => {
            // 长轮询：`?since=N` 客户端已见的进度序号，`&wait=1` 挂起等新行（最多 20s，与事件台同一套）。
            let q = url.split('?').nth(1).unwrap_or("");
            let mut since = 0u64;
            let mut wait = false;
            for pair in q.split('&') {
                let mut kv = pair.splitn(2, '=');
                match (kv.next(), kv.next()) {
                    (Some("since"), v) => {
                        since = v.and_then(|x| x.parse::<u64>().ok()).unwrap_or(0)
                    }
                    (Some("wait"), v) => wait = v == Some("1") || v == Some("true"),
                    _ => {}
                }
            }
            if wait {
                let deadline = Instant::now() + POLL_WAIT;
                while faces.provision.job().seq <= since && Instant::now() < deadline {
                    std::thread::sleep(POLL_TICK);
                }
            }
            match faces.provision.status() {
                Ok(deps) => {
                    // 缺哪几条**按 id 列出来**（不只给个数）：界面的"补齐"按钮据此决定装什么，不自己挑。
                    let pending: Vec<&str> = deps
                        .iter()
                        .filter(|d| !d.present)
                        .map(|d| d.id.as_str())
                        .collect();
                    ok_json(json!({
                        "deps": deps,
                        "job": faces.provision.job(),
                        "missing": pending.len(),
                        "pending": pending,
                    }))
                }
                Err(e) => complaint(400, e),
            }
        }
        "setup.plan" => {
            let q = url.split('?').nth(1).unwrap_or("");
            let mut policy = String::new();
            for pair in q.split('&') {
                let mut kv = pair.splitn(2, '=');
                if let (Some("policy"), Some(v)) = (kv.next(), kv.next()) {
                    policy = v.to_string();
                }
            }
            if policy.trim().is_empty() {
                return complaint(400, "要指定执行环境策略（?policy=<id>）");
            }
            match faces.session_ops.fix_plan(&policy, &[]) {
                Ok(steps) => ok_json(json!({ "steps": steps })),
                Err(e) => complaint(400, e),
            }
        }
        "setup.ensure" => {
            let req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return complaint(400, e),
            };
            let policy = str_field(&req, "policy");
            if policy.trim().is_empty() {
                return complaint(400, "要指定执行环境策略（policy）");
            }
            let ids: Vec<String> = req
                .get("deps")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let confirm = req
                .get("confirm")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            // 缺什么、怎么补由策略自己说（Fixer）：这里只做两步确认与起作业。
            match faces.session_ops.fix_plan(&policy, &ids) {
                Ok(steps) => {
                    if steps.is_empty() {
                        // 都装好了：不起作业（起一个"没东西可装"的作业只会给一条无意义错误）。
                        return ok_json(json!({
                            "ok": true, "deps": Vec::<String>::new(), "steps": Vec::<String>::new(),
                            "note": "这个执行环境不缺依赖，不需要补齐",
                        }));
                    }
                    if !confirm {
                        ok_json(json!({
                            "steps": steps,
                            "note": "确认后按这些条目起下载安装作业（只写项目内）",
                        }))
                    } else {
                        let picked: Vec<String> = steps.iter().map(|s| s.id.clone()).collect();
                        match faces.session_ops.fix_start(&policy, picked.clone()) {
                            Ok(()) => ok_json(json!({ "ok": true, "deps": picked })),
                            Err(e) => complaint(400, e),
                        }
                    }
                }
                Err(e) => complaint(400, e),
            }
        }
        "setup.job" => {
            faces.provision.cancel();
            ok_json(json!({ "ok": true }))
        }

        // 目录里有、这里却没有分支 = 程序缺陷（契约测试会逐条点名）。
        _ => complaint(500, "路由目录与处理器不一致（程序缺陷）"),
    }
}

/// 目的：会话域轻量读取——同一份 `HistorySnapshot` 产出会话视图与历史目录；`since` 等于目录版本时省略历史载荷。
/// 约束：无论 `since` 是否相等都先取快照对账；`sessions` 每次按当前运行态与同一快照重算；`sid` 只组装该会话。
fn session_state_json(
    faces: &Faces,
    since: Option<u64>,
    only: Option<&str>,
) -> Result<serde_json::Value, String> {
    let snapshot = faces.history.snapshot()?;
    let history_version = snapshot.catalog_version;
    let views = faces
        .session_ops
        .session_views(Arc::clone(&snapshot), only)?;
    let found = only.map(|sid| views.iter().any(|v| v.sid == sid));
    let known = only.map(|sid| {
        found.unwrap_or(false)
            || snapshot.record(sid).is_some()
            || snapshot.damaged.iter().any(|d| d.name == sid)
    });
    let sessions: Vec<serde_json::Value> = views
        .into_iter()
        .map(|v| serde_json::to_value(&v).unwrap_or_else(|_| json!({})))
        .collect();
    let mut out = json!({
        "history_version": history_version,
        "sessions": sessions,
    });
    if let Some(sid) = only {
        out["sid"] = json!(sid);
        out["found"] = json!(found.unwrap_or(false));
        out["known"] = json!(known.unwrap_or(false));
    }
    if since != Some(history_version) {
        out["history"] = json!(&snapshot.list);
        out["history_damaged"] = json!(&snapshot.damaged);
    }
    Ok(out)
}

/// 模块清单 / 待信任 / 拒收的同一快照投影：`/api/state` 与 `/api/domain-state` 共用，字段同形。
fn modules_fields(
    modules_state: &crate::units::business::catalog::modules::api::ModulesStateView,
) -> (
    Vec<serde_json::Value>,
    Vec<serde_json::Value>,
    Vec<serde_json::Value>,
) {
    let roster = &modules_state.roster;
    let switches: std::collections::BTreeMap<
        &str,
        &crate::units::business::catalog::modules::api::ModuleSwitch,
    > = modules_state
        .switches
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    let modules = roster
        .modules
        .iter()
        .map(|m| {
            json!({
                "id": m.manifest.id,
                "version": m.manifest.version,
                "brief": m.manifest.brief,
                // 给 agent 的说明：模块页原样显示，调用页不重复一遍。
                "system": m.manifest.system,
                // 模块声明的运行能力：创建向导据此预判"这个虚拟根满足不了哪些模块"。
                "runtimes": m.manifest.runtimes,
                // 权限声明：原文给界面判断，人话给界面展示（话术只有一份，在 domain 的 Permissions::brief）。
                "permissions": m.manifest.permissions,
                "permissions_text": m.manifest.permissions.as_ref().map(|p| p.brief()).unwrap_or_default(),
                // 来源：随包模块本来可信；第三方模块是用户按版本确认后才出现在这里。
                "bundled": m.bundled,
                "enabled": switches.get(m.manifest.id.as_str()).map(|s| s.enabled).unwrap_or(false),
                "has_config": m.manifest.config.is_some(),
                "services": switches.get(m.manifest.id.as_str()).map(|s| m.manifest.services.keys().map(|n| json!({
                    "name": n,
                    "enabled": s.services.get(n).copied().unwrap_or(false),
                })).collect::<Vec<_>>()).unwrap_or_default(),
            })
        })
        .collect();
    let pending = roster
        .pending
        .iter()
        .map(|m| {
            json!({
                "id": m.manifest.id,
                "version": m.manifest.version,
                "brief": m.manifest.brief,
                "system": m.manifest.system,
                "runtimes": m.manifest.runtimes,
                "tools": m.manifest.tools.keys().collect::<Vec<_>>(),
                "services": m.manifest.services.keys().collect::<Vec<_>>(),
                // 信任前先看它要什么权限：宿主权限（run: full）是用户确认时最该知道的一条。
                "permissions": m.manifest.permissions,
                "permissions_text": m.manifest.permissions.as_ref().map(|p| p.brief()).unwrap_or_default(),
                "build": m.manifest.build,
                // 来源目录：让用户知道自己在信任哪个文件夹里的代码。
                "source": format!("modules/{}", m.manifest.id),
            })
        })
        .collect();
    (
        modules,
        pending,
        roster.rejected.iter().map(|r| json!(r)).collect(),
    )
}

type ServicesFields = (
    Vec<serde_json::Value>,
    Vec<serde_json::Value>,
    u64,
    Option<String>,
);

/// 常驻服务状态摘要：模块页与 MCP 连接页共用同一份投影。
fn services_fields(faces: &Faces, vault: &VaultStateView) -> Result<ServicesFields, String> {
    let residents_state = faces.residents.residents_state_with_vault(vault)?;
    let services = residents_state
        .services
        .iter()
        .map(|s| {
            json!({
                "module": s.module.clone(),
                "name": s.name.clone(),
                "adapter": s.adapter.clone(),
                "state": s.state.label(),
                "reason": s.reason.clone(),
                // 运行档按清单真实权限面显示：fenced = 模块作用域围栏；none = 显式 run: full 宿主权限。
                "sandbox": if s.run == "full" { "none" } else { "fenced" },
                "approval": s.approval.label(),
                "approval_code": s.approval.code(),
                "pending": s.approval.pending(),
                "refresh_problem": s.refresh_problem,
            })
        })
        .collect();
    let connections = residents_state
        .connections
        .iter()
        .map(|c| c.to_json())
        .collect();
    Ok((
        services,
        connections,
        residents_state.version,
        residents_state.error,
    ))
}

/// 概览状态：模块清单（含启停有效值）+ 供应商/模型视图 + 核心默认 + 进行中会话与损坏历史（均无密钥）。
fn state_json(faces: &Faces, fence: &FenceInfo) -> Result<serde_json::Value, String> {
    // 清单与每个模块 / 服务的启停一次取齐：初连、重连与改变登记处的动作才取整份快照，不逐个往返。
    let modules_state = faces.modules.state()?;
    let (modules_list, pending_list, rejected_list) = modules_fields(&modules_state);
    let vault = faces.secrets.vault_state();
    let (services_list, connections_list, residents_version, residents_error) =
        services_fields(faces, &vault)?;
    // 会话形态取落盘 meta（单一真相）：一次取齐有效会话与损坏条目，sessions 与 history 共用同一快照。
    let snapshot = faces.history.snapshot()?;
    // 会话快照带上"当前等用户裁决的那张卡"：它由核心的裁决队给（与推的 decision_card 同一份事实）。
    let sessions: Vec<serde_json::Value> = faces
        .session_ops
        .session_views(Arc::clone(&snapshot), None)?
        .into_iter()
        .map(|v| serde_json::to_value(&v).unwrap_or_else(|_| json!({})))
        .collect();
    let registry_state = faces.registry.state()?;
    let settings = registry_state.settings.clone();
    let lang = crate::units::business::i18n::api::pick(&settings.lang);
    let workspaces = faces.session_ops.workspace_state()?;
    Ok(json!({
        "modules": modules_list,
        "modules_version": modules_state.version,
        "modules_error": modules_state.error.clone(),
        // 待信任的第三方模块：契约合法但这一版还没被用户确认；agent 与工具面看不到它们。
        "pending": pending_list,
        // 常驻服务的**状态摘要**：模块下的服务开关要显示“在不在跑”与操作定义的批准状态。
        // 完整操作定义 / 差异按需读 GET /api/residents/{module}/{name}，不塞进状态快照。
        "services": services_list,
        "residents_version": residents_version,
        "residents_error": residents_error,
        // 核心级 MCP 连接的**状态摘要**：密钥永不回显，完整定义 / 差异按需读 GET /api/mcp-connections/{id}。
        "mcp_connections": connections_list,
        "rejected": rejected_list,
        // 本机工具围栏的实际能力（如实显示，不假装）：哪些维度真的被强制了。
        "fence": fence.current(),
        // 基础工具链的启动事实：项目内 / 宿主回退 / 缺失；Web 横幅与 CLI 启动报告同一份。
        "toolchains": faces.toolchains,
        // 虚拟机档外部工具：登记了什么、项目内有没有、这次用哪份、能不能用（配置页只读这一份）。
        "vm_tools": (faces.vm_tools)(),
        "providers": registry_state.providers,
        "models": registry_state.models,
        "core": registry_state.core,
        "agents": registry_state.agents,
        // 用户 agent 可自由组合的系统工具目录：由 commands.yaml 的 agent 表面派生。
        "agent_tools": faces.registry.agent_tools()?,
        "settings": settings,
        "registry_version": registry_state.version,
        "registry_error": registry_state.error,
        "vault": vault.status,
        "vault_version": vault.version,
        "vault_error": vault.error,
        // 本机 IO 并发准入的只读快照：计数、峰值与最近拒绝（设置页与诊断读它）。
        "admission": crate::kernel::api::admit::snapshot(),
        // 回执说明的界面词表：语言按设置协商，模板源文本由后端给（前端只做参数替换）。
        "i18n": {
            "lang": lang.tag(),
            "available": crate::units::business::i18n::api::available(),
            "messages": crate::units::business::i18n::api::messages(lang)
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>(),
        },
        // 工作区清单：新建会话时"加入已有工作区"、侧栏分组与删除确认文案都读它（前端不自己拼）。
        "workspace_version": workspaces.version,
        "workspace_error": workspaces.error.clone(),
        "workspaces": workspaces.workspaces,
        "history_version": snapshot.catalog_version,
        "sessions": sessions,
        "history": &snapshot.list,
        "history_damaged": &snapshot.damaged,
    }))
}

/// 非会话域轻量读取：工作区 / 登记处 / 模块三域各按共享快照版本对账；未变区段按 since 省略，错误态与版本始终下发。
/// 约束：字段名与 `/api/state` 同形；不做 ETag / 304；同一域版本 / 错误 / 数据来自同一快照。
fn domain_state_json(
    faces: &Faces,
    since_workspace: Option<u64>,
    since_registry: Option<u64>,
    since_modules: Option<u64>,
    since_residents: Option<u64>,
) -> Result<serde_json::Value, String> {
    let modules_state = faces.modules.state()?;
    let registry_state = faces.registry.state()?;
    let workspace_state = faces.session_ops.workspace_state()?;
    let vault = faces.secrets.vault_state();
    let (services_list, connections_list, residents_version, residents_error) =
        services_fields(faces, &vault)?;
    let mut out = json!({
        "workspace_version": workspace_state.version,
        "workspace_error": workspace_state.error.clone(),
        "registry_version": registry_state.version,
        "registry_error": registry_state.error.clone(),
        "modules_version": modules_state.version,
        "modules_error": modules_state.error.clone(),
        "residents_version": residents_version,
        "residents_error": residents_error,
        "vault": vault.status,
        "vault_version": vault.version,
        "vault_error": vault.error,
        "admission": crate::kernel::api::admit::snapshot(),
    });
    if since_residents != Some(residents_version) {
        out["services"] = json!(services_list);
        out["mcp_connections"] = json!(connections_list);
    }
    if since_workspace != Some(workspace_state.version) {
        out["workspaces"] = json!(workspace_state.workspaces);
    }
    if since_registry != Some(registry_state.version) {
        let lang = crate::units::business::i18n::api::pick(&registry_state.settings.lang);
        out["providers"] = json!(registry_state.providers);
        out["models"] = json!(registry_state.models);
        out["core"] = json!(registry_state.core);
        out["agents"] = json!(registry_state.agents);
        out["agent_tools"] = json!(faces.registry.agent_tools()?);
        out["settings"] = json!(registry_state.settings);
        out["i18n"] = json!({
            "lang": lang.tag(),
            "available": crate::units::business::i18n::api::available(),
            "messages": crate::units::business::i18n::api::messages(lang)
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>(),
        });
    }
    if since_modules != Some(modules_state.version) {
        let (modules_list, pending_list, rejected_list) = modules_fields(&modules_state);
        out["modules"] = json!(modules_list);
        out["pending"] = json!(pending_list);
        out["rejected"] = json!(rejected_list);
    }
    Ok(out)
}

/// 模块配置表单的一次性视图：声明 + 非秘密有效值 + 秘密字段是否已配置（值永不回显）。
fn module_config_json(faces: &Faces, id: &str) -> Result<serde_json::Value, String> {
    let snapshot = faces.modules.state()?;
    let m = snapshot
        .roster
        .modules
        .iter()
        .find(|m| m.manifest.id == id)
        .ok_or_else(|| format!("清单里没有模块 {}", id))?;
    let decl = m
        .manifest
        .config
        .as_ref()
        .ok_or_else(|| format!("模块 {} 没有声明配置", id))?;
    let raw = snapshot.configs.get(id).cloned().unwrap_or_default();
    let overrides = crate::units::business::catalog::modules::api::declared_values(decl, &raw);
    let values = crate::units::business::catalog::modules::api::merge_values(decl, &overrides)?;
    let (vault, declared) = faces.secrets.module_secrets_view(id)?;
    let secrets: serde_json::Map<String, serde_json::Value> = declared
        .into_iter()
        .map(|s| {
            (
                s.name,
                json!({ "configured": s.configured, "label": s.label, "desc": s.desc }),
            )
        })
        .collect();
    Ok(json!({
        "module": id,
        "version": snapshot.version,
        "groups": decl.groups,
        "values": values,
        "secrets": secrets,
        "vault": vault.status,
    }))
}

/// 目的：事件 → JSON（线格式唯一定义在 session 的 SessionEvent::to_json）。
pub(crate) fn ev_json(events: &[SessionEvent]) -> serde_json::Value {
    serde_json::Value::Array(events.iter().map(|e| e.to_json()).collect())
}
