//! 目的：核心级 MCP 客户端契约用例——协议纯函数、stdio 现代与兼容版本回退、Streamable HTTP 现代 SSE 与兼容版本回退、头注入与密钥脱敏。
//! 管：`mcp_protocol` 的 SSE / 头编码 / x-mcp-header 校验与取值；`McpAdapter::start_connection` 的 stdio 与 HTTP 行为；
//!   本地回环 HTTP 边界请求形状与回退路径。
//! 不管：登记处 / 生命周期 / 工具面（在 `tests::mcp_connections`）；真实外部 MCP 服务。
//! 联动：实现见 src/units/business/residents/detail/mcp_{protocol,http,connection}.rs。

use crate::kernel::ports::ServiceHost;
use crate::tests::doubles::{RecordingLog, ScriptedHost};
use crate::units::business::residents::detail::McpAdapter;
use crate::units::business::residents::detail::mcp_protocol::{
    MODERN, ParamHeader, call_param_headers, encode_header_value, parse_sse, tool_param_headers,
};
use crate::units::business::residents::ports::{
    ConnectionAdapter, ConnectionLaunchSpec, OperationsRefresh,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

fn launch(auth: &str, url: &str, command: &str, api_key: Option<&str>) -> ConnectionLaunchSpec {
    ConnectionLaunchSpec {
        id: "conn".to_string(),
        transport: if url.is_empty() { "stdio" } else { "http" }.to_string(),
        url: url.to_string(),
        command: command.to_string(),
        auth: auth.to_string(),
        header: if auth == "header" {
            "X-Api-Key".to_string()
        } else {
            String::new()
        },
        api_key: api_key.map(str::to_string),
        timeout_secs: 5,
    }
}

fn stdio_adapter(host: &Arc<ScriptedHost>) -> McpAdapter {
    McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    )
}

// ---------- 纯协议函数 ----------
#[test]
fn sse_parser_joins_multiline_data_and_ignores_comments() {
    let body =
        ": keepalive\r\nevent: message\r\ndata: {\"a\":1}\r\n\r\ndata: line1\ndata: line2\n\n";
    let events = parse_sse(body);
    assert_eq!(
        events,
        vec!["{\"a\":1}".to_string(), "line1\nline2".to_string()]
    );
}

#[test]
fn header_value_encodes_non_ascii_and_sentinel_like_values() {
    assert_eq!(encode_header_value("echo"), "echo");
    let encoded = encode_header_value("中文 tool");
    assert!(
        encoded.starts_with("=?base64?") && encoded.ends_with("?="),
        "{}",
        encoded
    );
    let already = "=?base64?YWJj?=";
    assert_ne!(
        encode_header_value(already),
        already,
        "sentinel 形状要再编码"
    );
}

#[test]
fn x_mcp_header_validation_accepts_nested_primitive_and_rejects_bad_places() {
    let schema = json!({
        "type": "object",
        "properties": {
            "region": { "type": "string", "x-mcp-header": "Region" },
            "limit": { "type": "integer", "x-mcp-header": "Limit" },
            "nested": {
                "type": "object",
                "properties": { "flag": { "type": "boolean", "x-mcp-header": "Flag" } }
            }
        }
    });
    let mut headers = tool_param_headers(&schema).expect("合法标注");
    headers.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(
        headers,
        vec![
            ParamHeader {
                path: vec!["nested".into(), "flag".into()],
                name: "Flag".into()
            },
            ParamHeader {
                path: vec!["limit".into()],
                name: "Limit".into()
            },
            ParamHeader {
                path: vec!["region".into()],
                name: "Region".into()
            },
        ]
    );
    let bad_type = json!({"type":"object","properties":{"x":{"type":"number","x-mcp-header":"X"}}});
    assert!(tool_param_headers(&bad_type).is_err(), "非原始类型要拒收");
    let dup = json!({"type":"object","properties":{
        "a":{"type":"string","x-mcp-header":"Region"},
        "b":{"type":"string","x-mcp-header":"region"}
    }});
    assert!(
        tool_param_headers(&dup).is_err(),
        "头名大小写不敏感重复要拒收"
    );
    let composed = json!({"type":"object","properties":{"x":{"allOf":[{"type":"string","x-mcp-header":"X"}]}}});
    assert!(
        tool_param_headers(&composed).is_err(),
        "组合位置的标注要拒收"
    );
}

#[test]
fn x_mcp_header_extracts_values_and_omits_missing_empty_or_null() {
    let headers = vec![
        ParamHeader {
            path: vec!["region".into()],
            name: "Region".into(),
        },
        ParamHeader {
            path: vec!["limit".into()],
            name: "Limit".into(),
        },
        ParamHeader {
            path: vec!["flag".into()],
            name: "Flag".into(),
        },
        ParamHeader {
            path: vec!["nested".into(), "s".into()],
            name: "Nested".into(),
        },
    ];
    let args = json!({"region":"中文","limit":7,"nested":{"s":""}});
    let out = call_param_headers(&headers, &args).expect("取值");
    assert_eq!(out.len(), 2, "空串与缺失 / null 省略：{:?}", out);
    assert_eq!(out[0].0, "Mcp-Param-Region");
    assert!(out[0].1.starts_with("=?base64?"));
    assert_eq!(out[1], ("Mcp-Param-Limit".to_string(), "7".to_string()));
    let too_big = json!({"limit": 9_007_199_254_740_993i64});
    assert!(
        call_param_headers(&headers, &too_big).is_err(),
        "超出 JS 安全整数要拒收"
    );
}

// ---------- stdio：现代协议与兼容版本回退 ----------
#[test]
fn stdio_modern_connection_uses_discover_meta_and_refreshes_on_notification() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"demo","version":"1"}}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"回显","inputSchema":{"type":"object","properties":{"x":{"type":"integer"}}}}],"nextCursor":"c1"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"add","description":"相加"}]}}"#,
        r#"{"jsonrpc":"2.0","id":4,"result":{"content":[{"type":"text","text":"echo hi"}]}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#,
        r#"{"jsonrpc":"2.0","id":5,"result":{"content":[{"type":"text","text":"echo hi 2"}]}}"#,
        r#"{"jsonrpc":"2.0","id":6,"result":{"tools":[{"name":"echo","description":"新说明"}]}}"#,
    ]));
    let adapter = stdio_adapter(&host);
    let (mut instance, ops) = adapter
        .start_connection(&launch("none", "", "python server.py", None))
        .expect("现代 stdio 握手");
    let names: Vec<&str> = ops.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["echo", "add"], "游标翻页收全工具");
    let sent = host.sent.lock().expect("锁").clone();
    assert!(
        sent[0].contains("\"server/discover\""),
        "现代先发 discover：{}",
        sent[0]
    );
    assert!(
        sent[0].contains("io.modelcontextprotocol/protocolVersion"),
        "现代请求必须带 _meta：{}",
        sent[0]
    );
    assert!(
        !sent.iter().any(|s| s.contains("\"initialize\"")),
        "现代协议不发 initialize"
    );
    assert!(
        sent.iter().any(|s| s.contains("\"cursor\":\"c1\"")),
        "翻页带游标"
    );
    assert!(
        sent.iter()
            .filter(|s| s.contains("io.modelcontextprotocol/protocolVersion"))
            .count()
            >= 3,
        "所有现代请求都带 _meta"
    );
    let out = instance.call("echo", &json!({"x":1})).expect("调用");
    assert_eq!(out, "echo hi");
    assert_eq!(
        instance.take_refreshed_operations(),
        OperationsRefresh::NoChange,
        "通知尚未读到时无变化"
    );
    let out = instance
        .call("echo", &json!({"x":2}))
        .expect("第二次调用读到通知");
    assert_eq!(out, "echo hi 2");
    match instance.take_refreshed_operations() {
        OperationsRefresh::Refreshed(ops) => {
            assert_eq!(ops.len(), 1);
            assert_eq!(ops[0].description, "新说明");
        }
        other => panic!("list_changed 后要刷新：{:?}", other),
    }
    assert_eq!(
        instance.take_refreshed_operations(),
        OperationsRefresh::NoChange
    );
    instance.stop();
}

#[test]
fn stdio_legacy_connection_falls_back_on_non_modern_error() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"old"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"legacy","description":"旧工具"}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"from old"}]}}"#,
    ]));
    let log = Arc::new(RecordingLog::new());
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        log.clone(),
    );
    let (mut instance, ops) = adapter
        .start_connection(&launch("none", "", "python old.py", None))
        .expect("旧版回退");
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].name, "legacy");
    let sent = host.sent.lock().expect("锁").clone();
    assert!(sent[0].contains("\"server/discover\""));
    assert!(
        sent[1].contains("\"initialize\""),
        "错误后回退 initialize：{}",
        sent[1]
    );
    assert!(
        sent[1].contains("2025-11-25"),
        "旧版 initialize 首选 2025-11-25：{}",
        sent[1]
    );
    assert!(
        sent.iter().any(|s| s.contains("notifications/initialized")),
        "旧版发 initialized 通知"
    );
    assert!(log.has("2024-11-05"), "回选版本要记日志");
    let list = sent
        .iter()
        .find(|s| s.contains("tools/list"))
        .expect("tools/list");
    assert!(
        !list.contains("io.modelcontextprotocol"),
        "旧版请求不带现代 _meta：{}",
        list
    );
    assert_eq!(
        instance.call("legacy", &json!({})).expect("调用"),
        "from old"
    );
    instance.stop();
}

#[test]
fn stdio_unsupported_modern_version_uses_supported_legacy_list() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32022,"message":"Unsupported protocol version","data":{"supported":["2024-11-05"],"requested":"2026-07-28"}}}"#,
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[]}}"#,
    ]));
    let adapter = stdio_adapter(&host);
    let (mut instance, ops) = adapter
        .start_connection(&launch("none", "", "python old.py", None))
        .expect("按 supportedVersions 回退旧版");
    assert!(ops.is_empty());
    let sent = host.sent.lock().expect("锁").clone();
    let init = sent
        .iter()
        .find(|s| s.contains("\"initialize\""))
        .expect("initialize");
    assert!(
        init.contains("2024-11-05"),
        "按 supported 里的 2024-11-05 重试：{}",
        init
    );
    instance.stop();
}

// ---------- 本地回环 HTTP 模拟边界 ----------
#[derive(Clone)]
struct Seen {
    method: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct Reply {
    code: u16,
    content_type: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn json(code: u16, body: impl Into<String>) -> Reply {
        Reply {
            code,
            content_type: "application/json",
            headers: Vec::new(),
            body: body.into(),
        }
    }
    fn sse(body: impl Into<String>) -> Reply {
        Reply {
            code: 200,
            content_type: "text/event-stream",
            headers: Vec::new(),
            body: body.into(),
        }
    }
    fn header(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

struct MockHttp {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockHttp {
    fn start<F>(handler: F) -> MockHttp
    where
        F: Fn(&Seen) -> Reply + Send + 'static,
    {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("起本地模拟 MCP 服务");
        let port = server.server_addr().to_ip().expect("TCP 地址").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_thread = Arc::clone(&seen);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                let Ok(Some(mut req)) = server.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                let mut body = String::new();
                let _ = req.as_reader().read_to_string(&mut body);
                let method = req.method().as_str().to_string();
                let headers = req
                    .headers()
                    .iter()
                    .map(|h| (h.field.as_str().to_string(), h.value.as_str().to_string()))
                    .collect();
                let seen_one = Seen {
                    method: method.clone(),
                    headers,
                    body,
                };
                seen_thread.lock().expect("锁").push(seen_one.clone());
                let reply = handler(&seen_one);
                let mut resp =
                    tiny_http::Response::from_string(reply.body).with_status_code(reply.code);
                resp = resp.with_header(
                    tiny_http::Header::from_bytes("Content-Type", reply.content_type.as_bytes())
                        .expect("响应头"),
                );
                for (name, value) in reply.headers {
                    if let Ok(h) = tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes())
                    {
                        resp = resp.with_header(h);
                    }
                }
                let _ = req.respond(resp);
            }
        });
        MockHttp {
            url: format!("http://127.0.0.1:{port}/mcp"),
            seen,
            stop,
            handle: Some(handle),
        }
    }

    fn calls(&self) -> Vec<Seen> {
        self.seen.lock().expect("锁").clone()
    }
}

impl Drop for MockHttp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn body_json(seen: &Seen) -> Value {
    serde_json::from_str(&seen.body).expect("请求体是 JSON")
}

#[test]
fn http_modern_connection_sends_required_headers_sse_and_x_mcp_headers() {
    let server = MockHttp::start(|seen| {
        let body = body_json(seen);
        let id = body.get("id").and_then(Value::as_u64).unwrap_or(0);
        match body.get("method").and_then(Value::as_str).unwrap_or("") {
            "server/discover" => Reply::json(
                200,
                json!({"jsonrpc":"2.0","id":id,"result":{"resultType":"complete","supportedVersions":[MODERN],"capabilities":{"tools":{}},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"mock","version":"1"}}}}).to_string(),
            ),
            "tools/list" => Reply::json(
                200,
                json!({"jsonrpc":"2.0","id":id,"result":{"tools":[
                    {"name":"echo","description":"回显","inputSchema":{"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region"}}}},
                    {"name":"bad","description":"坏标注","inputSchema":{"type":"object","properties":{"x":{"allOf":[{"x-mcp-header":"X"}]}}}}
                ]}}).to_string(),
            ),
            "tools/call" => Reply::sse(format!(
                "event: message\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}}\n\ndata: {{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"hello\"}}]}}}}\n\n"
            )),
            _ => Reply::json(400, "{\"jsonrpc\":\"2.0\",\"id\":0,\"error\":{\"code\":-32601,\"message\":\"no\"}}"),
        }
    });
    let adapter = stdio_adapter(&Arc::new(ScriptedHost::new(vec![])));
    let (mut instance, ops) = adapter
        .start_connection(&launch("bearer", &server.url, "", Some("sk-http-secret")))
        .expect("现代 HTTP 握手");
    let names: Vec<&str> = ops.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["echo"], "标注非法的工具要从清单剔除");
    let calls = server.calls();
    let discover = calls
        .iter()
        .find(|c| c.method == "POST" && c.body.contains("server/discover"))
        .expect("discover");
    assert_eq!(
        discover.header("Accept"),
        Some("application/json, text/event-stream")
    );
    assert_eq!(discover.header("MCP-Protocol-Version"), Some(MODERN));
    assert_eq!(discover.header("Mcp-Method"), Some("server/discover"));
    assert_eq!(
        discover.header("Authorization"),
        Some("Bearer sk-http-secret")
    );
    assert_eq!(
        body_json(discover)["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
        MODERN
    );
    let out = instance
        .call("echo", &json!({"region":"中文"}))
        .expect("HTTP 调用 SSE");
    assert_eq!(out, "hello");
    let calls = server.calls();
    let call = calls
        .iter()
        .find(|c| c.body.contains("tools/call"))
        .expect("tools/call");
    assert_eq!(call.header("Mcp-Name"), Some("echo"));
    let param = call
        .header("Mcp-Param-Region")
        .expect("Mcp-Param-Region 头");
    assert!(
        param.starts_with("=?base64?") && param.ends_with("?="),
        "{}",
        param
    );
    assert_eq!(call.header("MCP-Protocol-Version"), Some(MODERN));
    let call_body = body_json(call);
    assert_eq!(call_body["params"]["arguments"]["region"], "中文");
    assert!(call_body["params"].get("_meta").is_some());
    match instance.take_refreshed_operations() {
        OperationsRefresh::Refreshed(ops) => {
            assert_eq!(ops.len(), 1, "HTTP 主动重列并继续剔除坏标注")
        }
        other => panic!("HTTP 刷新应成功：{:?}", other),
    }
    instance.stop();
}

#[test]
fn http_legacy_connection_falls_back_after_400_and_keeps_session_id() {
    let server = MockHttp::start(|seen| {
        let body = body_json(seen);
        let id = body.get("id").and_then(Value::as_u64).unwrap_or(0);
        let method = body.get("method").and_then(Value::as_str).unwrap_or("");
        match method {
            "server/discover" => Reply::json(
                400,
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}).to_string(),
            ),
            "initialize" => Reply::json(
                200,
                json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2025-11-25","serverInfo":{"name":"legacy"}}}).to_string(),
            )
            .header("MCP-Session-Id", "sess-1"),
            "notifications/initialized" => Reply {
                code: 202,
                content_type: "text/plain",
                headers: Vec::new(),
                body: String::new(),
            },
            "tools/list" => Reply::json(
                200,
                json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"legacy","description":"旧工具"}]}}).to_string(),
            ),
            "tools/call" => Reply::json(
                200,
                json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"from legacy http"}]}}).to_string(),
            ),
            _ => Reply::json(404, "not found"),
        }
    });
    let adapter = stdio_adapter(&Arc::new(ScriptedHost::new(vec![])));
    let (mut instance, ops) = adapter
        .start_connection(&launch("header", &server.url, "", Some("sk-header-secret")))
        .expect("旧版 HTTP 回退");
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].name, "legacy");
    let calls = server.calls();
    let discover = calls
        .iter()
        .find(|c| c.body.contains("server/discover"))
        .expect("discover");
    assert_eq!(discover.header("Mcp-Method"), Some("server/discover"));
    let init = calls
        .iter()
        .find(|c| c.body.contains("\"initialize\""))
        .expect("initialize");
    assert_eq!(body_json(init)["params"]["protocolVersion"], "2025-11-25");
    assert!(
        init.header("MCP-Protocol-Version").is_none(),
        "initialize 不带协议头"
    );
    assert!(init.header("Mcp-Method").is_none(), "旧版不带 Mcp-Method");
    assert_eq!(init.header("X-Api-Key"), Some("sk-header-secret"));
    let inited = calls
        .iter()
        .find(|c| c.body.contains("notifications/initialized"))
        .expect("initialized 通知");
    assert_eq!(inited.header("MCP-Session-Id"), Some("sess-1"));
    assert_eq!(inited.header("MCP-Protocol-Version"), Some("2025-11-25"));
    let list = calls
        .iter()
        .find(|c| c.body.contains("tools/list"))
        .expect("tools/list");
    assert_eq!(list.header("MCP-Session-Id"), Some("sess-1"));
    assert!(
        body_json(list)["params"].get("_meta").is_none(),
        "旧版 tools/list 不带现代 _meta"
    );
    assert_eq!(
        instance.call("legacy", &json!({})).expect("调用"),
        "from legacy http"
    );
    let call = server
        .calls()
        .into_iter()
        .find(|c| c.body.contains("tools/call"))
        .expect("tools/call");
    assert_eq!(call.header("MCP-Session-Id"), Some("sess-1"));
    assert!(call.header("Mcp-Name").is_none(), "旧版不发 Mcp-Name");
    instance.stop();
}

#[test]
fn http_modern_unsupported_version_uses_supported_legacy_version() {
    let server = MockHttp::start(|seen| {
        let body = body_json(seen);
        let id = body.get("id").and_then(Value::as_u64).unwrap_or(0);
        match body.get("method").and_then(Value::as_str).unwrap_or("") {
            "server/discover" => Reply::json(
                400,
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32022,"message":"Unsupported protocol version","data":{"supported":["2024-11-05"],"requested":"2026-07-28"}}}).to_string(),
            ),
            "initialize" => Reply::json(
                200,
                json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2024-11-05"}}).to_string(),
            ),
            "notifications/initialized" => Reply {
                code: 202,
                content_type: "text/plain",
                headers: Vec::new(),
                body: String::new(),
            },
            "tools/list" => Reply::json(200, json!({"jsonrpc":"2.0","id":id,"result":{"tools":[]}}).to_string()),
            _ => Reply::json(404, "not found"),
        }
    });
    let adapter = stdio_adapter(&Arc::new(ScriptedHost::new(vec![])));
    let (mut instance, ops) = adapter
        .start_connection(&launch("none", &server.url, "", None))
        .expect("按 supportedVersions 回退旧版 HTTP");
    assert!(ops.is_empty());
    let init = server
        .calls()
        .into_iter()
        .find(|c| c.body.contains("\"initialize\""))
        .expect("initialize");
    assert_eq!(body_json(&init)["params"]["protocolVersion"], "2024-11-05");
    instance.stop();
}

#[test]
fn http_errors_redact_api_key() {
    let server = MockHttp::start(|_seen| Reply::json(500, "server failure sk-http-secret"));
    let adapter = stdio_adapter(&Arc::new(ScriptedHost::new(vec![])));
    let err = match adapter.start_connection(&launch(
        "bearer",
        &server.url,
        "",
        Some("sk-http-secret"),
    )) {
        Ok(_) => panic!("HTTP 500 要失败"),
        Err(e) => e,
    };
    assert!(
        !err.contains("sk-http-secret"),
        "错误文案不能含密钥：{}",
        err
    );
    assert!(err.contains("***"), "密钥要脱敏：{}", err);
}
