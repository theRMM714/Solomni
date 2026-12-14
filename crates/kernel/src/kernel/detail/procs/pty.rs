//! 目的：PTY 原语——起一个挂在伪终端上的长驻子进程（交互式 shell），给读写 / resize / 终止 / 入账。
//! 管：openpty + spawn（portable-pty，ConPTY/openpty 跨平台）、master 读写与 resize、子进程存活与终止、台账登记。
//! 不管：shell 选择与业务语义（terminal 单元）、VT 解析（模拟核）。
//! 联动：terminal 单元经 `kernel::api::process::pty` 取；父死子亡由 PTY master 关闭语义兜底
//!   （本进程退出→master fd 关闭→子进程收 SIGHUP / ConPTY 终止），不另接平台守门。

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use super::{Entry, ProcessBook, now_ts};

/// 目的：PTY 的可见尺寸（行列）；像素尺寸本机交互不用，置 0。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}

/// 目的：一个已起好的 PTY 子进程——master 读写 / resize / 终止，丢掉即杀进程并销账。
pub struct Pty {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    pid: u32,
    book: Arc<ProcessBook>,
}

/// 目的：开一个 PTY 并在其上起子进程；登记进台账（purpose=terminal）。
/// 参数：program/args/cwd 由调用方（terminal 单元）按平台选好；size 初始行列；owner 归属标签。
pub fn open(
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    size: Size,
    book: Arc<ProcessBook>,
    owner: &str,
) -> Result<Pty, String> {
    let system = native_pty_system();
    let pair = system
        .openpty(PtySize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("开 PTY 失败：{e}"))?;
    let mut cmd = CommandBuilder::new(program);
    cmd.args(args);
    cmd.cwd(cwd);
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("起 PTY 子进程失败：{e}"))?;
    // slave 端交给子进程后即丢：本端只留 master，子进程退出时 master 才读得到 EOF。
    drop(pair.slave);
    let pid = child.process_id().unwrap_or(0);
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    book.record(Entry {
        pid,
        since: now_ts(),
        purpose: "terminal".to_string(),
        owner: owner.to_string(),
        marker: String::new(),
        created: None,
        guard_note: Some("PTY master 关闭即终止子进程（父死子亡由 PTY 语义兜）".to_string()),
    });
    Ok(Pty {
        child,
        master: pair.master,
        writer,
        pid,
        book,
    })
}

impl Pty {
    /// 目的：子进程 pid（台账与呈现用）。
    pub fn pid(&self) -> u32 {
        self.pid
    }
    /// 目的：克隆一个 master 读端（交读线程抽输出）；可多次克隆。
    pub fn take_reader(&self) -> Result<Box<dyn Read + Send>, String> {
        self.master.try_clone_reader().map_err(|e| e.to_string())
    }
    /// 目的：把输入字节写进 PTY（用户 keystroke）。
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.writer.write_all(bytes).map_err(|e| e.to_string())?;
        self.writer.flush().map_err(|e| e.to_string())
    }
    /// 目的：按新行列 resize（前端 fit 后通知）。
    pub fn resize(&self, size: Size) -> Result<(), String> {
        self.master
            .resize(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())
    }
    /// 目的：非阻塞探活——退了给退出码，还在给 None。
    pub fn try_wait(&mut self) -> Result<Option<portable_pty::ExitStatus>, String> {
        self.child.try_wait().map_err(|e| e.to_string())
    }
    /// 目的：杀子进程（关闭面板 / 停服）。
    pub fn kill(&mut self) -> Result<(), String> {
        self.child.kill().map_err(|e| e.to_string())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        self.book.forget(self.pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// 目的：真实 PTY——起平台 shell、写输入读到回声、resize、杀进程销账。
    #[test]
    fn a_pty_runs_a_shell_echoes_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("solomni-pty-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("临时目录");
        let book = ProcessBook::open(&dir);
        let (program, args): (PathBuf, Vec<OsString>) = if std::env::consts::OS == "windows" {
            (
                PathBuf::from("cmd.exe"),
                vec![OsString::from("/C"), OsString::from("echo PTY_OK")],
            )
        } else {
            (
                PathBuf::from("/bin/sh"),
                vec![OsString::from("-c"), OsString::from("echo PTY_OK")],
            )
        };
        let mut pty = open(
            &program,
            &args,
            &dir,
            Size { rows: 24, cols: 80 },
            Arc::clone(&book),
            "test",
        )
        .expect("开 PTY");
        assert!(pty.pid() > 0, "要有 pid");
        assert!(book.list().iter().any(|e| e.purpose == "terminal"), "入账");
        let mut reader = pty.take_reader().expect("读端");
        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        let out2 = Arc::clone(&out);
        let reader_thread = std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => out2
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .extend_from_slice(&chunk[..n]),
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut responded = false;
        let seen = loop {
            let text =
                String::from_utf8_lossy(&out.lock().unwrap_or_else(|e| e.into_inner())).to_string();
            // ConPTY 启动问光标位置（ESC[6n）；真终端（xterm.js/alacritty）自动答，测试模拟答 ESC[1;1R 才继续吐输出。
            if !responded && text.contains("\u{1b}[6n") {
                let _ = pty.write(b"\x1b[1;1R");
                responded = true;
            }
            if text.contains("PTY_OK") {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(
            seen,
            "PTY 应回声 PTY_OK：{}",
            String::from_utf8_lossy(&out.lock().unwrap_or_else(|e| e.into_inner()))
        );
        pty.resize(Size {
            rows: 30,
            cols: 100,
        })
        .expect("resize");
        pty.kill().expect("kill");
        drop(pty);
        let _ = reader_thread.join();
        assert!(!book.list().iter().any(|e| e.purpose == "terminal"), "销账");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
