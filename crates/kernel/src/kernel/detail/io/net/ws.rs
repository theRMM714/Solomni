//! 目的：入站回环 WebSocket 服务——隔离的 async 适配器（与出站 LLM 流同例），独占一个回环端口。
//! 管：绑 127.0.0.1、accept、WS 握手、每连接一条独立线程跑 current-thread runtime 把全双工流交 handler、stop 收摊。
//! 不管：消息含义与订阅/终端业务（呈现层 handler）；TLS（回环明文 ws，不加密）；请求级准入（长连接另计）。
//! 联动：呈现层转录中心经 `kernel::api::net` 的 ws 面取；协议由 tokio-tungstenite 做（split 全双工）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

/// 目的：回环 Origin 守卫——防浏览器跨站 WebSocket 劫持：带非回环 Origin 的握手拒 403；无 Origin（非浏览器）放行。
fn origin_guard(req: &Request, resp: Response) -> Result<Response, ErrorResponse> {
    if let Some(origin) = req.headers().get("origin").and_then(|v| v.to_str().ok()) {
        let loopback = origin.starts_with("http://127.0.0.1:")
            || origin.starts_with("http://localhost:")
            || origin.starts_with("http://[::1]:");
        if !loopback {
            let mut r = ErrorResponse::new(Some("跨站 Origin 拒绝".to_string()));
            *r.status_mut() = StatusCode::FORBIDDEN;
            return Err(r);
        }
    }
    Ok(resp)
}

/// 目的：一条已握手的回环 WS 连接（全双工）；呈现层 split 成读写两半驱动业务。
pub type WsStream = WebSocketStream<tokio::net::TcpStream>;

/// 目的：一块已绑好的回环 WS 监听——丢掉即收摊（也可显式 stop，幂等）。
pub struct WsLoopback {
    port: u16,
    stop: Arc<Notify>,
    closed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// 目的：起回环 WS 服务；`port = 0` 由系统分配（随后 `port()` 问真值）。
/// 参数：`on_conn` 收一条已握手连接，返回要在该连接上跑完的 future；每连接独立线程，互不阻塞。
/// 约束：只绑 127.0.0.1；握手失败的连接直接丢弃，不牵动服务。
pub fn serve<F, Fut>(port: u16, purpose: &str, on_conn: F) -> Result<WsLoopback, String>
where
    F: Fn(WsStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let std_listener = std::net::TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("绑不了 127.0.0.1:{port}（{purpose}）：{e}"))?;
    std_listener
        .set_nonblocking(true)
        .map_err(|e| e.to_string())?;
    let port = std_listener.local_addr().map_err(|e| e.to_string())?.port();
    let stop = Arc::new(Notify::new());
    let closed = Arc::new(AtomicBool::new(false));
    let handler = Arc::new(on_conn);
    let stop2 = Arc::clone(&stop);
    let closed2 = Arc::clone(&closed);
    let thread = std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let listener = match TcpListener::from_std(std_listener) {
                Ok(l) => l,
                Err(_) => return,
            };
            loop {
                if closed2.load(Ordering::Relaxed) {
                    break;
                }
                let accepted = tokio::select! {
                    r = listener.accept() => r,
                    _ = stop2.notified() => break,
                };
                let (stream, _peer) = match accepted {
                    Ok(x) => x,
                    Err(_) => continue,
                };
                let handler = Arc::clone(&handler);
                let _ = std::thread::spawn(move || {
                    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    rt.block_on(async move {
                        if let Ok(ws) =
                            tokio_tungstenite::accept_hdr_async(stream, origin_guard).await
                        {
                            handler(ws).await;
                        }
                    });
                });
            }
        });
    });
    Ok(WsLoopback {
        port,
        stop,
        closed,
        thread: Some(thread),
    })
}

impl WsLoopback {
    /// 目的：实际监听端口（port = 0 时只有这里知道真值）。
    pub fn port(&self) -> u16 {
        self.port
    }
    /// 目的：本机访问用的 ws 根地址（不带尾斜杠）。
    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }
    /// 目的：停 accept 循环并等工作线程退出（幂等）；已建连接的 handler 由呈现层自行收尾。
    pub fn stop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        self.stop.notify_waiters();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for WsLoopback {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    /// 目的：真实回环 WS——握手、全双工收发、中文文本、stop 幂等。
    #[test]
    fn a_ws_connection_echoes_full_duplex() {
        let mut server = serve(0, "test", |ws| async move {
            let (mut writer, mut reader) = ws.split();
            while let Some(Ok(msg)) = reader.next().await {
                if msg.is_close() {
                    break;
                }
                if (msg.is_text() || msg.is_binary()) && writer.send(msg).await.is_err() {
                    break;
                }
            }
        })
        .expect("起 WS 服务");
        let port = server.port();
        assert!(port > 0, "0 端口要换成真端口");
        let stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("连上回环");
        let (mut client, _resp) =
            tokio_tungstenite::tungstenite::client(format!("ws://127.0.0.1:{port}/"), stream)
                .expect("客户端握手");
        client.send(Message::text("你好")).expect("发文本");
        let echo = client.read().expect("读回声");
        assert_eq!(echo.into_text().expect("文本"), "你好", "全双工回声");
        let _ = client.close(None);
        server.stop();
        server.stop(); // 幂等
    }

    /// 目的：跨站 Origin 的 WS 握手被拒（防浏览器跨站 WebSocket 劫持）；回环 Origin 放行。
    #[test]
    fn cross_origin_ws_handshake_is_rejected() {
        let mut server = serve(0, "test", |ws| async move {
            let (mut w, mut r) = ws.split();
            while let Some(Ok(m)) = r.next().await {
                if m.is_close() {
                    break;
                }
                let _ = w.send(m).await;
            }
        })
        .expect("起 WS 服务");
        let port = server.port();
        let connect = |origin: &str| {
            let stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("连上");
            let req = tokio_tungstenite::tungstenite::http::Request::builder()
                .uri(format!("ws://127.0.0.1:{port}/"))
                .header("Origin", origin)
                .header("Host", format!("127.0.0.1:{port}"))
                .header("Connection", "Upgrade")
                .header("Upgrade", "websocket")
                .header("Sec-WebSocket-Version", "13")
                .header(
                    "Sec-WebSocket-Key",
                    tokio_tungstenite::tungstenite::handshake::client::generate_key(),
                )
                .body(())
                .expect("请求");
            tokio_tungstenite::tungstenite::client(req, stream)
        };
        assert!(connect("http://evil.com").is_err(), "跨站 Origin 应被拒");
        assert!(
            connect("http://127.0.0.1:3081").is_ok(),
            "回环 Origin 应放行"
        );
        server.stop();
    }
}
