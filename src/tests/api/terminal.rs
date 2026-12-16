//! 目的：托管终端入站面——开/写/取输出/resize/关/列，真实 PTY（默认 shell 按平台）。
//! 管：TerminalOps 的可观察行为；输出通知与裁剪重对齐语义。
//! 不管：PTY 机制本身（内核 pty 测试）、WS 传输（呈现层）。
//! 联动：terminal::api 与 terminal::service；进程台账内核 ProcessBook。

use crate::kernel::detail::procs::ProcessBook;
use crate::units::business::terminal::api::PtySize;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn terminal_opens_writes_reads_resizes_and_closes() {
    let dir = std::env::temp_dir().join(format!("solomni-term-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("临时目录");
    let book = ProcessBook::open(&dir);
    let svc = crate::entry::assembly::terminal(Arc::clone(&book));
    let id = svc
        .open(&dir, PtySize { rows: 24, cols: 80 }, "test")
        .expect("开终端");
    assert!(
        svc.list().iter().any(|t| t.id == id && t.alive),
        "列里有它且活"
    );
    svc.write(&id, b"echo TERM_OK\r\n").expect("写输入");

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut cursor = 0u64;
    let mut acc: Vec<u8> = Vec::new();
    let mut responded = false;
    let seen = loop {
        let chunk = svc
            .wait_output(&id, cursor, Instant::now() + Duration::from_millis(200))
            .expect("取输出");
        acc.extend_from_slice(&chunk.bytes);
        cursor = chunk.head;
        let text = String::from_utf8_lossy(&acc).to_string();
        // ConPTY 启动问光标位置；真终端自动答，测试模拟答 ESC[1;1R。
        if !responded && text.contains("\u{1b}[6n") {
            let _ = svc.write(&id, b"\x1b[1;1R");
            responded = true;
        }
        if text.contains("TERM_OK") {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
    };
    assert!(
        seen,
        "终端应回声 TERM_OK：{}",
        String::from_utf8_lossy(&acc)
    );

    svc.resize(
        &id,
        PtySize {
            rows: 30,
            cols: 100,
        },
    )
    .expect("resize");
    assert!(
        svc.list()
            .iter()
            .any(|t| t.id == id && t.cols == 100 && t.rows == 30),
        "resize 反映到视图"
    );
    // 屏幕模型由 PTY 读取线程异步喂入：输出流先看到 TERM_OK 时，屏幕快照可能还没消费完最后一行。
    let deadline = Instant::now() + Duration::from_secs(5);
    let scr = loop {
        let scr = svc.screen(&id).expect("屏幕快照");
        if scr.lines.iter().any(|l| l.contains("TERM_OK")) || Instant::now() >= deadline {
            break scr;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        scr.lines.iter().any(|l| l.contains("TERM_OK")),
        "VT 屏幕模型应含 TERM_OK：{:?}",
        scr.lines
    );
    svc.close(&id).expect("关");
    assert!(!svc.list().iter().any(|t| t.id == id), "关后出列");
    svc.close_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_terminal_is_reported_not_panicked() {
    let dir = std::env::temp_dir().join(format!("solomni-term-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("临时目录");
    let svc = crate::entry::assembly::terminal(ProcessBook::open(&dir));
    assert!(svc.write("nope", b"x").is_err(), "未知终端如实报错");
    assert!(
        svc.wait_output("nope", 0, Instant::now() + Duration::from_millis(50))
            .is_err()
    );
    assert!(svc.close("nope").is_ok(), "关未知终端幂等");
    assert!(svc.list().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
