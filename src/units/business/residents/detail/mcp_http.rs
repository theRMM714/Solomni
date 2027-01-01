//! 目的：核心级 MCP 连接的 Streamable HTTP 会话——现代 2026-07-28 优先，失败回退旧版 initialize。
//! 管：POST JSON-RPC（`Accept: application/json, text/event-stream`）、协议 / 会话 / 认证头、
//!   JSON 与 SSE 响应解析、`Mcp-Method` / `Mcp-Name` / `Mcp-Param-*`、现代发现与旧版回退握手、
//!   工具列表与调用、核心出站准入与超时、错误脱敏。
//! 不管：stdio（在 `mcp_connection.rs`）、纯解析与 `x-mcp-header` 校验（在 `mcp_protocol.rs`）、生命周期与信任（在 service）。
//! 联动：`mcp_connection.rs` 构造；HTTP 拒绝 / 旧版回退细节见 docs/residents/README.md。

use super::mcp_protocol::{
    LEGACY_LATEST, LEGACY_OLDEST, MODERN, ParamHeader, RpcError, call_param_headers, content_text,
    encode_header_value, id_matches, legacy_version_from_initialize, modern_params,
    modern_version_from_discover, parse_message, parse_sse, tool_param_headers,
};
use crate::kernel::api::admit;
use crate::kernel::ports::Log;
use crate::units::business::residents::api::Operation;
use crate::units::business::residents::ports::{
    ConnectionLaunchSpec, OperationsRefresh, ServiceInstance,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// 目的：一次 HTTP 应答的原始事实。
struct HttpReply {
    status: u16,
    content_type: String,
    session_id: Option<String>,
    body: String,
}

/// 目的：一个跑着的 Streamable HTTP MCP 会话。
pub(crate) struct HttpSession {
    id: String,
    url: String,
    auth: String,
    header: String,
    key: Option<String>,
    timeout_secs: u64,
    modern: bool,
    version: String,
    session_id: Option<String>,
    next_id: u64,
    list_changed: bool,
    alive: bool,
    headers_by_tool: BTreeMap<String, Vec<ParamHeader>>,
    log: Arc<dyn Log + Send + Sync>,
}

impl HttpSession {
    fn redact(&self, text: String) -> String {
        match &self.key {
            Some(key) if !key.is_empty() => text.replace(key, "***"),
            _ => text,
        }
    }

    fn auth_headers(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(key) = &self.key {
            match self.auth.as_str() {
                "bearer" => out.push(("Authorization".to_string(), format!("Bearer {}", key))),
                "header" if !self.header.is_empty() => out.push((self.header.clone(), key.clone())),
                _ => {}
            }
        }
        out
    }

    fn base_headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            (
                "Accept".to_string(),
                "application/json, text/event-stream".to_string(),
            ),
        ];
        headers.extend(self.auth_headers());
        headers
    }

    /// 目的：一次入站 HTTP POST；拿核心出站准入、按总超时读完整应答复。
    fn post_raw(&self, body: &str, headers: &[(String, String)]) -> Result<HttpReply, String> {
        let wait = admit::Wait::new(admit::WAIT_BUDGET);
        let _permit = admit::acquire_outbound(
            admit::Lane::Interactive,
            &format!("mcp-connection/{}", self.id),
            &wait,
        )
        .map_err(|e| self.redact(e.to_string()))?;
        let connect = self.timeout_secs.clamp(1, 10);
        let agent = crate::kernel::api::net::client(connect, self.timeout_secs.max(1));
        let mut req = agent.post(&self.url);
        for (name, value) in headers {
            req = req.header(name.as_str(), value.as_str());
        }
        let resp = req
            .send(body.to_string())
            .map_err(|e| self.redact(format!("HTTP 请求 {} 失败：{}", self.url, e)))?;
        let status = resp.status().as_u16();
        let session_id = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut reader = resp.into_body();
        let body = reader
            .read_to_string()
            .map_err(|e| self.redact(format!("读取 MCP 服务响应失败：{}", e)))?;
        Ok(HttpReply {
            status,
            content_type,
            session_id,
            body,
        })
    }

    /// 目的：从一份 HTTP 应答解析匹配的 JSON-RPC 响应（JSON 单对象或 SSE 事件流）；服务端通知按 `list_changed` 记下。
    fn parse_rpc_reply(
        &mut self,
        reply: &HttpReply,
        expected_id: u64,
        method: &str,
    ) -> Result<Result<Value, RpcError>, String> {
        let is_sse = reply.content_type.contains("text/event-stream");
        let mut values: Vec<Value> = Vec::new();
        if is_sse {
            for data in parse_sse(&reply.body) {
                let value: Value = serde_json::from_str(&data)
                    .map_err(|e| self.redact(format!("SSE 事件不是 JSON：{}", e)))?;
                values.push(value);
            }
        } else {
            let value: Value = serde_json::from_str(&reply.body)
                .map_err(|e| self.redact(format!("响应不是 JSON：{}", e)))?;
            match value {
                Value::Array(items) => values.extend(items),
                other => values.push(other),
            }
        }
        for value in values {
            let parsed =
                parse_message(&value).map_err(|e| self.redact(format!("远端消息非法：{}", e)))?;
            match parsed {
                super::mcp_protocol::ParsedMessage::Notification { method, .. } => {
                    if method == "notifications/tools/list_changed" {
                        self.list_changed = true;
                    }
                }
                super::mcp_protocol::ParsedMessage::Response { id, result } => {
                    if id_matches(&id, expected_id) {
                        return Ok(result);
                    }
                }
            }
        }
        Err(format!(
            "MCP 服务没有返回 {} 的响应（HTTP {}）",
            method, reply.status
        ))
    }

    /// 目的：POST 一个带 id 的 JSON-RPC 请求；传输错误返回 Err，JSON-RPC 错误返回 Ok(Err)。
    fn rpc_post(
        &mut self,
        method: &str,
        params: Value,
        tool: Option<&str>,
        extra_headers: Vec<(String, String)>,
    ) -> Result<Result<Value, RpcError>, String> {
        let id = self.next_id;
        self.next_id += 1;
        let params = if self.modern {
            modern_params(params)
        } else {
            params
        };
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let mut headers = self.base_headers();
        if self.modern {
            headers.push(("MCP-Protocol-Version".to_string(), MODERN.to_string()));
            headers.push(("Mcp-Method".to_string(), method.to_string()));
            if let Some(tool) = tool {
                headers.push(("Mcp-Name".to_string(), encode_header_value(tool)));
            }
        } else if self.version.as_str() >= "2025-06-18" {
            headers.push(("MCP-Protocol-Version".to_string(), self.version.clone()));
        }
        if let Some(session) = &self.session_id {
            headers.push(("MCP-Session-Id".to_string(), session.clone()));
        }
        headers.extend(extra_headers);
        let reply = self.post_raw(&body.to_string(), &headers)?;
        if !(200..300).contains(&reply.status) {
            // 非 2xx 也可能是 JSON-RPC 错误体：先尝试解析，再退回状态 + 脱敏片段。
            if let Ok(parsed) = self.parse_rpc_reply(&reply, id, method) {
                return Ok(parsed);
            }
            let snippet: String = reply.body.chars().take(240).collect();
            return Err(self.redact(format!("MCP 服务返回 HTTP {}：{}", reply.status, snippet)));
        }
        self.parse_rpc_reply(&reply, id, method)
    }

    /// 目的：发一条 legacy 通知（无 id）；成功接受 2xx。
    fn notify(&mut self, method: &str) -> Result<(), String> {
        let body = json!({ "jsonrpc": "2.0", "method": method });
        let mut headers = self.base_headers();
        if self.version.as_str() >= "2025-06-18" {
            headers.push(("MCP-Protocol-Version".to_string(), self.version.clone()));
        }
        if let Some(session) = &self.session_id {
            headers.push(("MCP-Session-Id".to_string(), session.clone()));
        }
        let reply = self.post_raw(&body.to_string(), &headers)?;
        if (200..300).contains(&reply.status) {
            return Ok(());
        }
        let snippet: String = reply.body.chars().take(240).collect();
        Err(self.redact(format!(
            "MCP 服务在 {} 返回 HTTP {}：{}",
            method, reply.status, snippet
        )))
    }

    /// 目的：请求并返回 result；JSON-RPC 错误变成带方法名的错误文本。
    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let tool = if method == "tools/call" {
            params
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
        } else {
            None
        };
        let mut extra = Vec::new();
        if method == "tools/call"
            && let Some(name) = &tool
            && let Some(headers) = self.headers_by_tool.get(name)
        {
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            extra = call_param_headers(headers, &args)?;
        }
        match self.rpc_post(method, params, tool.as_deref(), extra)? {
            Ok(result) => Ok(result),
            Err(err) => Err(self.redact(err.describe(method))),
        }
    }

    /// 目的：`tools/list` 游标翻页；现代 HTTP 的每个工具都按 `x-mcp-header` 标注校验，不合规则的剔除并记日志。
    fn list_tools(&mut self) -> Result<Vec<Operation>, String> {
        let mut out = Vec::new();
        let mut headers_map: BTreeMap<String, Vec<ParamHeader>> = BTreeMap::new();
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
            if let Some(tools) = result.get("tools").and_then(Value::as_array) {
                for tool in tools {
                    let name = tool
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let schema = tool.get("inputSchema").cloned().unwrap_or(Value::Null);
                    let headers = if self.modern {
                        match tool_param_headers(&schema) {
                            Ok(h) => h,
                            Err(e) => {
                                self.log.warn(
                                    "residents::mcp_http",
                                    &format!(
                                        "MCP 连接 {} 的工具 {} 标注非法，已从清单剔除：{}",
                                        self.id, name, e
                                    ),
                                );
                                continue;
                            }
                        }
                    } else {
                        Vec::new()
                    };
                    headers_map.insert(name.clone(), headers);
                    out.push(Operation {
                        name,
                        description: tool
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        parameters: tool.get("inputSchema").filter(|v| v.is_object()).cloned(),
                    });
                }
            }
            match result.get("nextCursor").and_then(Value::as_str) {
                Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        self.headers_by_tool = headers_map;
        Ok(out)
    }

    /// 目的：现代探测：先发 server/discover；只有 2xx 的合法结果才算现代，4xx 才回退旧版 initialize。
    fn probe_modern(&mut self) -> Result<Value, ProbeOutcome> {
        let id = 1u64;
        self.next_id = 2;
        self.modern = true;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "server/discover",
            "params": modern_params(json!({})),
        });
        let mut headers = self.base_headers();
        headers.push(("MCP-Protocol-Version".to_string(), MODERN.to_string()));
        headers.push(("Mcp-Method".to_string(), "server/discover".to_string()));
        let reply = match self.post_raw(&body.to_string(), &headers) {
            Ok(r) => r,
            Err(e) => return Err(ProbeOutcome::Fatal(e)),
        };
        if (200..300).contains(&reply.status) {
            return match self.parse_rpc_reply(&reply, id, "server/discover") {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(err)) if err.is_unsupported_version() => Err(ProbeOutcome::Unsupported(err)),
                Ok(Err(err)) => Err(ProbeOutcome::Legacy(err.describe("server/discover"))),
                Err(e) => Err(ProbeOutcome::Legacy(e)),
            };
        }
        if (400..500).contains(&reply.status) {
            if let Ok(Err(err)) = self.parse_rpc_reply(&reply, id, "server/discover")
                && err.is_unsupported_version()
            {
                return Err(ProbeOutcome::Unsupported(err));
            }
            return Err(ProbeOutcome::Legacy(format!("HTTP {}", reply.status)));
        }
        let snippet: String = reply.body.chars().take(200).collect();
        Err(ProbeOutcome::Fatal(self.redact(format!(
            "MCP 服务返回 HTTP {}：{}",
            reply.status, snippet
        ))))
    }

    /// 目的：旧版 Streamable HTTP 握手：initialize（无协议头）→ 采用回选版本与会话 id → notifications/initialized。
    fn legacy_handshake(&mut self, requested: &str) -> Result<(), String> {
        self.modern = false;
        self.version = requested.to_string();
        self.session_id = None;
        self.next_id = 1;
        let id = 1u64;
        self.next_id = 2;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": requested,
                "capabilities": {},
                "clientInfo": {
                    "name": "solomni",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            },
        });
        let headers = self.base_headers();
        let reply = self.post_raw(&body.to_string(), &headers)?;
        if !(200..300).contains(&reply.status) {
            let snippet: String = reply.body.chars().take(240).collect();
            return Err(self.redact(format!(
                "旧版 MCP 握手返回 HTTP {}：{}",
                reply.status, snippet
            )));
        }
        if let Some(session) = &reply.session_id {
            self.session_id = Some(session.clone());
        }
        let result = match self.parse_rpc_reply(&reply, id, "initialize")? {
            Ok(result) => result,
            Err(err) => return Err(self.redact(err.describe("initialize"))),
        };
        let version = legacy_version_from_initialize(&result);
        if version == MODERN {
            return Err("MCP 服务在旧版 initialize 中返回了现代协议版本".to_string());
        }
        self.version = version;
        self.log.info(
            "residents::mcp_http",
            &format!("MCP 连接 {} 采用旧版协议 {}", self.id, self.version),
        );
        self.notify("notifications/initialized")?;
        Ok(())
    }

    /// 目的：创建一个 Streamable HTTP 会话并完成协商与首次工具发现。
    pub(crate) fn connect(
        spec: &ConnectionLaunchSpec,
        log: Arc<dyn Log + Send + Sync>,
    ) -> Result<(HttpSession, Vec<Operation>), String> {
        let key = spec.api_key.clone();
        if matches!(spec.auth.as_str(), "bearer" | "header")
            && key.as_deref().is_none_or(str::is_empty)
        {
            return Err(format!("MCP 连接 {} 缺少 API key", spec.id));
        }
        let mut session = HttpSession {
            id: spec.id.clone(),
            url: spec.url.trim().to_string(),
            auth: spec.auth.clone(),
            header: spec.header.trim().to_string(),
            key,
            timeout_secs: spec.timeout_secs.max(1),
            modern: true,
            version: MODERN.to_string(),
            session_id: None,
            next_id: 1,
            list_changed: false,
            alive: true,
            headers_by_tool: BTreeMap::new(),
            log: Arc::clone(&log),
        };
        let legacy_fallback = |session: &mut HttpSession, why: String| -> Result<(), String> {
            log.info(
                "residents::mcp_http",
                &format!(
                    "MCP 连接 {} 现代探测失败（{}），回退旧版 initialize",
                    session.id, why
                ),
            );
            session.legacy_handshake(LEGACY_LATEST)
        };
        match session.probe_modern() {
            Ok(result) => {
                let version =
                    modern_version_from_discover(&result).map_err(|e| session.redact(e))?;
                session.version = version;
                log.info(
                    "residents::mcp_http",
                    &format!("MCP 连接 {} 采用协议 {}", session.id, session.version),
                );
            }
            Err(ProbeOutcome::Unsupported(err)) => {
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
                            "residents::mcp_http",
                            &format!(
                                "MCP 连接 {} 的现代版本不被支持（支持：{}），按 supportedVersions 回退旧版 {}",
                                session.id,
                                supported.join("、"),
                                version
                            ),
                        );
                        session.legacy_handshake(version)?;
                    }
                    None => {
                        return Err(session.redact(format!(
                            "MCP 服务不支持现代协议 {} 且无可回退的旧版：{}",
                            MODERN,
                            err.describe("server/discover")
                        )));
                    }
                }
            }
            Err(ProbeOutcome::Legacy(why)) => legacy_fallback(&mut session, why)?,
            Err(ProbeOutcome::Fatal(e)) => return Err(e),
        }
        let operations = session.list_tools()?;
        Ok((session, operations))
    }
}

/// 目的：现代探测失败的分类：不支持版本（可看 supported 决定）、旧版回退信号、传输 / 5xx 致命错误。
enum ProbeOutcome {
    Unsupported(RpcError),
    Legacy(String),
    Fatal(String),
}

impl ServiceInstance for HttpSession {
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
        self.alive = false;
    }

    fn is_alive(&self) -> bool {
        self.alive
    }

    fn take_refreshed_operations(&mut self) -> OperationsRefresh {
        // Streamable HTTP 没有可长挂的 GET 流（现代 subscriptions/listen 不在 v1）：每次调用前后主动重列，
        // 从而发现清单变化并交给与 stdio 相同的基线比较 / 冻结判据。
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
