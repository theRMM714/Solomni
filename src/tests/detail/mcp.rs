//! 目的：MCP stdio 适配器的契约用例——握手、翻页发现、调用、错误与通知处理。
//! 管：initialize → notifications/initialized → tools/list（翻页）→ tools/call；应答按 id 配对；isError 与 error 如实报错。
//! 不管：进程与围栏机制（在 kernel 的 ServiceHost 实现里）；真实服务的端到端另有用例。
//! 联动：适配器见 src/units/business/residents/detail/mcp.rs；替身见 src/tests/doubles/。

use crate::kernel::ports::ServiceHost;
use crate::tests::doubles::{RecordingLog, ScriptedHost};
use crate::units::business::residents::detail::McpAdapter;
use crate::units::business::residents::ports::{LaunchSpec, OperationsRefresh, ServiceAdapter};
use serde_json::json;
use std::sync::Arc;

/// 一次拉起服务的声明事实（命令与围栏在真实运行时由 service 派生）。
fn launch() -> LaunchSpec {
    LaunchSpec {
        module: "m1".to_string(),
        name: "svc".to_string(),
        command: "python server.py".to_string(),
        cwd: std::path::PathBuf::from("."),
        options: Default::default(),
        env: vec![("TOKEN".to_string(), "s3cr3t".to_string())],
        path: None,
        fence: crate::units::business::sandbox::api::plan_standalone(
            std::path::Path::new("."),
            None,
            None,
        ),
        policy: crate::kernel::api::fence::FenceRunPolicy::default(),
    }
}

/// 握手 → 初始化通知 → 翻页发现工具 → 调用（含通知跳过与 isError）。
#[test]
fn mcp_handshake_lists_tools_calls_and_reports_errors() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"demo"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/message","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"回显","inputSchema":{"type":"object","properties":{"x":{"type":"integer"}},"required":["x"]}}],"nextCursor":"c1"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"add","description":"相加","inputSchema":{"type":"object"}}]}}"#,
        r#"{"jsonrpc":"2.0","id":4,"result":{"content":[{"type":"text","text":"echo hi"}],"isError":false}}"#,
        r#"{"jsonrpc":"2.0","id":5,"result":{"content":[{"type":"text","text":"坏了"}],"isError":true}}"#,
    ]));
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let (mut instance, faces) = adapter.start(&launch()).expect("握手并发现工具");
    let names: Vec<&str> = faces.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["echo", "add"], "游标翻页要收全工具");
    assert_eq!(
        faces[0]
            .parameters
            .as_ref()
            .and_then(|s| s.get("required"))
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1),
        "inputSchema 要原样收进参数契约：{:?}",
        faces[0].parameters
    );
    let sent = host.sent.lock().expect("锁").clone();
    assert!(sent[0].contains("\"initialize\""), "先握手：{}", sent[0]);
    assert!(
        sent.iter().any(|s| s.contains("notifications/initialized")),
        "要发 initialized 通知"
    );
    assert!(
        sent.iter().any(|s| s.contains("\"cursor\":\"c1\"")),
        "翻页要带上游标"
    );

    let out = instance.call("echo", &json!({ "x": 1 })).expect("调用");
    assert_eq!(out, "echo hi");
    let call = host
        .sent
        .lock()
        .expect("锁")
        .iter()
        .find(|s| s.contains("tools/call"))
        .cloned()
        .expect("要有 tools/call");
    assert!(call.contains("\"name\":\"echo\""), "{}", call);

    let err = instance.call("add", &json!({})).unwrap_err();
    assert!(err.contains("坏了"), "isError 要如实报错：{}", err);

    instance.stop();
    assert!(
        host.sent.lock().expect("锁").iter().any(|s| s == "<kill>"),
        "停止要关会话"
    );
}

/// 真实端到端：`ServiceProcesses`（守门进程 + 长驻 stdio）拉起一个真的 MCP 服务，握手、发现、调用。
/// 约束：需要已构建的产品可执行文件与 python；缺一即如实跳过。Windows 的容器预授权已接入长驻会话，
///   但 Windows 的长驻围栏由 `tests/windows/` 的真机用例验证，本用例只在 unix 上跑。
#[cfg(unix)]
#[test]
fn mcp_adapter_talks_to_a_real_stdio_server() {
    use crate::kernel::detail::ServiceProcesses;
    use crate::tests::doubles::{built_exe, python};

    let (Some(exe), Some(py)) = (built_exe(), python()) else {
        eprintln!("[mcp] 缺少已构建的可执行文件或 python，跳过真实 stdio 端到端");
        return;
    };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = crate::tests::scratch("mcp-book");
    let book = crate::kernel::detail::procs::ProcessBook::open(&dir);
    let adapter = McpAdapter::new(
        Arc::new(ServiceProcesses::new(
            exe,
            std::path::PathBuf::new(),
            dir,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            Arc::clone(&book),
        )) as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let mut spec = launch();
    spec.command = format!("{} tests/fixtures/mcp_echo.py", py);
    spec.fence = crate::units::business::sandbox::api::plan_standalone(&root, None, None);

    let (mut instance, faces) = adapter.start(&spec).expect("真实服务要握手成功");
    assert!(
        faces.iter().any(|o| o.name == "echo"),
        "要发现 echo：{:?}",
        faces.iter().map(|o| o.name.clone()).collect::<Vec<_>>()
    );
    assert!(
        faces.iter().all(|o| o.parameters.is_some()),
        "真实服务的 inputSchema 要原样收下：{:?}",
        faces
            .iter()
            .map(|o| o.parameters.clone())
            .collect::<Vec<_>>()
    );
    let out = instance.call("echo", &json!({ "ping": 1 })).expect("调用");
    assert!(out.contains("ping"), "回显应含参数：{}", out);
    let listed = book.list();
    assert_eq!(listed.len(), 1, "守门进程起时进账：{:?}", listed);
    assert_eq!(listed[0].purpose, "resident", "用途要标成常驻服务");
    assert_eq!(
        listed[0].guard_note, None,
        "unix 由内核信号兜，不该报没挂上"
    );
    instance.stop();
    assert!(book.list().is_empty(), "收掉时要注销账上那条");
}

/// 服务报告 tools/list_changed：下一次调用前刷新操作清单，并交回新清单（说明与参数变化原样收下；没有变化 = NoChange）。
#[test]
fn mcp_refreshes_operations_on_list_changed() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"旧说明","inputSchema":{"type":"object","properties":{"x":{"type":"integer"}}}}]}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"ok"}]}}"#,
        r#"{"jsonrpc":"2.0","id":4,"result":{"tools":[{"name":"echo","description":"新说明","inputSchema":{"type":"object","properties":{"y":{"type":"string"}},"required":["y"]}},{"name":"add"}]}}"#,
    ]));
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let (mut instance, faces) = adapter.start(&launch()).expect("握手");
    assert_eq!(faces.len(), 1);

    let out = instance.call("echo", &json!({})).expect("调用");
    assert_eq!(out, "ok");
    let refreshed = match instance.take_refreshed_operations() {
        OperationsRefresh::Refreshed(ops) => ops,
        other => panic!("list_changed 后要交回新清单：{:?}", other),
    };
    let names: Vec<&str> = refreshed.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["echo", "add"]);
    assert_eq!(refreshed[0].description, "新说明", "说明变化要随新清单交回");
    assert_eq!(
        refreshed[0]
            .parameters
            .as_ref()
            .and_then(|s| s.get("required"))
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1),
        "参数契约变化要原样收下：{:?}",
        refreshed[0].parameters
    );
    assert_eq!(
        instance.take_refreshed_operations(),
        OperationsRefresh::NoChange,
        "没有新变化就不该再交一次"
    );
}

/// 刷新失败不能当成“没有变化”：如实报 Failed，并在成功前保持可重试；重试成功交回新清单。
#[test]
fn mcp_reports_refresh_failure_and_retries() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"旧说明"}]}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"ok"}]}}"#,
        r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"临时故障"}}"#,
        r#"{"jsonrpc":"2.0","id":5,"result":{"tools":[{"name":"echo","description":"恢复后的说明","inputSchema":{"type":"object","properties":{"z":{"type":"boolean"}}}}]}}"#,
    ]));
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let (mut instance, faces) = adapter.start(&launch()).expect("握手");
    assert_eq!(faces.len(), 1);
    let out = instance.call("echo", &json!({})).expect("调用");
    assert_eq!(out, "ok");
    match instance.take_refreshed_operations() {
        OperationsRefresh::Failed(why) => assert!(why.contains("临时故障"), "{}", why),
        other => panic!("刷新失败要如实报 Failed：{:?}", other),
    }
    let refreshed = match instance.take_refreshed_operations() {
        OperationsRefresh::Refreshed(ops) => ops,
        other => panic!("失败后保留标志，下一次要重试并成功：{:?}", other),
    };
    assert_eq!(refreshed[0].description, "恢复后的说明");
    assert_eq!(
        refreshed[0]
            .parameters
            .as_ref()
            .and_then(|s| s.get("properties"))
            .and_then(|p| p.get("z"))
            .and_then(|z| z.get("type"))
            .and_then(|t| t.as_str()),
        Some("boolean"),
        "恢复后的参数契约要收下：{:?}",
        refreshed[0].parameters
    );
    assert_eq!(
        instance.take_refreshed_operations(),
        OperationsRefresh::NoChange
    );
}

/// 服务回选的协议版本：采用它（记进运行日志），握手照常成功。
#[test]
fn mcp_adopts_the_server_protocol_version() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","serverInfo":{"name":"demo"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[]}}"#,
    ]));
    let log = Arc::new(RecordingLog::new());
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        log.clone(),
    );
    let (mut instance, faces) = adapter.start(&launch()).expect("版本不同也要继续");
    assert!(faces.is_empty());
    assert!(log.has("2025-06-18"), "服务回选的版本要如实记进日志");
    instance.stop();
}

/// tools/call 的非文本 content 如实标注（不静默丢），structuredContent 也带上。
#[test]
fn mcp_reports_non_text_content_honestly() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"pic","inputSchema":{"type":"object"}}]}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"image","mimeType":"image/png","data":"AAAA"},{"type":"text","text":"说明"}],"structuredContent":{"ok":true}}}"#,
    ]));
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let (mut instance, _) = adapter.start(&launch()).expect("握手");
    let out = instance.call("pic", &json!({})).expect("调用");
    assert!(out.contains("[image image/png 4 字节 base64]"), "{}", out);
    assert!(out.contains("说明"), "{}", out);
    assert!(out.contains("[structuredContent] {\"ok\":true}"), "{}", out);
    instance.stop();
}

/// 服务回 JSON-RPC error：如实报错并带上服务给的消息。
#[test]
fn mcp_error_response_is_reported() {
    let host = Arc::new(ScriptedHost::new(vec![
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"没有这个方法"}}"#,
    ]));
    let adapter = McpAdapter::new(
        host.clone() as Arc<dyn ServiceHost + Send + Sync>,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let err = match adapter.start(&launch()) {
        Ok(_) => panic!("服务回 error 时不该当成成功"),
        Err(e) => e,
    };
    assert!(
        err.contains("initialize") && err.contains("没有这个方法"),
        "{}",
        err
    );
}
