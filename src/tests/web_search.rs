//! 目的：web_search 工具的行为用例——直接起本地 mock HTTP 服务并 spawn Node（不经核心围栏）。
//! 管：成功解析、请求形状（query/count/need_content）、401 错误、缺参数、响应缺 results。
//! 不管：配置表单（上一任务）、真实服务商网络（测试禁止）。
//! 联动：modules/web_search/tools/search.mjs；测试规范见 rules/testing.md。

use super::prelude::*;
use crate::tests::scratch;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn module_dir() -> PathBuf {
    PathBuf::from(ROOT).join("modules").join("web_search")
}

fn tool() -> PathBuf {
    module_dir().join("tools").join("search.mjs")
}

/// 起一个只接一次的 mock HTTP 服务：返回端口与“收到的完整请求”的接收端。
fn mock(status: u16, body: &'static str) -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑本地端口");
    let port = listener.local_addr().expect("本地地址").port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let request = read_request(&mut stream);
        let _ = tx.send(request);
        let resp = format!(
            "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            status,
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.shutdown(Shutdown::Both);
    });
    (port, rx)
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        let Some(head_end) = find(&buf, b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
        let len = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(0);
        while buf.len() < head_end + 4 + len {
            let n = stream.read(&mut tmp).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        break;
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn write_config(dir: &std::path::Path, provider: &str, base_url: &str, limit: u32) {
    let text = json!({
        "version": 1,
        "values": { "provider": provider, "base_url": base_url, "limit": limit }
    });
    std::fs::write(dir.join("config.json"), text.to_string()).expect("写配置");
}

fn run(dir: &std::path::Path, stdin: &str) -> std::process::Output {
    run_with_key(dir, stdin, Some("test-key"))
}

fn run_with_key(dir: &std::path::Path, stdin: &str, key: Option<&str>) -> std::process::Output {
    run_with_env(dir, stdin, "DEEPSEEK_API_KEY", key)
}

fn run_with_env(
    dir: &std::path::Path,
    stdin: &str,
    env: &str,
    key: Option<&str>,
) -> std::process::Output {
    let mut cmd = Command::new("node");
    cmd.arg(tool())
        .current_dir(module_dir())
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match key {
        Some(key) => {
            cmd.env(env, key);
        }
        None => {
            cmd.env_remove(env);
        }
    }
    let mut child = cmd.spawn().expect("起 node（测试需要项目内工具链）");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("写 stdin");
    child.wait_with_output().expect("等 node")
}

fn stdout_json(out: &std::process::Output) -> Value {
    serde_json::from_slice(&out.stdout).expect("stdout 是 JSON")
}

#[test]
fn deepseek_adapter_maps_results_and_sends_expected_body() {
    let body = r#"{"results":[
        {"title":"甲","url":"https://example.com/a","snippet":"摘要甲","summary":"长摘要甲","content":"正文甲","site_name":"示例","rerank_score":2.1},
        {"title":"乙","url":"https://example.com/b","snippet":"摘要乙","summary":"长摘要乙","content":"正文乙"}
    ]}"#;
    let (port, rx) = mock(200, body);
    let dir = scratch("web-search-ok");
    write_config(&dir, "deepseek", &format!("http://127.0.0.1:{}", port), 2);
    let out = run(&dir, r#"{"query":"solomni","limit":2,"content":true}"#);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value = stdout_json(&out);
    assert_eq!(value["provider"], json!("deepseek"));
    assert_eq!(value["results"].as_array().unwrap().len(), 2);
    assert_eq!(value["results"][0]["title"], json!("甲"));
    assert_eq!(value["results"][0]["content"], json!("正文甲"));
    let request = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("mock 收到请求");
    assert!(request.starts_with("POST /v1/tools/search "), "{}", request);
    assert!(request.contains("\"query\":\"solomni\""), "{}", request);
    assert!(request.contains("\"count\":2"), "{}", request);
    assert!(request.contains("\"need_content\":true"), "{}", request);
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer test-key"),
        "{}",
        request
    );
    assert!(!request.contains("正文甲"), "请求体不该带结果正文");
}

#[test]
fn http_error_is_reported_without_leaking_the_key() {
    let (port, rx) = mock(401, r#"{"error":"bad key"}"#);
    let dir = scratch("web-search-401");
    write_config(&dir, "deepseek", &format!("http://127.0.0.1:{}", port), 2);
    let out = run(&dir, r#"{"query":"solomni"}"#);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("HTTP 401"), "{}", err);
    assert!(err.contains("key"), "{}", err);
    assert!(!err.contains("test-key"), "错误里不能出现 key：{}", err);
    let _ = rx.recv_timeout(Duration::from_secs(5));
}

#[test]
fn missing_query_is_a_usage_error() {
    let dir = scratch("web-search-usage");
    write_config(&dir, "deepseek", "http://127.0.0.1:9", 2);
    let out = run(&dir, "{}");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("缺少参数 query"));
}

#[test]
fn response_without_results_is_an_error_not_an_empty_success() {
    let (port, rx) = mock(200, r#"{"ok":true}"#);
    let dir = scratch("web-search-shape");
    write_config(&dir, "deepseek", &format!("http://127.0.0.1:{}", port), 2);
    let out = run(&dir, r#"{"query":"solomni"}"#);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("缺 results"));
    let _ = rx.recv_timeout(Duration::from_secs(5));
}

fn write_custom_config(dir: &std::path::Path, endpoint: &str, limit: u32) {
    let text = json!({
        "version": 1,
        "values": { "provider": "custom", "endpoint": endpoint, "limit": limit }
    });
    std::fs::write(dir.join("config.json"), text.to_string()).expect("写配置");
}

#[test]
fn custom_provider_uses_the_full_endpoint() {
    let body = r#"{"results":[{"title":"甲","url":"https://example.com/a","snippet":"摘要甲"}]}"#;
    let (port, rx) = mock(200, body);
    let dir = scratch("web-search-custom");
    let endpoint = format!("http://127.0.0.1:{}/custom/search", port);
    write_custom_config(&dir, &endpoint, 2);
    let out = run_with_env(
        &dir,
        r#"{"query":"solomni"}"#,
        "WEB_SEARCH_API_KEY",
        Some("test-key"),
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let request = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("mock 收到请求");
    assert!(request.starts_with("POST /custom/search "), "{}", request);
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer test-key"),
        "{}",
        request
    );
}

#[test]
fn full_endpoint_in_base_url_is_rejected_with_a_hint() {
    let dir = scratch("web-search-full-url");
    write_config(
        &dir,
        "deepseek",
        "https://api.deepseek.com/v1/tools/search",
        2,
    );
    let out = run(&dir, r#"{"query":"solomni"}"#);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("base_url 是根地址"), "{}", err);
}

#[test]
fn config_defaults_apply_when_file_is_absent() {
    // 没有 config.json：缺省 provider=deepseek、limit=5；没有 key 时如实报缺，而不是编造结果。
    let dir = scratch("web-search-no-config");
    let out = run_with_key(&dir, r#"{"query":"solomni"}"#, None);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("DEEPSEEK_API_KEY"), "{}", err);
}
