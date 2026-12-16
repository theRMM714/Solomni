//! 目的：`solomni work` 在产品沙箱内的受控端点——客户端经本地 IPC / 共享目录把同一条 CLI 命令交给宿主，宿主按会话工作与权限执行。
//! 管：端点配置（`.work/endpoint.json`）、本地 socket / 命名管道与共享目录邮箱两种传输、请求/响应帧。
//! 不管：具体 work 操作与权限（由调用方 handler 提供）；产品会话布局与扫描（entry 适配）。
//! 联动：cli.rs 在检测到端点配置时走这里；宿主产品用 `serve_sandbox` 为每个沙箱启动服务。

use crate::cli::CliOutcome;
use interprocess::local_socket::traits::Listener as _;
use serde::{Deserialize, Serialize};
use std::fs;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// 目的：端点配置相对沙箱 HOME 的路径。
pub const CONFIG_REL: &str = ".work/endpoint.json";
const MAILBOX_REL: &str = ".work/endpoint-mailbox";
const MAIL_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_REQUEST_BYTES: u64 = 1 << 20;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// 目的：沙箱内可见的端点配置；由宿主为每个沙箱写入，客户端只读。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointConfig {
    pub version: u32,
    pub token: String,
    /// 本地 IPC 的短名：Linux 抽象命名空间 / 其它 Unix 的 `/tmp/<name>` / Windows 命名管道。
    pub name: String,
    /// 相对 HOME 的共享目录邮箱（虚拟机 guest 用）。
    pub mailbox: String,
}

/// 目的：端点请求帧（本地 IPC 一行 JSON；邮箱一个文件）。
#[derive(Debug, Serialize, Deserialize)]
struct WireRequest {
    version: u32,
    token: String,
    args: Vec<String>,
}

/// 目的：端点响应帧。
#[derive(Debug, Serialize, Deserialize)]
struct WireResponse {
    version: u32,
    code: i32,
    stdout: String,
    stderr: String,
}

impl From<CliOutcome> for WireResponse {
    fn from(v: CliOutcome) -> Self {
        WireResponse {
            version: 1,
            code: v.code,
            stdout: v.stdout,
            stderr: v.stderr,
        }
    }
}

impl From<WireResponse> for CliOutcome {
    fn from(v: WireResponse) -> Self {
        CliOutcome {
            code: v.code,
            stdout: v.stdout,
            stderr: v.stderr,
        }
    }
}

fn error_outcome(msg: String) -> CliOutcome {
    CliOutcome {
        code: 1,
        stdout: String::new(),
        stderr: msg,
    }
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false)
}

fn ensure_real_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(format!("端点路径不是普通目录：{}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    // 并发的铺树 / 扫描可能同时看到目录不存在；谁先建成都算成，但必须真是普通目录。
                    match fs::symlink_metadata(path) {
                        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => Ok(()),
                        _ => Err(format!("端点路径不是普通目录：{}", path.display())),
                    }
                }
                Err(e) => Err(format!("建端点目录失败（{}）：{e}", path.display())),
            }
        }
        Err(e) => Err(format!("读端点目录失败（{}）：{e}", path.display())),
    }
}

fn write_create_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("建临时文件失败（{}）：{e}", path.display()))?;
    f.write_all(bytes)
        .map_err(|e| format!("写临时文件失败（{}）：{e}", path.display()))?;
    f.flush()
        .map_err(|e| format!("刷新临时文件失败（{}）：{e}", path.display()))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// 目的：判断这次调用是否应走产品端点；带 `--home` 的调用始终按本地 work 处理。
/// 返回：配置存在时返回 `None` 以外的执行结果；没有端点配置返回 `None` 走本地 CLI。
pub fn try_remote(args: &[String]) -> Option<CliOutcome> {
    if args.iter().any(|a| a == "--home") {
        return None;
    }
    let home = home_dir()?;
    let config = read_config(&home)?;
    Some(call_remote(&home, &config, args))
}

fn read_config(home: &Path) -> Option<EndpointConfig> {
    let path = home.join(CONFIG_REL);
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn call_remote(home: &Path, config: &EndpointConfig, args: &[String]) -> CliOutcome {
    let req = WireRequest {
        version: 1,
        token: config.token.clone(),
        args: args.to_vec(),
    };
    let line = match serde_json::to_string(&req) {
        Ok(v) => v,
        Err(e) => return error_outcome(format!("work 端点请求序列化失败：{e}\n")),
    };
    let local_err = match local_call(config, &line) {
        Ok(resp) => return resp.into(),
        Err(e) => e,
    };
    match mailbox_call(home, config, &line) {
        Ok(resp) => resp.into(),
        Err(mail) => error_outcome(format!(
            "work 端点不可用：本地 IPC：{local_err}；共享邮箱：{mail}\n"
        )),
    }
}

fn local_call(config: &EndpointConfig, line: &str) -> Result<WireResponse, String> {
    use interprocess::local_socket::{GenericNamespaced, Stream, prelude::*};
    let name = config
        .name
        .as_str()
        .to_ns_name::<GenericNamespaced>()
        .map_err(|e| e.to_string())?;
    let stream = Stream::connect(name).map_err(|e| e.to_string())?;
    wire_roundtrip(stream, line)
}

fn wire_roundtrip<S: std::io::Read + Write>(stream: S, line: &str) -> Result<WireResponse, String> {
    let mut reader = BufReader::new(stream);
    reader
        .get_mut()
        .write_all(line.as_bytes())
        .and_then(|_| reader.get_mut().write_all(b"\n"))
        .and_then(|_| reader.get_mut().flush())
        .map_err(|e| e.to_string())?;
    let mut resp = String::new();
    reader.read_line(&mut resp).map_err(|e| e.to_string())?;
    if resp.trim().is_empty() {
        return Err("端点没有返回响应".to_string());
    }
    serde_json::from_str(&resp).map_err(|e| e.to_string())
}

fn mailbox_call(home: &Path, config: &EndpointConfig, line: &str) -> Result<WireResponse, String> {
    if config.mailbox.is_empty() {
        return Err("没有共享邮箱配置".to_string());
    }
    let base = home.join(&config.mailbox);
    let req_dir = base.join("req");
    let resp_dir = base.join("resp");
    fs::create_dir_all(&req_dir).map_err(|e| format!("建请求目录失败：{e}"))?;
    fs::create_dir_all(&resp_dir).map_err(|e| format!("建响应目录失败：{e}"))?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = format!(
        "{}-{}-{}",
        std::process::id(),
        crate::util::nanos(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let req_path = req_dir.join(format!("{id}.json"));
    let tmp = req_dir.join(format!(".{id}.tmp"));
    fs::write(&tmp, line.as_bytes()).map_err(|e| format!("写请求失败：{e}"))?;
    fs::rename(&tmp, &req_path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("投递请求失败：{e}")
    })?;
    let resp_path = resp_dir.join(format!("{id}.json"));
    let deadline = Instant::now() + MAIL_TIMEOUT;
    loop {
        if let Ok(text) = fs::read_to_string(&resp_path) {
            let _ = fs::remove_file(&resp_path);
            return serde_json::from_str(&text).map_err(|e| format!("响应不是合法 JSON：{e}"));
        }
        if Instant::now() >= deadline {
            let _ = fs::remove_file(&req_path);
            return Err("等待端点响应超时".to_string());
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// 目的：宿主产品一侧的单沙箱端点服务；Drop 会通知后台线程退出。
pub struct EndpointServer {
    stop: Arc<AtomicBool>,
    joins: Vec<thread::JoinHandle<()>>,
}

impl Drop for EndpointServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for join in self.joins.drain(..) {
            let _ = join.join();
        }
    }
}

/// 目的：端点 handler：吃原始 work CLI 参数，回 CLI 结果。
pub type EndpointHandler =
    Arc<dyn Fn(Vec<String>) -> Result<CliOutcome, String> + Send + Sync + 'static>;

/// 目的：为某个沙箱启动受控端点：Unix socket / Windows 命名管道 + 共享目录邮箱，并写入配置。
pub fn serve_sandbox(sandbox: &Path, handler: EndpointHandler) -> Result<EndpointServer, String> {
    let meta = fs::symlink_metadata(sandbox)
        .map_err(|e| format!("沙箱目录不可读（{}）：{e}", sandbox.display()))?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(format!("沙箱不是普通目录：{}", sandbox.display()));
    }
    let work = sandbox.join(".work");
    ensure_real_dir(&work)?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seed = format!(
        "{}|{}|{}",
        sandbox.display(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let token = solomni_kernel::kernel::api::hash::content_hash(seed.as_bytes());
    let name = format!("solomni-work-{}", &token[..32]);
    let config = EndpointConfig {
        version: 1,
        token: token.clone(),
        name: name.clone(),
        mailbox: MAILBOX_REL.to_string(),
    };
    let mailbox = sandbox.join(MAILBOX_REL);
    ensure_real_dir(&mailbox)?;
    for sub in ["req", "resp"] {
        let dir = mailbox.join(sub);
        ensure_real_dir(&dir)?;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let listener = bind_local(&name)?;
    if let Err(e) =
        listener.set_nonblocking(interprocess::local_socket::ListenerNonblockingMode::Accept)
    {
        return Err(format!("端点监听设为非阻塞失败：{e}"));
    }
    let h_local = Arc::clone(&handler);
    let t_local = token.clone();
    let s_local = Arc::clone(&stop);
    let local_join = thread::Builder::new()
        .name(format!("work-endpoint-{}", sandbox.display()))
        .spawn(move || local_loop(listener, t_local, h_local, s_local))
        .map_err(|e| format!("起端点监听线程失败：{e}"))?;
    let h_mail = Arc::clone(&handler);
    let t_mail = token;
    let s_mail = Arc::clone(&stop);
    let mailbox_dir = mailbox.clone();
    let mail_join = match thread::Builder::new()
        .name(format!("work-mailbox-{}", sandbox.display()))
        .spawn(move || mailbox_loop(mailbox_dir, t_mail, h_mail, s_mail))
    {
        Ok(join) => join,
        Err(e) => {
            stop.store(true, Ordering::Relaxed);
            let _ = local_join.join();
            return Err(format!("起端点邮箱线程失败：{e}"));
        }
    };
    if let Err(e) = write_config(sandbox, &config) {
        stop.store(true, Ordering::Relaxed);
        let _ = local_join.join();
        let _ = mail_join.join();
        return Err(e);
    }
    Ok(EndpointServer {
        stop,
        joins: vec![local_join, mail_join],
    })
}

fn write_config(sandbox: &Path, config: &EndpointConfig) -> Result<(), String> {
    let path = sandbox.join(CONFIG_REL);
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    let tmp = path.with_file_name(format!(
        ".endpoint-{}-{}.tmp",
        std::process::id(),
        crate::util::nanos()
    ));
    write_create_new(&tmp, text.as_bytes())?;
    fs::rename(&tmp, &path)
        .or_else(|_| {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp, &path)
        })
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("发布端点配置失败：{e}")
        })
}

/// 目的：把宿主 CLI 与 guest 客户端放进沙箱 `.work/bin`；这是宿主唯二向沙箱写可执行文件的地方。
/// 约束：目标目录必须是沙箱内普通目录；临时文件用 create_new 建，避开预先埋下的符号链接。
pub fn install_clients(sandbox: &Path, host: &Path, guest: Option<&Path>) -> Result<(), String> {
    install_shims(sandbox)?;
    install_client_binaries(sandbox, host, guest)
}

/// 目的：只复制真实客户端（调用方已放好等待入口）；扫描线程与铺树各自先后调用，不互相等待。
pub fn install_client_binaries(
    sandbox: &Path,
    host: &Path,
    guest: Option<&Path>,
) -> Result<(), String> {
    let bin = sandbox.join(".work").join("bin");
    let host_name = format!("solomni-bin{}", std::env::consts::EXE_SUFFIX);
    copy_client_file(sandbox, host, &bin.join(host_name))?;
    if let Some(guest) = guest {
        // guest 侧由 helper 搬到 guest 本地执行位；共享目录带不过去，这里只保证字节就位。
        copy_client_file(sandbox, guest, &bin.join("solomni-linux"))?;
    }
    Ok(())
}

/// 目的：先落端点目录与等待入口（毫秒级）；真实客户端可交给后台线程慢慢复制。
pub fn install_shims(sandbox: &Path) -> Result<(), String> {
    let work = sandbox.join(".work");
    ensure_real_dir(&work)?;
    let bin = work.join("bin");
    solomni_kernel::kernel::api::fs::within(sandbox, &bin)
        .map_err(|e| format!("沙箱 bin 目录越界：{e}"))?;
    ensure_real_dir(&bin)?;
    write_shims(sandbox, &bin, std::env::consts::EXE_SUFFIX)?;
    Ok(())
}

/// 目的：先放一个等真实客户端落盘的短入口（Unix 脚本 / Windows 批处理），避免大二进制复制期间命令不可达。
fn write_shims(sandbox: &Path, bin: &Path, suffix: &str) -> Result<(), String> {
    let bin_name = format!("solomni-bin{suffix}");
    if suffix.is_empty() {
        let body = format!(
            "#!/bin/sh\nd=${{0%/*}}\n[ \"$d\" = \"$0\" ] && d=.\ni=0\nwhile [ ! -x \"$d/{bin_name}\" ]; do\n  i=$((i + 1))\n  [ \"$i\" -ge 300 ] && exit 1\n  sleep 0.05\ndone\nexec \"$d/{bin_name}\" \"$@\"\n"
        );
        write_shim_file(sandbox, &bin.join("solomni"), body.as_bytes())
    } else {
        let body = format!(
            "@echo off\r\nsetlocal\r\nset \"D=%~dp0\"\r\nset \"N=0\"\r\n:wait\r\nif exist \"%D%{bin_name}\" goto run\r\nset /a N+=1\r\nif %N% GEQ 300 exit /b 1\r\nping -n 1 -w 50 0.0.0.0 >nul 2>nul\r\ngoto wait\r\n:run\r\n\"%D%{bin_name}\" %*\r\n"
        );
        write_shim_file(sandbox, &bin.join("solomni.cmd"), body.as_bytes())
    }
}

fn write_shim_file(sandbox: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.is_file()
        && meta.len() == bytes.len() as u64
        && fs::read(path).ok().as_deref() == Some(bytes)
    {
        return Ok(());
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("solomni");
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_file_name(format!(
        ".{file_name}.{}.{}.{}.tmp",
        std::process::id(),
        crate::util::nanos(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    solomni_kernel::kernel::api::fs::within(sandbox, &tmp)
        .map_err(|e| format!("沙箱入口临时文件越界：{e}"))?;
    write_create_new(&tmp, bytes)?;
    solomni_kernel::kernel::api::fs::make_executable_checked(&tmp)
        .map_err(|e| format!("设置入口执行位失败：{e}"))?;
    if fs::rename(&tmp, path).is_err() {
        if fs::read(path).ok().as_deref() == Some(bytes) {
            let _ = fs::remove_file(&tmp);
            return Ok(());
        }
        let _ = fs::remove_file(path);
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
            if fs::read(path).ok().as_deref() == Some(bytes) {
                return Ok(());
            }
            return Err(format!("落沙箱入口 {} 失败", path.display()));
        }
    }
    Ok(())
}

fn copy_client_file(sandbox: &Path, src: &Path, dest: &Path) -> Result<(), String> {
    let src_meta =
        fs::metadata(src).map_err(|e| format!("读客户端 {} 失败：{e}", src.display()))?;
    if let Ok(dst_meta) = fs::metadata(dest) {
        let fresh = dst_meta.len() == src_meta.len()
            && dst_meta.modified().ok() >= src_meta.modified().ok();
        if fresh {
            return Ok(());
        }
    }
    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("solomni");
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut temp = None;
    for _ in 0..8 {
        let name = format!(
            ".{file_name}.{}.{}.{}.tmp",
            std::process::id(),
            crate::util::nanos(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let path = dest.with_file_name(name);
        solomni_kernel::kernel::api::fs::within(sandbox, &path)
            .map_err(|e| format!("沙箱客户端临时文件越界：{e}"))?;
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                temp = Some((path, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("建客户端临时文件失败：{e}")),
        }
    }
    let Some((tmp_path, mut tmp_file)) = temp else {
        return Err("无法创建客户端临时文件".to_string());
    };
    let mut src_file =
        fs::File::open(src).map_err(|e| format!("打开客户端 {} 失败：{e}", src.display()))?;
    std::io::copy(&mut src_file, &mut tmp_file)
        .map_err(|e| format!("复制客户端 {} 失败：{e}", src.display()))?;
    tmp_file
        .flush()
        .map_err(|e| format!("刷新客户端临时文件失败：{e}"))?;
    drop(tmp_file);
    solomni_kernel::kernel::api::fs::make_executable_checked(&tmp_path)
        .map_err(|e| format!("设置客户端执行位失败：{e}"))?;
    if fs::rename(&tmp_path, dest).is_err() {
        let _ = fs::remove_file(dest);
        if fs::rename(&tmp_path, dest).is_err() {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("落沙箱 CLI {} 失败", dest.display()));
        }
    }
    Ok(())
}

fn bind_local(name: &str) -> Result<interprocess::local_socket::Listener, String> {
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions, prelude::*};
    let name = name
        .to_ns_name::<GenericNamespaced>()
        .map_err(|e| format!("端点本地 IPC 名不合法：{e}"))?;
    ListenerOptions::new()
        .name(name)
        .create_sync()
        .map_err(|e| format!("绑定端点本地 IPC 失败：{e}"))
}

fn handle_line(line: &str, token: &str, handler: &EndpointHandler) -> String {
    let resp: WireResponse = match serde_json::from_str::<WireRequest>(line) {
        Err(e) => WireResponse {
            version: 1,
            code: 2,
            stdout: String::new(),
            stderr: format!("端点请求不是合法 JSON：{e}\n"),
        },
        Ok(req) if req.version != 1 || req.token != token => WireResponse {
            version: 1,
            code: 1,
            stdout: String::new(),
            stderr: "端点拒绝：请求凭证不匹配\n".to_string(),
        },
        Ok(req) => match handler(req.args) {
            Ok(out) => out.into(),
            Err(e) => WireResponse {
                version: 1,
                code: 1,
                stdout: String::new(),
                stderr: format!("{e}\n"),
            },
        },
    };
    serde_json::to_string(&resp).unwrap_or_else(|_| {
        "{\"version\":1,\"code\":1,\"stdout\":\"\",\"stderr\":\"响应序列化失败\\n\"}".to_string()
    })
}

fn local_loop(
    listener: interprocess::local_socket::Listener,
    token: String,
    handler: EndpointHandler,
    stop: Arc<AtomicBool>,
) {
    use interprocess::local_socket::traits::Listener;
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok(stream) => {
                let mut reader = BufReader::new(stream);
                let mut line = Vec::new();
                let reply = match reader
                    .by_ref()
                    .take(MAX_REQUEST_BYTES + 1)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) => None,
                    Ok(n) if n as u64 <= MAX_REQUEST_BYTES => Some(handle_line(
                        String::from_utf8_lossy(&line).trim_end(),
                        &token,
                        &handler,
                    )),
                    Ok(_) => Some(handle_line("", &token, &handler)),
                    Err(_) => None,
                };
                if let Some(reply) = reply {
                    let _ = reader.get_mut().write_all(reply.as_bytes());
                    let _ = reader.get_mut().write_all(b"\n");
                    let _ = reader.get_mut().flush();
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => thread::sleep(POLL_INTERVAL),
        }
    }
}

fn mailbox_loop(mailbox: PathBuf, token: String, handler: EndpointHandler, stop: Arc<AtomicBool>) {
    let req_dir = mailbox.join("req");
    let resp_dir = mailbox.join("resp");
    while !stop.load(Ordering::Relaxed) {
        if !is_real_dir(&req_dir) || !is_real_dir(&resp_dir) {
            thread::sleep(POLL_INTERVAL);
            continue;
        }
        let entries = match fs::read_dir(&req_dir) {
            Ok(it) => it,
            Err(_) => {
                thread::sleep(POLL_INTERVAL);
                continue;
            }
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for path in paths {
            let Some(id) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string)
            else {
                let _ = fs::remove_file(&path);
                continue;
            };
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > MAX_REQUEST_BYTES {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap_or_default();
            let reply = handle_line(text.trim(), &token, &handler);
            let resp = resp_dir.join(format!("{id}.json"));
            let tmp = resp_dir.join(format!(
                ".{id}-{}-{}.tmp",
                std::process::id(),
                crate::util::nanos()
            ));
            if write_create_new(&tmp, reply.as_bytes()).is_ok() && fs::rename(&tmp, &resp).is_err()
            {
                let _ = fs::remove_file(&resp);
                let _ = fs::rename(&tmp, &resp);
            }
            let _ = fs::remove_file(&path);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "solomni-endpoint-{tag}-{}-{}",
            std::process::id(),
            crate::util::nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn local_and_mailbox_transports_serve_the_same_command() {
        let sandbox = scratch("sandbox");
        let handler: EndpointHandler = Arc::new(|args| {
            Ok(CliOutcome {
                code: 0,
                stdout: args.join(" "),
                stderr: String::new(),
            })
        });
        let server = serve_sandbox(&sandbox, handler).unwrap();
        let config = read_config(&sandbox).expect("端点配置");
        assert!(
            config.name.len() <= 107,
            "本地 IPC 名要能进入 Linux 抽象命名空间（≤107 字节）：{}",
            config.name
        );
        let line = serde_json::to_string(&WireRequest {
            version: 1,
            token: config.token.clone(),
            args: vec!["status".to_string(), "--json".to_string()],
        })
        .unwrap();
        let local = local_call(&config, &line).expect("本地 IPC");
        assert_eq!(local.stdout, "status --json");
        let mail = mailbox_call(&sandbox, &config, &line).expect("共享邮箱");
        assert_eq!(mail.stdout, "status --json");
        let wrong = serde_json::to_string(&WireRequest {
            version: 1,
            token: "wrong".to_string(),
            args: vec!["status".to_string()],
        })
        .unwrap();
        assert_eq!(
            local_call(&config, &wrong).unwrap().code,
            1,
            "错误凭证必须被端点拒绝"
        );
        drop(server);
        let _ = fs::remove_dir_all(&sandbox);
    }

    #[test]
    fn install_clients_places_waiting_shim_and_host_binary() {
        let sandbox = scratch("clients");
        let src = scratch("client-src").join("stub");
        fs::write(&src, b"stub").unwrap();
        install_clients(&sandbox, &src, None).unwrap();
        let bin = sandbox.join(".work").join("bin");
        let shim = if std::env::consts::EXE_SUFFIX.is_empty() {
            bin.join("solomni")
        } else {
            bin.join("solomni.cmd")
        };
        assert!(
            shim.is_file(),
            "入口应在真实客户端之前落位：{}",
            shim.display()
        );
        let body = fs::read_to_string(&shim).unwrap();
        assert!(body.contains("solomni-bin"), "入口应等待真实客户端：{body}");
        assert!(
            bin.join(format!("solomni-bin{}", std::env::consts::EXE_SUFFIX))
                .is_file(),
            "真实客户端应已复制"
        );
        let _ = fs::remove_dir_all(&sandbox);
        let _ = fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn endpoint_config_and_wire_roundtrip() {
        let cfg = EndpointConfig {
            version: 1,
            token: "t".to_string(),
            name: "solomni-work-test".to_string(),
            mailbox: MAILBOX_REL.to_string(),
        };
        let text = serde_json::to_string(&cfg).unwrap();
        let back: EndpointConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back.token, "t");
        let out = error_outcome("boom".to_string());
        let wire: WireResponse = out.into();
        assert_eq!(wire.code, 1);
        assert_eq!(wire.stderr, "boom");
    }
}
