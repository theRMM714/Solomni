//! 目的：核心级 MCP 连接的 stdio 会话与适配器入口——现代 2026-07-28 优先，失败回退旧版 initialize。
//! 管：stdio 起进程（经 kernel `ServiceHost`；显式 `unfenced` 宿主权限）、现代探测 / 旧版 initialize、
//!   `tools/list` 游标翻页、`tools/call`、`notifications/tools/list_changed` 刷新三态；HTTP 交给 `mcp_http.rs`。
//! 不管：纯协议解析（`mcp_protocol.rs`）、HTTP 传输（`mcp_http.rs`）、生命周期与信任（在 service）。
//! 联动：`impl ConnectionAdapter for McpAdapter`（同一协议适配器也服务模块声明的旧版 MCP stdio）。

use super::mcp::McpAdapter;
use super::mcp_http::HttpSession;
use super::mcp_protocol::{
    LEGACY_LATEST, LEGACY_OLDEST, MODERN, RpcError, content_text, id_matches,
    legacy_version_from_initialize, modern_params, modern_version_from_discover,
    operations_from_result, parse_message,
};
use crate::kernel::api::fence::{FencePlan, FenceRunPolicy, NetPolicy};
use crate::kernel::ports::{Log, Service, ServiceSpec};
use crate::units::business::residents::api::Operation;
use crate::units::business::residents::ports::{
    ConnectionAdapter, ConnectionLaunchSpec, OperationsRefresh, ServiceInstance,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// 目的：一个跑着的 stdio MCP 会话（核心级连接的协议协商与工具调用）。
pub(crate) struct StdioSession {
    id: String,
    transport: Box<dyn Service>,
    next_id: u64,
    modern: bool,
    version: String,
    list_changed: bool,
    alive: bool,
}

impl StdioSession {
    fn stop(&mut self) {
        self.alive = false;
        self.transport.kill();
    }

    fn send_value(&mut self, value: &Value) -> Result<(), String> {
        match self.transport.send(&value.to_string()) {
            Ok(()) => Ok(()),
            Err(e) => {
                self.alive = false;
                Err(e)
            }
        }
    }

    fn recv_value(&mut self) -> Result<Value, String> {
        let line = match self.transport.recv() {
            Ok(line) => line,
            Err(e) => {
                self.alive = false;
                return Err(e);
            }
        };
        serde_json::from_str(&line)
            .map_err(|e| format!("MCP 服务返回的不是 JSON：{}（原文：{}）", e, line))
    }

    /// 目的：发带 id 的请求并等到匹配响应；期间的通知被跳过（`tools/list_changed` 记下）。
    /// 返回：JSON-RPC 错误是 Ok(Err)，传输 / 形状错误是 Err。
    fn rpc_exchange(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, RpcError>, String> {
        let id = self.next_id;
        self.next_id += 1;
        let params = if self.modern {
            modern_params(params)
        } else {
            params
        };
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.send_value(&msg)?;
        loop {
            let value = self.recv_value()?;
            match parse_message(&value)? {
                super::mcp_protocol::ParsedMessage::Notification { method, .. } => {
                    if method == "notifications/tools/list_changed" {
                        self.list_changed = true;
                    }
                }
                super::mcp_protocol::ParsedMessage::Response { id: got, result } => {
                    if id_matches(&got, id) {
                        return Ok(result);
                    }
                }
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        match self.rpc_exchange(method, params)? {
            Ok(result) => Ok(result),
            Err(err) => Err(err.describe(method)),
        }
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.send_value(&json!({ "jsonrpc": "2.0", "method": method }))
    }

    fn list_tools(&mut self) -> Result<Vec<Operation>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0usize;
        loop {
            pages += 1;
            if pages > 100 {
                return Err("tools/list 翻页超过 100 页（疑似循环游标）".to_string());
            }
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let result = self.request("tools/list", params)?;
            out.extend(operations_from_result(&result));
            match result.get("nextCursor").and_then(Value::as_str) {
                Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    fn handshake(&mut self, log: &Arc<dyn Log + Send + Sync>) -> Result<Vec<Operation>, String> {
        // 现代协议先发 server/discover；收到 JSON-RPC 错误（不含未支持版本）或传输错误才回退 initialize。
        match self.rpc_exchange("server/discover", json!({})) {
            Ok(Ok(result)) => {
                let version = modern_version_from_discover(&result)?;
                self.version = version;
                log.info(
                    "residents::mcp_connection",
                    &format!("MCP 连接 {} 采用协议 {}", self.id, self.version),
                );
            }
            Ok(Err(err)) if err.is_unsupported_version() => {
                let supported = err.supported_versions();
                let legacy = if supported.iter().any(|v| v == MODERN) {
                    None
                } else if supported.iter().any(|v| v == LEGACY_LATEST) {
                    Some(LEGACY_LATEST)
                } else if supported.iter().any(|v| v == LEGACY_OLDEST) {
                    Some(LEGACY_OLDEST)
                } else {
                    None
                };
                match legacy {
                    Some(version) => {
                        log.info(
                            "residents::mcp_connection",
                            &format!(
                                "MCP 服务不支持现代协议 {}（支持：{}），回退旧版 {}",
                                MODERN,
                                supported.join("、"),
                                version
                            ),
                        );
                        self.legacy_handshake(version, log)?;
                    }
                    None => {
                        return Err(format!(
                            "MCP 服务不支持现代协议 {} 且无可回退的旧版：{}",
                            MODERN,
                            err.describe("server/discover")
                        ));
                    }
                }
            }
            Ok(Err(err)) => {
                log.info(
                    "residents::mcp_connection",
                    &format!(
                        "MCP 连接 {} 的 server/discover 不被接受（{}），回退旧版 initialize",
                        self.id,
                        err.describe("server/discover")
                    ),
                );
                self.legacy_handshake(LEGACY_LATEST, log)?;
            }
            Err(why) => {
                log.info(
                    "residents::mcp_connection",
                    &format!(
                        "MCP 连接 {} 的 server/discover 传输失败（{}），尝试旧版 initialize",
                        self.id, why
                    ),
                );
                self.legacy_handshake(LEGACY_LATEST, log)?;
            }
        }
        self.list_tools()
    }

    fn legacy_handshake(
        &mut self,
        requested: &str,
        log: &Arc<dyn Log + Send + Sync>,
    ) -> Result<(), String> {
        self.modern = false;
        self.version = requested.to_string();
        self.next_id = 1;
        let result = match self.rpc_exchange(
            "initialize",
            json!({
                "protocolVersion": requested,
                "capabilities": {},
                "clientInfo": {
                    "name": "solomni",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        )? {
            Ok(result) => result,
            Err(err) => return Err(err.describe("initialize")),
        };
        let version = legacy_version_from_initialize(&result);
        if version == MODERN {
            return Err("MCP 服务在旧版 initialize 中返回了现代协议版本".to_string());
        }
        self.version = version;
        log.info(
            "residents::mcp_connection",
            &format!("MCP 连接 {} 采用旧版协议 {}", self.id, self.version),
        );
        self.notify("notifications/initialized")?;
        Ok(())
    }
}

impl ServiceInstance for StdioSession {
    fn call(&mut self, op: &str, args: &Value) -> Result<String, String> {
        let result = self.request("tools/call", json!({ "name": op, "arguments": args }))?;
        let text = content_text(&result);
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            Err(text)
        } else {
            Ok(text)
        }
    }

    fn stop(&mut self) {
        StdioSession::stop(self);
    }

    fn is_alive(&self) -> bool {
        self.alive && self.transport.alive()
    }

    fn take_refreshed_operations(&mut self) -> OperationsRefresh {
        if !self.list_changed {
            return OperationsRefresh::NoChange;
        }
        self.list_changed = false;
        match self.list_tools() {
            Ok(ops) => OperationsRefresh::Refreshed(ops),
            Err(e) => {
                self.list_changed = true;
                OperationsRefresh::Failed(e)
            }
        }
    }
}

/// 目的：为一个 stdio 连接完成协商并构造会话；协商失败时先关掉子进程再报错。
fn connect_stdio(
    id: &str,
    transport: Box<dyn Service>,
    log: Arc<dyn Log + Send + Sync>,
) -> Result<(StdioSession, Vec<Operation>), String> {
    let mut session = StdioSession {
        id: id.to_string(),
        transport,
        next_id: 1,
        modern: true,
        version: MODERN.to_string(),
        list_changed: false,
        alive: true,
    };
    match session.handshake(&log) {
        Ok(operations) => Ok((session, operations)),
        Err(e) => {
            session.stop();
            Err(e)
        }
    }
}

impl ConnectionAdapter for McpAdapter {
    fn start_connection(
        &self,
        spec: &ConnectionLaunchSpec,
    ) -> Result<(Box<dyn ServiceInstance>, Vec<Operation>), String> {
        match spec.transport.as_str() {
            "http" => {
                let (session, operations) = HttpSession::connect(spec, Arc::clone(&self.log))?;
                Ok((Box::new(session), operations))
            }
            "stdio" => {
                self.log.warn(
                    "residents::mcp_connection",
                    &format!(
                        "MCP 连接 {} 以宿主权限运行 stdio 命令（不经 OS 围栏；仅启动你显式配置的本地命令）",
                        spec.id
                    ),
                );
                let home = crate::kernel::api::env::temp_dir()
                    .join("solomni-mcp")
                    .join(&spec.id);
                crate::kernel::api::fs::ensure_dir(&home)
                    .map_err(|e| format!("准备 MCP 连接临时目录失败：{}", e))?;
                let cwd = crate::kernel::api::env::current_dir().unwrap_or_else(|_| home.clone());
                let tag = format!("mcp-connection/{}", spec.id);
                let fence = FencePlan {
                    tag: tag.clone(),
                    lease: crate::kernel::api::fence::call_lease(&tag),
                    home,
                    cwd,
                    grants: Vec::new(),
                    net: NetPolicy::Off,
                };
                let policy = FenceRunPolicy {
                    unfenced: true,
                    ..Default::default()
                };
                let transport = self.host.open(&ServiceSpec {
                    fence,
                    policy,
                    command: spec.command.clone(),
                    env: Vec::new(),
                    path: None,
                })?;
                let (session, operations) =
                    connect_stdio(&spec.id, transport, Arc::clone(&self.log))?;
                Ok((Box::new(session), operations))
            }
            other => Err(format!("不支持的 MCP 连接传输：{}", other)),
        }
    }
}
