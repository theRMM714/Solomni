//! 目的：MCP 协议层的纯函数——现代版本常量、JSON-RPC 消息解析、SSE 解析、工具结果翻译、请求头与 `x-mcp-header` 映射。
//! 管：`MODERN` / 旧版回退版本、`_meta`、`RpcError`、`ParsedMessage`、`parse_sse`、`content_text`、
//!   `encode_header_value`、`tool_param_headers` / `call_param_headers`（HTTP 头注入的标注校验与取值）。
//! 不管：网络与进程传输（在 `mcp_http.rs` / `mcp_connection.rs`）、生命周期与信任（在 service）。
//! 联动：`mcp_connection.rs` / `mcp_http.rs` 消费；`mcp.rs` 共用 `content_text`；协议依据 2026-07-28 并兼容 2025-11-25 / 2024-11-05。

use crate::units::business::residents::api::Operation;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// 目的：现代 MCP 协议版本（无 initialize / 会话；每个请求带 `_meta`）。
pub(crate) const MODERN: &str = "2026-07-28";
/// 目的：旧版回退的首选协议版本。
pub(crate) const LEGACY_LATEST: &str = "2025-11-25";
/// 目的：旧版回退的最老协议版本。
pub(crate) const LEGACY_OLDEST: &str = "2024-11-05";

/// 目的：服务器回传的 JSON-RPC 错误对象。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    /// 目的：从 JSON-RPC `error` 值解析；缺 code / message 时给稳定占位，不吞掉错误。
    pub(crate) fn from_value(value: &Value) -> RpcError {
        RpcError {
            code: value.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("（无说明）")
                .to_string(),
            data: value.get("data").cloned(),
        }
    }
    /// 目的：面向用户 / 日志的错误文本（data 只在有值时附上，限长）。
    pub(crate) fn describe(&self, method: &str) -> String {
        let mut text = format!(
            "服务在 {} 上报错（{}）：{}",
            method, self.code, self.message
        );
        if let Some(data) = &self.data {
            let raw = serde_json::to_string(data).unwrap_or_default();
            let mut snippet: String = raw.chars().take(240).collect();
            if raw.chars().count() > 240 {
                snippet.push('…');
            }
            text.push_str(&format!("；data={}", snippet));
        }
        text
    }
    /// 目的：是否是现代协议的「Unsupported protocol version」错误。
    pub(crate) fn is_unsupported_version(&self) -> bool {
        self.code == -32022
    }
    /// 目的：错误 data 里的 `supported` 协议版本列表（缺 / 非法形状 = 空表）。
    pub(crate) fn supported_versions(&self) -> Vec<String> {
        self.data
            .as_ref()
            .and_then(|d| d.get("supported"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// 目的：一条远端消息（服务端通知或响应）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ParsedMessage {
    Notification {
        method: String,
        id: Option<Value>,
    },
    Response {
        id: Value,
        result: Result<Value, RpcError>,
    },
}

/// 目的：解析一条 JSON-RPC 2.0 消息；形状不合法 = Err（不静默跳过坏响应）。
pub(crate) fn parse_message(value: &Value) -> Result<ParsedMessage, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "响应不是 JSON 对象".to_string())?;
    if let Some(method) = obj.get("method").and_then(Value::as_str) {
        return Ok(ParsedMessage::Notification {
            method: method.to_string(),
            id: obj.get("id").cloned(),
        });
    }
    let id = obj
        .get("id")
        .cloned()
        .ok_or_else(|| "响应缺少 id".to_string())?;
    if let Some(err) = obj.get("error") {
        return Ok(ParsedMessage::Response {
            id,
            result: Err(RpcError::from_value(err)),
        });
    }
    Ok(ParsedMessage::Response {
        id,
        result: Ok(obj.get("result").cloned().unwrap_or(Value::Null)),
    })
}

/// 目的：远端 id 是否匹配我们发出的数字 id（兼容服务把它回成字符串）。
pub(crate) fn id_matches(id: &Value, expected: u64) -> bool {
    id.as_u64() == Some(expected) || id.as_str() == Some(expected.to_string().as_str())
}

/// 目的：解析一份 SSE 响应体，按事件边界合并 `data:` 行（忽略注释 / event / id / retry）；返回每个事件的 data。
pub(crate) fn parse_sse(body: &str) -> Vec<String> {
    let mut events = Vec::new();
    let mut data: Vec<String> = Vec::new();
    let flush = |data: &mut Vec<String>, events: &mut Vec<String>| {
        if !data.is_empty() {
            events.push(data.join("\n"));
            data.clear();
        }
    };
    for raw in body.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            flush(&mut data, &mut events);
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            data.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
        }
    }
    flush(&mut data, &mut events);
    events
}

/// 目的：把 `tools/call` 的回执拼成给上层的文本——`content` 各项如实（非文本项标注，不静默丢），并带上 `structuredContent`。
pub(crate) fn content_text(result: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    for item in result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match item.get("text").and_then(Value::as_str) {
            Some(text) => parts.push(text.to_string()),
            None => parts.push(content_label(item)),
        }
    }
    if let Some(structured) = result.get("structuredContent") {
        parts.push(format!(
            "[structuredContent] {}",
            serde_json::to_string(structured).unwrap_or_else(|_| "{}".to_string())
        ));
    }
    if parts.is_empty() {
        serde_json::to_string(result).unwrap_or_else(|_| "{}".to_string())
    } else {
        parts.join("\n")
    }
}

/// 目的：一个非文本 `content` 项的如实标注（图片 / 音频 / 资源 / 未知类型），不猜内容。
pub(crate) fn content_label(item: &Value) -> String {
    let ty = item
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    match ty {
        "image" | "audio" => {
            let mime = item.get("mimeType").and_then(Value::as_str).unwrap_or("");
            let bytes = item
                .get("data")
                .and_then(Value::as_str)
                .map(str::len)
                .unwrap_or(0);
            format!("[{} {} {} 字节 base64]", ty, mime, bytes)
        }
        "resource" => {
            let uri = item
                .get("resource")
                .and_then(|r| r.get("uri"))
                .and_then(Value::as_str)
                .or_else(|| item.get("uri").and_then(Value::as_str))
                .unwrap_or("");
            format!("[resource {}]", uri)
        }
        _ => format!(
            "[{}] {}",
            ty,
            serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string())
        ),
    }
}

/// 目的：把 `tools/list` 结果翻成操作清单；`inputSchema` 原样收下（不存在 = None），空名跳过。
pub(crate) fn operations_from_result(result: &Value) -> Vec<Operation> {
    let mut out = Vec::new();
    for tool in result
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = tool
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            continue;
        }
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
    out
}

/// 目的：现代请求的 params 补上 `_meta`（protocolVersion / clientCapabilities / clientInfo）；原 params 不是对象时重开对象。
pub(crate) fn modern_params(params: Value) -> Value {
    let mut obj: Map<String, Value> = match params {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    obj.insert(
        "_meta".to_string(),
        json!({
            "io.modelcontextprotocol/protocolVersion": MODERN,
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {
                "name": "solomni",
                "version": env!("CARGO_PKG_VERSION"),
            },
        }),
    );
    Value::Object(obj)
}

/// 目的：从 `server/discover` 结果里选现代版本：只支持 2026-07-28，找不到 = 如实报错（含服务端支持列表）。
pub(crate) fn modern_version_from_discover(result: &Value) -> Result<String, String> {
    let supported: Vec<String> = result
        .get("supportedVersions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if supported.iter().any(|v| v == MODERN) {
        Ok(MODERN.to_string())
    } else {
        Err(format!(
            "MCP 服务端不支持协议版本 {}（supportedVersions：{}）",
            MODERN,
            if supported.is_empty() {
                "（未声明）".to_string()
            } else {
                supported.join("、")
            }
        ))
    }
}

/// 目的：旧版 initialize 回选的协议版本：缺省按最老的 2024-11-05。
pub(crate) fn legacy_version_from_initialize(result: &Value) -> String {
    result
        .get("protocolVersion")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .unwrap_or(LEGACY_OLDEST)
        .to_string()
}

/// 目的：HTTP 头值编码：安全可见 ASCII（无首尾空白、非 base64 sentinel）原样，否则用 `=?base64?...?=`。
pub(crate) fn encode_header_value(raw: &str) -> String {
    let safe = !raw.is_empty()
        && raw.trim() == raw
        && raw
            .bytes()
            .all(|b| b == 0x20 || b == 0x09 || (0x21..=0x7E).contains(&b))
        && !(raw.starts_with("=?base64?") && raw.ends_with("?="));
    if safe {
        raw.to_string()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(raw.as_bytes()))
    }
}

/// 目的：一个 `x-mcp-header` 映射（参数路径 → 头名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParamHeader {
    pub path: Vec<String>,
    pub name: String,
}

fn valid_header_token(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn scan_schema(
    node: &Value,
    path: &[String],
    allowed: bool,
    out: &mut Vec<ParamHeader>,
    seen: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    if let Value::Array(items) = node {
        for item in items {
            scan_schema(item, path, false, out, seen)?;
        }
        return Ok(());
    }
    let Some(obj) = node.as_object() else {
        return Ok(());
    };
    if let Some(marker) = obj.get("x-mcp-header") {
        if !allowed || path.is_empty() {
            return Err("x-mcp-header 只能声明在 properties 链上的工具参数上".to_string());
        }
        let name = marker
            .as_str()
            .ok_or_else(|| "x-mcp-header 必须是字符串".to_string())?;
        if !valid_header_token(name) {
            return Err(format!("x-mcp-header 头名不合法：{}", name));
        }
        let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(ty, "string" | "integer" | "boolean") {
            return Err(format!(
                "x-mcp-header 只允许声明在 string / integer / boolean 参数上（收到 {}）",
                if ty.is_empty() { "未声明类型" } else { ty }
            ));
        }
        let key = name.to_ascii_lowercase();
        if let Some(previous) = seen.get(&key) {
            return Err(format!(
                "x-mcp-header 头名大小写不敏感重复：{}（{} 与 {}）",
                name,
                previous.join("."),
                path.join(".")
            ));
        }
        seen.insert(key, path.to_vec());
        out.push(ParamHeader {
            path: path.to_vec(),
            name: name.to_string(),
        });
    }
    for (key, value) in obj {
        if key == "properties" {
            if let Some(props) = value.as_object() {
                for (prop, sub) in props {
                    let mut next = path.to_vec();
                    next.push(prop.clone());
                    scan_schema(sub, &next, allowed, out, seen)?;
                }
            }
        } else {
            scan_schema(value, path, false, out, seen)?;
        }
    }
    Ok(())
}

/// 目的：校验并提取工具的 `x-mcp-header` 标注；任何不合规（位置 / 类型 / 头名 / 重复）都使该工具无效。
pub(crate) fn tool_param_headers(schema: &Value) -> Result<Vec<ParamHeader>, String> {
    let mut out = Vec::new();
    let mut seen = BTreeMap::new();
    scan_schema(schema, &[], true, &mut out, &mut seen)?;
    Ok(out)
}

/// 目的：按标注从 `tools/call` 的参数里取头值：缺失 / null / 空串省略；非原始值报错；头名 `Mcp-Param-{name}`。
pub(crate) fn call_param_headers(
    headers: &[ParamHeader],
    args: &Value,
) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for header in headers {
        let mut current = args;
        let mut found = true;
        for step in &header.path {
            match current.get(step) {
                Some(next) => current = next,
                None => {
                    found = false;
                    break;
                }
            }
        }
        if !found || current.is_null() {
            continue;
        }
        let value = match current {
            Value::String(s) => {
                if s.is_empty() {
                    continue;
                }
                s.clone()
            }
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    if i.unsigned_abs() > 9_007_199_254_740_991 {
                        return Err(format!(
                            "参数 {} 的整数超出 JavaScript 安全范围",
                            header.path.join(".")
                        ));
                    }
                    i.to_string()
                } else if let Some(u) = n.as_u64() {
                    if u > 9_007_199_254_740_991 {
                        return Err(format!(
                            "参数 {} 的整数超出 JavaScript 安全范围",
                            header.path.join(".")
                        ));
                    }
                    u.to_string()
                } else {
                    return Err(format!(
                        "参数 {} 必须是 string / integer / boolean（不能是小数）",
                        header.path.join(".")
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "参数 {} 必须是 string / integer / boolean（不能是数组 / 对象）",
                    header.path.join(".")
                ));
            }
        };
        out.push((
            format!("Mcp-Param-{}", header.name),
            encode_header_value(&value),
        ));
    }
    Ok(out)
}
