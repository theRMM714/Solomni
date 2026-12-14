//! 目的：托管终端的实现——PTY 会话表、输出环形缓冲与读线程、开/写/resize/关/列/取输出。
//! 管：终端生命周期（开起读线程、关杀进程销账）、输出缓冲与通知、按 id 定位。
//! 不管：PTY 机制（内核 open_pty）、shell 选择（domain/shell）、VT 屏幕模型（emulator）、路由/WS（呈现层）。
//! 联动：组合根用 ProcessBook 造一份注入 Faces.terminal；呈现层经 TerminalOps 调用。

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use crate::kernel::api::process::ProcessBook;
use crate::kernel::api::process::{Pty, PtySize, open_pty};
use crate::units::business::terminal::api::{OutputChunk, TerminalInfo, TerminalOps};
use crate::units::business::terminal::domain::shell;
use crate::units::business::terminal::emulator::{Emulator, Screen};

/// 目的：输出缓冲上限（字节）——本机交互足够，防无界增长；裁掉的最老序号给调用方重对齐。
const OUT_MAX: usize = 1 << 20;

struct Buf {
    bytes: Vec<u8>,
    base: u64,
    head: u64,
    eof: bool,
}

/// 目的：一个终端的输出环形缓冲 + 通知（字节序号 = 累计偏移，与事件台同一套裁剪/重对齐语义）。
struct OutputBuffer {
    inner: Mutex<Buf>,
    wake: Condvar,
}

impl OutputBuffer {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Buf {
                bytes: Vec::new(),
                base: 0,
                head: 0,
                eof: false,
            }),
            wake: Condvar::new(),
        }
    }
    fn append(&self, chunk: &[u8]) {
        let mut b = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        b.bytes.extend_from_slice(chunk);
        b.head += chunk.len() as u64;
        if b.bytes.len() > OUT_MAX {
            let drop = b.bytes.len() - OUT_MAX;
            b.bytes.drain(..drop);
            b.base += drop as u64;
        }
        self.wake.notify_all();
    }
    fn mark_eof(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).eof = true;
        self.wake.notify_all();
    }
    fn snapshot(b: &Buf, since: u64) -> OutputChunk {
        let bytes = if since < b.base {
            Vec::new()
        } else {
            b.bytes[(since - b.base) as usize..].to_vec()
        };
        OutputChunk {
            bytes,
            head: b.head,
            oldest: b.base,
            eof: b.eof,
        }
    }
    fn wait(&self, since: u64, deadline: Instant) -> OutputChunk {
        let mut b = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if b.head > since || b.eof || Instant::now() >= deadline {
                return Self::snapshot(&b, since);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let (g, _) = self
                .wake
                .wait_timeout(b, left)
                .unwrap_or_else(|e| e.into_inner());
            b = g;
        }
    }
}

/// 目的：一个托管终端——PTY、输出缓冲、身份与尺寸、存活位。
struct Terminal {
    pty: Mutex<Pty>,
    out: OutputBuffer,
    cwd: String,
    owner: String,
    size: Mutex<PtySize>,
    alive: AtomicBool,
    emu: Mutex<Emulator>,
}

/// 目的：托管终端管理器——组合根造一份（持进程台账），呈现层经 TerminalOps 用。
pub struct TerminalService {
    book: Arc<ProcessBook>,
    inner: Mutex<HashMap<String, Arc<Terminal>>>,
    next_id: AtomicU64,
}

impl TerminalService {
    /// 目的：造一个空管理器（台账用于 PTY 入账）。
    pub fn new(book: Arc<ProcessBook>) -> Self {
        Self {
            book,
            inner: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }
    fn get(&self, id: &str) -> Result<Arc<Terminal>, String> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .ok_or_else(|| format!("没有这个终端：{id}"))
    }
}

impl TerminalOps for TerminalService {
    fn open(&self, cwd: &std::path::Path, size: PtySize, owner: &str) -> Result<String, String> {
        let (program, args) = shell::default_shell();
        let pty = open_pty(&program, &args, cwd, size, Arc::clone(&self.book), owner)?;
        let mut reader = pty.take_reader()?;
        let id = format!("term-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let term = Arc::new(Terminal {
            pty: Mutex::new(pty),
            out: OutputBuffer::new(),
            cwd: crate::kernel::domain::path::slash(cwd),
            owner: owner.to_string(),
            size: Mutex::new(size),
            alive: AtomicBool::new(true),
            emu: Mutex::new(Emulator::new(size.rows, size.cols)),
        });
        // 读线程：常驻抽干 master 输出进缓冲并通知；EOF/错即标死。
        let t = Arc::clone(&term);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => {
                        t.alive.store(false, Ordering::Relaxed);
                        t.out.mark_eof();
                        break;
                    }
                    Ok(n) => {
                        t.out.append(&chunk[..n]);
                        t.emu
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .feed(&chunk[..n]);
                    }
                }
            }
        });
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), term);
        Ok(id)
    }
    fn write(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        self.get(id)?
            .pty
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .write(bytes)
    }
    fn resize(&self, id: &str, size: PtySize) -> Result<(), String> {
        let t = self.get(id)?;
        t.pty
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resize(size)?;
        t.emu
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resize(size.rows, size.cols);
        *t.size.lock().unwrap_or_else(|e| e.into_inner()) = size;
        Ok(())
    }
    fn close(&self, id: &str) -> Result<(), String> {
        let t = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        if let Some(t) = t {
            t.alive.store(false, Ordering::Relaxed);
            let _ = t.pty.lock().unwrap_or_else(|e| e.into_inner()).kill();
            t.out.mark_eof();
        }
        Ok(())
    }
    fn list(&self) -> Vec<TerminalInfo> {
        let map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<TerminalInfo> = map
            .iter()
            .map(|(id, t)| {
                let size = *t.size.lock().unwrap_or_else(|e| e.into_inner());
                TerminalInfo {
                    id: id.clone(),
                    cwd: t.cwd.clone(),
                    owner: t.owner.clone(),
                    pid: t.pty.lock().unwrap_or_else(|e| e.into_inner()).pid(),
                    alive: t.alive.load(Ordering::Relaxed),
                    cols: size.cols,
                    rows: size.rows,
                }
            })
            .collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }
    fn wait_output(&self, id: &str, since: u64, deadline: Instant) -> Result<OutputChunk, String> {
        Ok(self.get(id)?.out.wait(since, deadline))
    }
    fn screen(&self, id: &str) -> Result<Screen, String> {
        Ok(self
            .get(id)?
            .emu
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot())
    }
    fn close_all(&self) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for (_, t) in map.drain() {
            t.alive.store(false, Ordering::Relaxed);
            let _ = t.pty.lock().unwrap_or_else(|e| e.into_inner()).kill();
            t.out.mark_eof();
        }
    }
}
