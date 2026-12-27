//! 目的：转录中心的 WebSocket 呈现 handler——一条连接多路复用事件推送与托管终端 I/O。
//! 管：split 全双工、出站通道、事件推送任务、终端开/写/resize/关/订阅与输出推送、断线收掉本连接开的终端。
//! 不管：WS 协议与监听（内核 serve_ws）、事件台/终端业务（Faces 入站面）、路由目录（HTTP 侧）。
//! 联动：web.rs serve 起内核 WS 服务时把本 handler 交它；事实经 faces.events / faces.terminal。

use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};

use crate::kernel::api::net::{WsMessage, WsStream};
use crate::kernel::api::process::PtySize;
use crate::presentation::faces::Faces;

/// 目的：长轮询等待上限（与事件台 HTTP 侧同一口径）——有新事实立即回，否则到点再问。
const WAIT: Duration = Duration::from_secs(20);

fn text(v: Value) -> WsMessage {
    WsMessage::text(v.to_string())
}

fn err(msg: impl Into<String>) -> WsMessage {
    text(json!({ "type": "error", "message": msg.into() }))
}

/// 目的：一条 WS 连接的生命周期——先送进程代次 hello，收 subscribe 后推事件，再分发终端消息。
pub async fn handle(ws: WsStream, faces: Faces, boot_id: String) {
    let (mut writer, mut reader) = ws.split();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<WsMessage>();

    // 写半：唯一出口，避免多任务争写。
    let writer_handle = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if writer.send(msg).await.is_err() {
                break;
            }
        }
    });

    // 握手先告诉客户端服务端代次与当前水位；客户端决定续传还是重新同步后再订阅。
    let (_, head, oldest) = faces.events.snapshot(None, u64::MAX);
    let _ = tx.send(text(json!({
        "type": "hello",
        "boot_id": boot_id,
        "head": head,
        "oldest": oldest,
    })));

    let mut event_handle: Option<tokio::task::JoinHandle<()>> = None;
    let mut opened: Vec<String> = Vec::new();
    while let Some(Ok(msg)) = reader.next().await {
        if msg.is_close() {
            break;
        }
        let Ok(txt) = msg.to_text() else { continue };
        let Ok(v) = serde_json::from_str::<Value>(txt) else {
            continue;
        };
        let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let id = v
            .get("id")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        match kind {
            "subscribe" => {
                if event_handle.is_some() {
                    continue;
                }
                let mut since = v.get("since").and_then(|s| s.as_u64()).unwrap_or(0);
                let ev_faces = faces.clone();
                let ev_tx = tx.clone();
                event_handle = Some(tokio::spawn(async move {
                    loop {
                        let f = ev_faces.clone();
                        let snap = tokio::task::spawn_blocking(move || {
                            f.events.wait_snapshot(None, since, Instant::now() + WAIT)
                        })
                        .await;
                        let Ok((lines, head, oldest)) = snap else {
                            break;
                        };
                        if lines.is_empty() {
                            if ev_tx.is_closed() {
                                break;
                            }
                            continue;
                        }
                        let arr: Vec<Value> = lines.iter()
                            .map(|l| json!({ "seq": l.seq, "sid": l.sid, "events": super::ev_json(&l.events) }))
                            .collect();
                        if ev_tx
                            .send(text(json!({ "type": "events", "lines": arr, "head": head, "oldest": oldest })))
                            .is_err()
                        {
                            break;
                        }
                        since = head;
                    }
                }));
            }
            "term_open" => {
                let workspace = v
                    .get("workspace")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string();
                let owner = v
                    .get("owner")
                    .and_then(|o| o.as_str())
                    .unwrap_or("")
                    .to_string();
                let size = PtySize {
                    cols: v.get("cols").and_then(|c| c.as_u64()).unwrap_or(80) as u16,
                    rows: v.get("rows").and_then(|r| r.as_u64()).unwrap_or(24) as u16,
                };
                // 默认目录由后端按工作区解析（外部根或产品内 work/），不信任前端传路径。
                let cwd = faces
                    .session_ops
                    .workspace_shared_root(&workspace)
                    .unwrap_or_else(|_| std::path::PathBuf::from("."));
                match faces.terminal.open(&cwd, size, &owner) {
                    Ok(new_id) => {
                        opened.push(new_id.clone());
                        let _ = tx.send(text(json!({ "type": "term_opened", "id": new_id, "cwd": crate::kernel::api::path::slash(&cwd) })));
                    }
                    Err(e) => {
                        let _ = tx.send(err(e));
                    }
                }
            }
            "term_input" => {
                let data = v.get("data").and_then(|d| d.as_str()).unwrap_or("");
                match STANDARD.decode(data) {
                    Ok(bytes) => {
                        if let Err(e) = faces.terminal.write(&id, &bytes) {
                            let _ = tx.send(err(e));
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(err(format!("输入不是 base64：{e}")));
                    }
                }
            }
            "term_resize" => {
                let size = PtySize {
                    cols: v.get("cols").and_then(|c| c.as_u64()).unwrap_or(80) as u16,
                    rows: v.get("rows").and_then(|r| r.as_u64()).unwrap_or(24) as u16,
                };
                if let Err(e) = faces.terminal.resize(&id, size) {
                    let _ = tx.send(err(e));
                }
            }
            "term_close" => {
                let _ = faces.terminal.close(&id);
            }
            "term_screen" => match faces.terminal.screen(&id) {
                Ok(s) => {
                    let _ = tx.send(text(json!({ "type": "term_screen", "id": id, "lines": s.lines, "cursor": [s.cursor.0, s.cursor.1], "cols": s.cols, "rows": s.rows })));
                }
                Err(e) => {
                    let _ = tx.send(err(e));
                }
            },
            "term_list" => {
                let arr: Vec<Value> = faces
                    .terminal
                    .list()
                    .iter()
                    .map(|t| {
                        json!({
                            "id": t.id, "cwd": t.cwd, "owner": t.owner, "pid": t.pid,
                            "alive": t.alive, "cols": t.cols, "rows": t.rows,
                        })
                    })
                    .collect();
                let _ = tx.send(text(json!({ "type": "term_list", "terminals": arr })));
            }
            "term_subscribe" => {
                let since = v.get("since").and_then(|s| s.as_u64()).unwrap_or(0);
                let f = faces.clone();
                let otx = tx.clone();
                tokio::spawn(async move {
                    let mut cursor = since;
                    loop {
                        let f2 = f.clone();
                        let id2 = id.clone();
                        let r = tokio::task::spawn_blocking(move || {
                            f2.terminal.wait_output(&id2, cursor, Instant::now() + WAIT)
                        })
                        .await;
                        let Ok(Ok(chunk)) = r else { break };
                        if chunk.head > cursor || chunk.eof || chunk.oldest > cursor {
                            let payload = json!({
                                "type": "term_output", "id": id, "data": STANDARD.encode(&chunk.bytes),
                                "head": chunk.head, "oldest": chunk.oldest, "eof": chunk.eof,
                            });
                            if otx.send(text(payload)).is_err() {
                                break;
                            }
                            cursor = chunk.head;
                        }
                        if chunk.eof {
                            break;
                        }
                    }
                });
            }
            _ => {}
        }
    }

    // 断线：停推送任务，收掉本连接开的终端（终端是运行期态，连接没了就收）。
    if let Some(handle) = event_handle.take() {
        handle.abort();
    }
    writer_handle.abort();
    for id in opened {
        let _ = faces.terminal.close(&id);
    }
}
