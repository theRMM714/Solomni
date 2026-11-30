//! 目的：入站回环 HTTP 服务——只绑 127.0.0.1，请求体有界，停服务时能把线程收回来。
//! 管：绑端口（含 0 = 让系统给一个）、每请求一线程、按上限读 UTF-8 body、回包、`stop` 与 Drop 的幂等收场。
//! 不管：路由、状态码的含义与业务语义（都在 handler 里）；长轮询等多久（handler 自己决定）；坏 body（超限或不是 UTF-8）由这里直接回 400 纯文本，handler 见不到它——别在这里加产品自己的错误信封。
//! 联动：呈现层的转录中心（`src/presentation/web.rs`）与虚拟机的首启种子服务（`src/units/business/vm/detail/`）都经这里开户。

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::kernel::detail::io::admit;

/// 目的：一次入站请求；body 已经按上限解码成 UTF-8（坏的在机制里就被挡掉了）。
pub struct Call {
    /// 目的：请求方法（原样大写形式）。
    pub method: String,
    /// 目的：请求路径（含 query，未解码）。
    pub path: String,
    /// 目的：请求体文本（已按上限校验过 UTF-8）。
    pub body: String,
}

/// 目的：一次应答——状态码、任意条头、UTF-8 body。
pub struct Answer {
    /// 目的：HTTP 状态码。
    pub code: u16,
    /// 目的：响应头（名与值都按原样写出）。
    pub headers: Vec<(String, String)>,
    /// 目的：响应体文本。
    pub body: String,
}

impl Answer {
    /// 目的：只要状态码与 body 的常见形状（不带自定义头）。
    pub fn new(code: u16, body: impl Into<String>) -> Answer {
        Answer {
            code,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// 目的：加一条响应头（同名多条按调用顺序追加）。
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Answer {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// 处理一次请求：可以阻塞（长轮询就靠这个），机制给每个请求一线程。
type Handler = dyn Fn(Call) -> Answer + Send + Sync;

/// 目的：本进程内一条端口用途登记；`id` 让迟到的 Drop 不会误删后来者的登记。
struct PortUse {
    purpose: String,
    id: u64,
}

/// 目的：本进程已占的回环端口——重复绑定时能点名是谁占着，不靠 OS 的笼统报错。
static PORTS: OnceLock<Mutex<BTreeMap<u16, PortUse>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// 目的：一块已经绑好的回环监听——丢掉它就收摊（也可以显式 `stop`）。
pub struct Loopback {
    server: Arc<tiny_http::Server>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    port: u16,
    id: u64,
}

/// 目的：绑 `127.0.0.1:<port>` 起服务；`port = 0` 时由系统分配（随后用 `port()` 问）。
/// 参数：`max_body` = 请求体上限（字节，含）；`purpose` = 这条服务的用途（端口登记与准入 owner）；
///   超限与非法 UTF-8 都在这里挡成 400。
pub fn serve<F>(port: u16, max_body: usize, purpose: &str, handler: F) -> Result<Loopback, String>
where
    F: Fn(Call) -> Answer + Send + Sync + 'static,
{
    serve_with(port, max_body, purpose, admit::global(), handler)
}

/// 目的：`serve` 的实现体；准入实例可注入，测试据此验证 503 而不动全局配额。
fn serve_with<F>(
    port: u16,
    max_body: usize,
    purpose: &str,
    admission: &'static admit::Admission,
    handler: F,
) -> Result<Loopback, String>
where
    F: Fn(Call) -> Answer + Send + Sync + 'static,
{
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let ephemeral = port == 0;
    // 显式端口先登记再绑：同一进程里两个用途抢一个端口时，错误能点名先占者。
    if !ephemeral {
        reserve(port, purpose, id)?;
    }
    let addr = format!("127.0.0.1:{}", port);
    let server = match tiny_http::Server::http(addr.as_str()) {
        Ok(server) => Arc::new(server),
        Err(e) => {
            if !ephemeral {
                release(port, id);
            }
            return Err(format!("绑不了 {}：{}", addr, e));
        }
    };
    let port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .ok_or_else(|| "入站服务没有 TCP 端口".to_string())?;
    if ephemeral && let Err(why) = reserve(port, purpose, id) {
        return Err(why);
    }
    let flag = Arc::new(AtomicBool::new(false));
    let worker = Arc::clone(&server);
    let check = Arc::clone(&flag);
    let handler = Arc::new(handler);
    let purpose = purpose.to_string();
    let thread = std::thread::spawn(move || {
        while !check.load(Ordering::Relaxed) {
            match worker.recv_timeout(Duration::from_millis(200)) {
                Ok(Some(request)) => {
                    // 一线一请求：长轮询绝不阻塞别的请求（转录中心是多端并用的）。
                    let handler = Arc::clone(&handler);
                    let purpose = purpose.clone();
                    std::thread::spawn(move || {
                        let _guard = match admission.try_loopback(&purpose) {
                            Ok(guard) => guard,
                            Err(e) => {
                                send(
                                    request,
                                    Answer::new(503, e.to_string())
                                        .header("Content-Type", "text/plain; charset=utf-8"),
                                );
                                return;
                            }
                        };
                        answer(request, max_body, handler.as_ref());
                    });
                }
                Ok(None) => {}
                // unblock() 之后 recv 以 Err 收场：往外走，别在这儿空转。
                Err(_) => break,
            }
        }
    });
    Ok(Loopback {
        server,
        stop: flag,
        thread: Some(thread),
        port,
        id,
    })
}

/// 目的：登记一条端口用途；同端口已有用途时点名先占者。
fn reserve(port: u16, purpose: &str, id: u64) -> Result<(), String> {
    let mut map = PORTS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(use_) = map.get(&port) {
        return Err(format!(
            "回环端口 {} 已被「{}」占用（不能给「{}」用）",
            port, use_.purpose, purpose
        ));
    }
    map.insert(
        port,
        PortUse {
            purpose: purpose.to_string(),
            id,
        },
    );
    Ok(())
}

/// 目的：注销一条端口用途；只删自己那一条（迟到的 Drop 不误删后来者）。
fn release(port: u16, id: u64) {
    let mut map = PORTS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if map.get(&port).is_some_and(|use_| use_.id == id) {
        map.remove(&port);
    }
}

impl Loopback {
    /// 目的：实际监听端口（`port = 0` 时只有这里能知道真值）。
    pub fn port(&self) -> u16 {
        self.port
    }

    /// 目的：本机访问用的根地址（不带尾斜杠）。
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// 目的：停服务并等工作线程退出（幂等：反复调不会重复 join）。
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        release(self.port, self.id);
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 目的：把一次请求变成一次应答；读不出合法 body 就直接回 400，不交给业务。
fn answer(mut request: tiny_http::Request, max_body: usize, handler: &Handler) {
    let method = request.method().to_string();
    let path = request.url().to_string();
    let mut body = String::new();
    // 多读一个字节就分得清「刚好满」与「超了」：超限的请求不必整个读进内存。
    let read = request
        .as_reader()
        .take(max_body as u64 + 1)
        .read_to_string(&mut body);
    let reply = match read {
        Ok(_) if body.len() <= max_body => handler(Call { method, path, body }),
        _ => Answer::new(400, "请求体过大或不是 UTF-8")
            .header("Content-Type", "text/plain; charset=utf-8"),
    };
    send(request, reply);
}

/// 目的：把一份应答写回去（头按原样，写失败只是对端断了，不牵动服务）。
fn send(request: tiny_http::Request, answer: Answer) {
    let mut response = tiny_http::Response::from_string(answer.body).with_status_code(answer.code);
    for (name, value) in answer.headers {
        if let Ok(h) = tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()) {
            response = response.with_header(h);
        }
    }
    let _ = request.respond(response);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Duration;

    /// 目的：手写一条请求并读完整个响应（带 Connection: close，读到 EOF 为止）。
    fn round_trip(port: u16, raw: &str) -> String {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("连上回环服务");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("设超时");
        stream.write_all(raw.as_bytes()).expect("写请求");
        let mut out = String::new();
        stream.read_to_string(&mut out).expect("读响应");
        out
    }

    #[test]
    fn a_loopback_serves_with_its_own_port_and_stops() {
        let mut server = serve(0, 1024, "test", |call| {
            Answer::new(200, format!("{} {}", call.method, call.path))
        })
        .expect("起服务");
        assert!(server.port() > 0, "0 端口要换成真端口");
        assert_eq!(server.url(), format!("http://127.0.0.1:{}", server.port()));
        let response = round_trip(
            server.port(),
            "GET /ping HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        );
        assert!(
            response.contains("GET /ping") && response.contains("200"),
            "{}",
            response
        );
        server.stop();
        server.stop(); // 幂等
    }

    #[test]
    fn an_oversized_body_is_refused_before_the_handler() {
        let server =
            serve(0, 4, "test", |_| Answer::new(200, "handler 不该被调到")).expect("起服务");
        let response = round_trip(
            server.port(),
            "POST /up HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 9\r\n\r\n123456789",
        );
        assert!(response.contains("400"), "{}", response);
        assert!(response.contains("请求体过大"), "{}", response);
    }

    /// 目的：回环同时在飞请求到上限时直接 503（不排队），handler 见不到这次请求。
    #[test]
    fn a_loopback_request_is_refused_with_503_at_the_limit() {
        use crate::kernel::detail::io::admit;
        let admission: &'static admit::Admission =
            Box::leak(Box::new(admit::Admission::new(admit::Limits {
                loopback: 1,
                ..admit::Limits::default()
            })));
        let _held = admission.try_loopback("other").expect("占住唯一名额");
        let server = serve_with(0, 1024, "test", admission, |_| {
            Answer::new(200, "handler 不该被调到")
        })
        .expect("起服务");
        let response = round_trip(
            server.port(),
            "GET /ping HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        );
        assert!(response.contains("503"), "{}", response);
        assert!(response.contains("请求过多"), "{}", response);
        assert!(!response.contains("handler 不该被调到"), "{}", response);
    }

    /// 目的：同一端口再绑时错误点名先占的用途，而不是只报 OS 的「地址被占用」。
    #[test]
    fn a_port_in_use_names_the_owner_purpose() {
        let first = serve(0, 1024, "web", |_| Answer::new(200, "ok")).expect("起服务");
        let err = match serve(first.port(), 1024, "cloud-init", |_| Answer::new(200, "ok")) {
            Ok(_) => panic!("同端口不能再绑"),
            Err(e) => e,
        };
        assert!(err.contains("web"), "点名先占者：{err}");
        assert!(err.contains("cloud-init"), "点名后到者：{err}");
    }
}
