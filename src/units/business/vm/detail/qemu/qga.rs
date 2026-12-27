//! 目的：QGA 通道——一次 boot 的连接、JSON 收发、guest 命令与文件传输、收尾。
//! 管：QemuHandle 的 ping/重连、命令回执、base64 与输出裁剪、shutdown 与 Drop。
//! 不管：QEMU 参数与磁盘（qemu.rs）、种子服务（seed.rs）。
//! 联动：vm/ports.rs 的 GuestChannel 与 GuestVm。

use super::UNFENCED_GUEST_RUN_SECS;
use super::seed::SeedServer;
use crate::kernel::api::clock;
use crate::kernel::api::fence::{LINUX_READ_ONLY_BASELINE, LINUX_WRITABLE_BASELINE};
use crate::kernel::api::fs;
use crate::kernel::api::net;
use crate::kernel::api::note::Note;
use crate::kernel::api::process::Daemon;
use crate::kernel::api::types::ToolOutcome;
use crate::kernel::domain::receipt::{ShellEnd, shell_receipt};
use crate::units::business::i18n::api::{Lang, render};
use crate::units::business::vm::domain::guest::{GuestAccess, GuestRun, OutputLimit};
use crate::units::business::vm::ports::{GuestChannel, GuestVm};
use crate::units::pure::receipt::api as codes;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 目的：在预算内等 QGA 通道可连；QEMU 一到就被判死时把它的退出码带出去。
pub(super) fn connect_within(
    port: u16,
    budget: Duration,
    mut child: Option<&mut Daemon>,
) -> Result<TcpStream, String> {
    let mut gone = || {
        child
            .as_mut()
            .and_then(|proc| proc.try_wait())
            .map(|status| {
                render(
                    Lang::source(),
                    &Note::info(codes::VM_GUEST_EXITED).arg("status", status),
                )
            })
    };
    net::await_loopback(
        port,
        &render(Lang::source(), &Note::info(codes::VM_QGA_CHANNEL)),
        budget,
        &mut gone,
    )
}

pub(super) struct QemuHandle {
    /// 目的：QEMU 进程的句柄——收场、判退出与销账都经它（丢掉句柄就是收掉）。
    pub(super) daemon: Option<Daemon>,
    pub(super) reader: BufReader<TcpStream>,
    pub(super) writer: TcpStream,
    /// 目的：QGA 的本地端口——通道被 QEMU 重置时照它重连（chardev 准备好之前连上的那条会被 RST）。
    pub(super) port: u16,
    /// 目的：首启种子服务；正常会话启动是 None。
    pub(super) seed: Option<SeedServer>,
    /// 目的：每租约可写层文件；stop / Drop 时删掉（删会话即丢写层）。
    pub(super) overlay: Option<PathBuf>,
    /// 目的：每租约 guest 本地执行卷；stop / Drop 时删掉（与会话同生命周期）。
    pub(super) exec_disk: Option<PathBuf>,
}

impl QemuHandle {
    /// 目的：优雅收尾——请 guest 自己断电，**等它落盘退出**（超时才杀）；再收种子服务与可写层。
    /// 约束：guest-shutdown 是异步的——不等它，guest 里刚要落盘的元数据（如刚建的 python 符号链接）会丢。
    fn shutdown_and_wait(&mut self) {
        let asked = self
            .send(&serde_json::json!({"execute":"guest-shutdown"}))
            .is_ok();
        if let Some(mut s) = self.seed.take() {
            s.stop();
        }
        if let Some(mut daemon) = self.daemon.take() {
            if asked {
                // 等它自己落盘退出；等不到就收掉（句柄里的收场是先礼后兵、连账一起销）。
                daemon.wait_exit(Duration::from_secs(8));
            }
            daemon.stop();
        }
        if let Some(path) = self.overlay.take() {
            let _ = fs::remove_tree(&path);
        }
        if let Some(path) = self.exec_disk.take() {
            let _ = fs::remove_tree(&path);
        }
    }

    /// 目的：通道断了就照同一个端口重连一次，并把读超时照原样装回去。
    /// 约束：QEMU 的 chardev 还没就绪时连上的那条会被它 RST——"连上"不等于"通"，断了就重连。
    fn reconnect(&mut self) -> Result<(), String> {
        let stream = connect_within(self.port, Duration::from_secs(5), self.daemon.as_mut())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| {
                render(
                    Lang::source(),
                    &Note::info(codes::VM_QGA_READ_TIMEOUT_FAILED).arg("error", e),
                )
            })?;
        self.writer = stream.try_clone().map_err(|e| e.to_string())?;
        self.reader = BufReader::new(stream);
        Ok(())
    }

    /// 目的：握手一次；不通就退避重连再握手（通道被 QEMU 换掉是常态，不是故障）。
    /// 约束：有界（约 15 秒）——guest agent 刚就绪时可能连着换几次通道，换一次不够； 真起不来时仍如实报错，不无限等。
    fn sync_or_heal(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let last = match self.sync() {
                Ok(()) => return Ok(()),
                Err(e) => e,
            };
            if Instant::now() >= deadline {
                return Err(last);
            }
            std::thread::sleep(Duration::from_millis(200));
            let _ = self.reconnect();
        }
    }

    /// 目的：问一次进程状态；通道断了先重连再问一次（进程状态在 guest 侧，换通道不影响）。
    fn status_once(&mut self, pid: i64) -> Result<serde_json::Value, String> {
        let ask = |h: &mut QemuHandle| -> Result<serde_json::Value, String> {
            h.send(&serde_json::json!({
                "execute":"guest-exec-status","arguments":{"pid":pid}
            }))?;
            h.recv()
        };
        match ask(self) {
            Ok(v) => Ok(v),
            Err(_) => {
                self.reconnect()?;
                ask(self)
            }
        }
    }
    fn send(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .map_err(|e| e.to_string())
    }

    fn recv(&mut self) -> Result<serde_json::Value, String> {
        let mut line = String::new();
        let n = self
            .reader
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(render(
                Lang::source(),
                &Note::info(codes::VM_QGA_DISCONNECTED),
            ));
        }
        serde_json::from_str(line.trim()).map_err(|e| {
            render(
                Lang::source(),
                &Note::info(codes::VM_QGA_BAD_JSON).arg("error", e),
            )
        })
    }

    fn sync(&mut self) -> Result<(), String> {
        let id = clock::now_nanos();
        self.send(&serde_json::json!({"execute":"guest-sync","arguments":{"id":id}}))?;
        for _ in 0..64 {
            let v = self.recv()?;
            if v.get("return").and_then(|r| r.as_u64()) == Some(id) {
                return Ok(());
            }
        }
        Err(render(
            Lang::source(),
            &Note::info(codes::VM_QGA_SYNC_FAILED),
        ))
    }

    /// 目的：打开 guest 里的一个文件，拿回 QGA 句柄。
    fn file_open(&mut self, path: &str, mode: &str) -> Result<i64, String> {
        self.send(&serde_json::json!({
            "execute":"guest-file-open",
            "arguments":{"path":path,"mode":mode}
        }))?;
        let v = self.recv()?;
        v.get("return")
            .and_then(|r| r.as_i64())
            .ok_or_else(|| render(Lang::source(), &Note::info(codes::VM_QGA_NO_FILE_HANDLE)))
    }

    /// 目的：关掉 guest 文件句柄（回包不关心）。
    fn file_close(&mut self, handle: i64) {
        let _ = self.send(&serde_json::json!({
            "execute":"guest-file-close",
            "arguments":{"handle":handle}
        }));
        let _ = self.recv();
    }
}

impl QemuHandle {
    /// 目的：一次 guest 执行；带 access 时经 guest 内助手按 per-agent 允许集执行，失败绝不回退到无围栏。
    fn exec_run(
        &mut self,
        run: &GuestRun,
        access: Option<&GuestAccess>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> ToolOutcome {
        if let Err(why) = self.sync_or_heal() {
            return fail(&why);
        }
        // QGA 的 guest-exec 只收 "NAME=VALUE" 的字符串数组（对象形状会被它按参数类型拒掉）。
        let env: Vec<String> = run
            .env
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        let request = if let Some(access) = access {
            let policy = serde_json::json!({
                "script": run.command,
                "lease": access.lease,
                "agent": access.agent,
                "cwd": run.cwd,
                "rw": access.rw,
                "ro": access.ro,
                "ro_tree": access.ro_tree,
                "private": access.private,
                "exec_home": access.exec_home,
                "net": access.net,
                // 本次执行的超时秒数：guest helper 到点杀整棵进程树。
                "timeout_secs": run.timeout_secs,
                // 只传隐秘字段的**名字**（值走 QGA env），不把值写进临时文件。
                "env_names": run.env.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
                // 系统级只读诊断：helper 在 Landlock restrict 之后走诊断模式（不 spawn 命令）。
                "diagnose": access.diagnose,
                // 运行基线由 kernel 契约统一持有：本机 Linux 后端与 guest 助手不再各写一份。
                "baseline_ro": LINUX_READ_ONLY_BASELINE,
                "baseline_rw": LINUX_WRITABLE_BASELINE,
            });
            let n = clock::now_nanos();
            let path = format!("/tmp/solomni-fence-{}-{}.json", std::process::id(), n);
            if let Err(why) = self.put_file(&path, policy.to_string().as_bytes()) {
                return fail(&render(
                    Lang::source(),
                    &Note::info(codes::VM_QGA_FENCE_WRITE_FAILED).arg("error", why),
                ));
            }
            serde_json::json!({
                "execute":"guest-exec",
                "arguments":{
                    "path": super::super::guest_helper::HELPER_PATH,
                    "arg":[path],
                    "input-data": b64(&run.args_json),
                    "capture-output":true,
                    "env":env,
                }
            })
        } else {
            let script = if run.cwd.is_empty() {
                run.command.clone()
            } else {
                format!("cd {} && {}", run.cwd, run.command)
            };
            serde_json::json!({
                "execute":"guest-exec",
                "arguments":{
                    "path":"/bin/sh",
                    "arg":["-c",script],
                    "input-data": b64(&run.args_json),
                    "capture-output":true,
                    "env":env,
                }
            })
        };
        if let Err(why) = self.send(&request) {
            return fail(&why);
        }
        let pid = match self.recv() {
            Ok(v) => match v
                .get("return")
                .and_then(|r| r.get("pid"))
                .and_then(|p| p.as_i64())
            {
                Some(p) => p,
                // 回执里没有 pid 通常是一条 error（例如 QGA 拒了这次 exec）：把原话带出来，别只说"没给"。
                None => {
                    return fail(&render(
                        Lang::source(),
                        &Note::info(codes::VM_QGA_NO_PID).arg("reply", v),
                    ));
                }
            },
            Err(why) => return fail(&why),
        };
        // 有围栏时 helper 自己按本次 timeout_secs 杀树，外层只留一段缓冲；供给编排（无围栏）要等 apt / 下载完。
        let budget = if access.is_some() {
            run.timeout_secs + 30
        } else {
            UNFENCED_GUEST_RUN_SECS
        };
        let deadline = Instant::now() + Duration::from_secs(budget);
        let mut cancel_sent = false;
        loop {
            if !cancel_sent
                && let Some(flag) = cancel
                && flag.load(std::sync::atomic::Ordering::Relaxed)
            {
                cancel_sent = true;
                // 先给 guest helper 发 SIGTERM：它的事件循环会杀掉子进程组再退出。
                let kill = format!("kill -TERM {}", pid);
                let _ = self.exec_run(
                    &GuestRun {
                        command: kill,
                        args_json: "{}".to_string(),
                        env: Vec::new(),
                        cwd: String::new(),
                        timeout_secs: 5,
                        output_limit: OutputLimit::Head,
                        local_home: false,
                    },
                    None,
                    None,
                );
            }
            let v = match self.status_once(pid) {
                Ok(v) => v,
                Err(why) => return fail(&why),
            };
            let Some(ret) = v.get("return") else {
                return fail(&render(
                    Lang::source(),
                    &Note::info(codes::VM_QGA_NO_RETURN),
                ));
            };
            if ret.get("exited").and_then(|b| b.as_bool()) == Some(true) {
                let code = ret.get("exitcode").and_then(|c| c.as_i64()).unwrap_or(-1);
                let out = ret
                    .get("out-data")
                    .and_then(|d| d.as_str())
                    .map(unb64)
                    .unwrap_or_default();
                let err = ret
                    .get("err-data")
                    .and_then(|d| d.as_str())
                    .map(unb64)
                    .unwrap_or_default();
                let out = String::from_utf8_lossy(&out).into_owned();
                let err = String::from_utf8_lossy(&err).into_owned();
                if run.output_limit == OutputLimit::Shell {
                    return shell_outcome(run, &out, &err, code, cancel_sent);
                }
                return ToolOutcome::new(
                    code == 0,
                    cap_output(format!("{}{}", out, err), run.output_limit),
                );
            }
            if Instant::now() >= deadline {
                // 外层兜底：helper 没在预算内收场——按取消通道杀它（helper 会杀整棵进程组），再按 shell 契约收口。
                let kill = format!("kill -TERM {}", pid);
                let _ = self.exec_run(
                    &GuestRun {
                        command: kill,
                        args_json: "{}".to_string(),
                        env: Vec::new(),
                        cwd: String::new(),
                        timeout_secs: 5,
                        output_limit: OutputLimit::Head,
                        local_home: false,
                    },
                    None,
                    None,
                );
                if run.output_limit == OutputLimit::Shell {
                    let receipt = shell_receipt(
                        "",
                        "",
                        ShellEnd::TimedOut {
                            secs: run.timeout_secs,
                        },
                    );
                    return ToolOutcome::new(false, receipt.payload).with_notes(receipt.notes);
                }
                return fail(&render(
                    Lang::source(),
                    &Note::info(codes::VM_QGA_EXEC_TIMEOUT),
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 目的：guest shell 回执的收尾判定——只看 helper 的机器标记与宿主取消旗，不猜自然语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GuestShellEnd {
    /// 目的：子进程（脚本）返回了退出码。
    Exit(i64),
    /// 目的：helper 到点杀了整棵进程树。
    Timeout,
    /// 目的：宿主取消旗已置位。
    Cancelled,
    /// 目的：子进程被信号结束，没有退出码。
    Signal,
    /// 目的：helper 的围栏/启动失败——命令没有执行，不产出 shell 收尾行。
    NotRun,
}

/// 目的：把一次 guest 执行的结果翻成 shell 回执（正文分区 + 状态行）；非 shell 运行的形状不受影响。
/// 约束：只有真正跑过命令才产出 `shell.*` 结束说明；helper 的围栏/启动失败保留诊断原文。
pub(super) fn shell_outcome(
    run: &GuestRun,
    out: &str,
    err: &str,
    code: i64,
    cancel_sent: bool,
) -> ToolOutcome {
    let end = guest_shell_end(err, code, cancel_sent);
    if end == GuestShellEnd::NotRun {
        return ToolOutcome::new(
            false,
            cap_output(format!("{}{}", out, err), run.output_limit),
        );
    }
    let cleaned = strip_helper_markers(err);
    let (end, ok) = match end {
        GuestShellEnd::Exit(c) => (ShellEnd::Exit(Some(c as i32)), c == 0),
        GuestShellEnd::Timeout => (
            ShellEnd::TimedOut {
                secs: run.timeout_secs,
            },
            false,
        ),
        GuestShellEnd::Cancelled => (ShellEnd::Cancelled, false),
        GuestShellEnd::Signal => (ShellEnd::Exit(None), false),
        GuestShellEnd::NotRun => unreachable!("上面已提前返回"),
    };
    let receipt = shell_receipt(out, &cleaned, end);
    ToolOutcome::new(ok, receipt.payload).with_notes(receipt.notes)
}

/// 目的：按 helper 的机器标记与取消旗判定收尾；围栏失败（die 诊断）判为没执行。
pub(super) fn guest_shell_end(err: &str, code: i64, cancel_sent: bool) -> GuestShellEnd {
    if cancel_sent {
        return GuestShellEnd::Cancelled;
    }
    let mut not_run = false;
    for line in err.lines() {
        let line = line.trim();
        if line == super::super::guest_helper::HELPER_TIMEOUT_MARKER {
            return GuestShellEnd::Timeout;
        }
        if line == super::super::guest_helper::HELPER_SIGNAL_MARKER {
            return GuestShellEnd::Signal;
        }
        if line.starts_with(super::super::guest_helper::HELPER_DIAG_PREFIX) {
            not_run = true;
        }
    }
    if not_run {
        return GuestShellEnd::NotRun;
    }
    GuestShellEnd::Exit(code)
}

/// 目的：把 helper 的机器标记行剥掉（收尾行由回执 notes 产出；标记不进最终回执）。
pub(super) fn strip_helper_markers(err: &str) -> String {
    let kept: Vec<&str> = err
        .lines()
        .filter(|l| {
            let line = l.trim();
            line != super::super::guest_helper::HELPER_TIMEOUT_MARKER
                && line != super::super::guest_helper::HELPER_SIGNAL_MARKER
        })
        .collect();
    let mut out = kept.join("\n");
    if !out.is_empty() && err.ends_with('\n') {
        out.push('\n');
    }
    out
}

impl GuestChannel for QemuHandle {
    /// 目的：QGA 就绪探测——同步握手能过一次就算通道已就绪（读超时保证有界）。
    fn ping(&mut self) -> bool {
        self.sync_or_heal().is_ok()
    }

    fn exec(&mut self, run: &GuestRun) -> ToolOutcome {
        self.exec_run(run, None, None)
    }

    fn exec_fenced(&mut self, run: &GuestRun, access: &GuestAccess) -> ToolOutcome {
        self.exec_run(run, Some(access), None)
    }

    fn exec_fenced_cancellable(
        &mut self,
        run: &GuestRun,
        access: &GuestAccess,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> ToolOutcome {
        self.exec_run(run, Some(access), cancel)
    }

    /// 目的：把字节分块写进 guest 文件（QGA guest-file-write，base64）。
    fn put_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.sync()?;
        let handle = self.file_open(path, "wb")?;
        let mut off = 0;
        while off < bytes.len() {
            let end = (off + 3072).min(bytes.len());
            let encoded = b64_bytes(&bytes[off..end]);
            if let Err(why) = self.send(&serde_json::json!({
                "execute":"guest-file-write",
                "arguments":{"handle":handle,"buf-b64":encoded}
            })) {
                self.file_close(handle);
                return Err(why);
            }
            let v = match self.recv() {
                Ok(v) => v,
                Err(why) => {
                    self.file_close(handle);
                    return Err(why);
                }
            };
            let n = v
                .get("return")
                .and_then(|r| r.get("count"))
                .and_then(|c| c.as_i64())
                .unwrap_or(0);
            if n <= 0 {
                self.file_close(handle);
                return Err(render(
                    Lang::source(),
                    &Note::info(codes::VM_QGA_WRITE_ZERO),
                ));
            }
            off += n as usize;
        }
        self.file_close(handle);
        Ok(())
    }

    /// 目的：把 guest 文件按块读回来（QGA guest-file-read，base64）。
    fn get_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.sync()?;
        let handle = self.file_open(path, "rb")?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            if let Err(why) = self.send(&serde_json::json!({
                "execute":"guest-file-read",
                "arguments":{"handle":handle,"count":65536}
            })) {
                self.file_close(handle);
                return Err(why);
            }
            let v = match self.recv() {
                Ok(v) => v,
                Err(why) => {
                    self.file_close(handle);
                    return Err(why);
                }
            };
            let ret = match v.get("return") {
                Some(r) => r,
                None => {
                    self.file_close(handle);
                    return Err(render(
                        Lang::source(),
                        &Note::info(codes::VM_QGA_READ_NO_RETURN),
                    ));
                }
            };
            let n = ret.get("count").and_then(|c| c.as_i64()).unwrap_or(0);
            if n <= 0 {
                break;
            }
            if let Some(s) = ret.get("buf-b64").and_then(|d| d.as_str()) {
                out.extend(unb64(s));
            }
            if n < 65536 {
                break;
            }
        }
        self.file_close(handle);
        Ok(out)
    }
}

impl GuestVm for QemuHandle {
    fn channel(&mut self) -> &mut dyn GuestChannel {
        self
    }

    fn stop(&mut self) {
        self.shutdown_and_wait();
    }
}

impl Drop for QemuHandle {
    /// 目的：兜底收尾——种子服务、QEMU 进程与可写层都不能因为提前 drop 而漏掉；同样先请 guest 优雅断电。
    fn drop(&mut self) {
        self.shutdown_and_wait();
    }
}

/// 目的：guest 输出的**传输/内存护栏**——不是模型可见的预算。
/// 约束：模型可见的 16k 由宿主 `units::business::tools::domain::budget` 在送回模型前统一收口；
///   这里只挡住把 VM 通道撑爆的巨量输出（例如误把大文件贴到 stdout），阈值远高于 16k。
fn cap_output(text: String, limit: OutputLimit) -> String {
    const MAX: usize = 1_000_000;
    let count = text.chars().count();
    if count <= MAX {
        return text;
    }
    match limit {
        OutputLimit::Head => {
            let head: String = text.chars().take(MAX).collect();
            format!(
                "{}\n{}",
                head,
                render(
                    Lang::source(),
                    &Note::info(codes::VM_OUTPUT_CAPPED)
                        .arg("total", count)
                        .arg("kept", MAX)
                )
            )
        }
        OutputLimit::HeadAndTail | OutputLimit::Shell => {
            let head_n = MAX / 4;
            let tail_n = MAX - head_n;
            let head: String = text.chars().take(head_n).collect();
            let tail: String = text.chars().skip(count - tail_n).collect();
            format!(
                "{}\n{}\n{}",
                head,
                render(
                    Lang::source(),
                    &Note::info(codes::VM_OUTPUT_CAPPED_HEAD_TAIL)
                        .arg("total", count)
                        .arg("head", head_n)
                        .arg("tail", tail_n)
                ),
                tail
            )
        }
    }
}

fn fail(why: &str) -> ToolOutcome {
    ToolOutcome::new(false, why)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64(s: &str) -> String {
    b64_bytes(s.as_bytes())
}

fn b64_bytes(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | (b[2] as u32);
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn unb64(s: &str) -> Vec<u8> {
    let mut vals: Vec<u8> = Vec::new();
    for c in s.bytes() {
        if c == b'=' {
            break;
        }
        if let Some(i) = B64.iter().position(|x| *x == c) {
            vals.push(i as u8);
        }
    }
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let mut n: u32 = 0;
        for (i, v) in chunk.iter().enumerate() {
            n |= (*v as u32) << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    out
}
