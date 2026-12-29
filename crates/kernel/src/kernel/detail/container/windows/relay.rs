//! 目的：Windows 的回环中继端——容器身份下起中继进程，把容器里 `127.0.0.2:<端口>` 的字节沿继承来的匿名管道交给宿主。
//! 管：宿主侧（建管道、拉起中继进程、把两端交给共享转发）；容器侧（中继进程：绑 `127.0.0.2`、accept、起真正的命令、再转发）；
//!   Windows 的宿主事实（谁在听这个端口、进程父子关系、进程镜像）与 Windows 的句柄继承。
//! 不管：帧协议、转发骨架与端口归属的判据（在 `crates/kernel/src/kernel/detail/container/relay.rs`）、围栏本身（在 `confine::windows`）、
//!   端口清单从哪来（在 tools 的 `shell.local_ports`）。
//! 联动：`confine::windows::run_fenced` 在 `net.is_local()` 时调 `run`；`src/entry/args.rs` 把 `--fence-relay` 分派到 `relay_entry`。

use super::{
    ContainerLaunch, FENCE_FAILED, PSID, container_command, spawn_in_container, wait_and_reap,
};
use crate::kernel::contracts::fence::FencePlan;
use crate::kernel::detail::container::RELAY_FLAG;
use crate::kernel::detail::container::relay::{
    ENV_APP, ENV_CMD, ENV_CWD, HostFacts, KIND_CLOSE, KIND_DATA, KIND_OPEN, KIND_REFUSE,
    RELAY_ADDR, lock, parse_ports, ports_arg, pump, read_frame, send,
};
use crate::kernel::detail::io::env;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, STARTF_USESTDHANDLES,
    STARTUPINFOW, WaitForSingleObject,
};

/// 目的：Windows 给共享判据补的三样宿主事实——帧协议与端口归属的算法本身不分平台。
pub(crate) struct WinHost;

impl HostFacts for WinHost {
    /// 目的：本机（IPv4）**从回环可达**地监听这个端口的进程号；查不到就当作没人听。
    /// 约束：必须按地址筛，不能只看端口——中继自己在容器里绑的是 127.0.0.2:<端口>，
    ///   它与宿主 127.0.0.1:<端口> 是同一张 TCP 表、同一个端口号（容器与宿主共用一个回环栈），
    ///   不筛地址就会把中继自己认成「产品在听」，把每一条合法连接都拒掉。
    fn listening_pids(port: u16) -> Vec<u32> {
        // AF_INET：这里只要 IPv4 回环，产品没有引入 WinSock 那一组 feature。
        const AF_INET: u32 = 2;
        // 表里的地址是按网络序装的字节，按本机字节序读回来就是下面这两个值。
        // 0.0.0.0 也算：绑全地址的服务照样能从 127.0.0.1 摸到。
        const LOOPBACK: u32 = u32::from_ne_bytes([127, 0, 0, 1]);
        const ANY: u32 = 0;
        let mut size: u32 = 0;
        // SAFETY: 首参 null 是尺寸查询用法：API 只向 &mut size 写所需字节数，不解引用空表指针；AF_INET/表类/保留参 0 均为合法常量组合。
        unsafe {
            GetExtendedTcpTable(
                std::ptr::null_mut(),
                &mut size,
                0,
                AF_INET,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
        }
        if size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; size as usize];
        // SAFETY: buf 按上一次查询的 size 分配，as_mut_ptr() 起恰有 size 个可写字节且调用期间存活；两次调用之间表变大时 API 返回非 0（下方已处理），不会越界写。
        let rc = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr() as *mut c_void,
                &mut size,
                0,
                AF_INET,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        // 非 0 = 两次调用之间表变大了（ERROR_INSUFFICIENT_BUFFER）：当作没查到，下一次连接还会再问。
        if rc != 0 {
            return Vec::new();
        }
        // SAFETY: rc==0 时 API 已写入表头，buf 至少含 4 字节 dwNumEntries；Vec<u8> 经 Windows 系统分配器（HeapAlloc）分配，对齐不小于 8/16 字节，满足按 u32 读取的对齐要求。
        let count = unsafe { *(buf.as_ptr() as *const u32) } as usize;
        // SAFETY: rc==0 时整张表已写入 buf：偏移 4 起是 count 行 MIB_TCPROW_OWNER_PID（全 DWORD 的 #[repr(C)] 结构，任意位模式合法）；元素数用 buf.len()/size_of 封顶，不越过缓冲。
        // SAFETY: Windows 系统分配器对齐（HeapAlloc ≥8 字节）满足 u32 对齐，add(4) 保持对齐；buf 存活覆盖 rows 的使用期。
        let rows = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().add(4) as *const MIB_TCPROW_OWNER_PID,
                count.min(buf.len() / std::mem::size_of::<MIB_TCPROW_OWNER_PID>()),
            )
        };
        rows.iter()
            .filter(|row| row.dwLocalPort as u16 == port.to_be())
            .filter(|row| row.dwLocalAddr == LOOPBACK || row.dwLocalAddr == ANY)
            .map(|row| row.dwOwningPid)
            .collect()
    }

    /// 目的：本机进程表里的「子 → 父」映射（Toolhelp32 快照）；查不到就返回空表，按「不是本产品」处理。
    fn parent_map() -> HashMap<u32, u32> {
        let mut map = HashMap::new();
        // SAFETY: PROCESSENTRY32W 全字段为整数/定长 wchar 数组，全零合法，dwSize 已按 Toolhelp 契约置为结构尺寸；Process32FirstW/NextW 只写 &mut entry；CreateToolhelp32Snapshot 失败返回 INVALID_HANDLE_VALUE（非 null），先判失败再使用，成功句柄仅在本块内用并恰好 CloseHandle 一次（失败句柄不关）。
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return map;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snapshot, &mut entry);
            while ok != 0 {
                map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                ok = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        map
    }

    /// 目的：某个进程的镜像完整路径；读不到（权限不足 / 已退出）返回 `None`。
    fn process_image(pid: u32) -> Option<PathBuf> {
        // SAFETY: handle 已判非空（OpenProcess 失败返回 null）；buf 是 1024 个 u16 的栈数组，len 初值即容量，QueryFullProcessImageNameW 成功时写入不超过 len 个 u16 并回写实际长度，故 buf[..len] 不越界；句柄恰好 CloseHandle 一次。
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 || len == 0 {
                return None;
            }
            Some(PathBuf::from(String::from_utf16_lossy(
                &buf[..len as usize],
            )))
        }
    }
}

/// 目的：宿主侧——在一个容器身份下起中继进程，把 `ports` 里每个端口接到宿主的同名端口，跑完真正的命令后返回它的退出码。
/// 约束：任何一步起不来都如实返回原因（调用方据此拒绝执行，不降级到无围栏——那等于白送整个回环）。
/// 约束：不碰 loopback 边界（豁免要管理员、机器级、覆盖全端口），字节全走句柄继承，宿主一个端口都不对外开。
pub(crate) fn run(
    sid: PSID,
    spec: &FencePlan,
    command: &str,
    ports: &[u16],
    root: Option<&Path>,
    env_keys: &[String],
) -> Result<i32, String> {
    let exe = env::current_exe().map_err(|e| format!("取本产品可执行文件路径失败：{e}"))?;
    let (in_read, in_write) = pipe()?;
    let (out_read, out_write) = pipe()?;
    // 子进程只拿「读命令」「写结果」这两端；另两端留在宿主手里，是另一端的存活信号。
    // SAFETY: in_write/out_read 是 pipe() 刚建出的有效管道句柄，本进程独占；SetHandleInformation 只改句柄标志位、无指针参数，清继承位不影响句柄有效性。
    let ok = unsafe {
        SetHandleInformation(in_write, HANDLE_FLAG_INHERIT, 0) != 0
            && SetHandleInformation(out_read, HANDLE_FLAG_INHERIT, 0) != 0
    };
    if !ok {
        // SAFETY: 四个句柄都来自上面两次成功的 pipe()，尚未被关闭；此错误路径各恰好关闭一次后立即返回，无双重关闭。
        unsafe {
            CloseHandle(in_read);
            CloseHandle(in_write);
            CloseHandle(out_read);
            CloseHandle(out_write);
        }
        return Err(format!(
            "SetHandleInformation 失败（{}）",
            std::io::Error::last_os_error()
        ));
    }
    let (shell_app, inner_cmdline, cwd) = container_command(spec, command);
    let extra = vec![
        (ENV_CMD.to_string(), inner_cmdline),
        (ENV_CWD.to_string(), cwd.to_string_lossy().into_owned()),
        (
            ENV_APP.to_string(),
            shell_app.to_string_lossy().into_owned(),
        ),
    ];
    let cmdline = format!(
        "\"{}\" {} {} {} {}",
        exe.display(),
        RELAY_FLAG,
        in_read as usize,
        out_write as usize,
        ports_arg(ports)
    );
    let spawned = spawn_in_container(
        sid,
        spec,
        root,
        &ContainerLaunch {
            command,
            app: Some(&exe),
            cmdline: &cmdline,
            cwd: &cwd,
            extra_env: &extra,
        },
        env_keys,
    );
    // 子进程那两端在宿主侧立刻放掉：留着会让自己永远等不到 EOF。
    // SAFETY: in_read/out_write 是交给子进程那两端的宿主副本，句柄有效且尚未关闭；无论 spawn 成败都在这里恰好关闭一次（子进程若已继承则持有自己的副本），宿主只保留 in_write/out_read。
    unsafe {
        CloseHandle(in_read);
        CloseHandle(out_write);
    }
    let pi = match spawned {
        Ok(pi) => pi,
        Err(e) => {
            // SAFETY: spawn 失败路径：in_write/out_read 仍有效且未关闭（子进程那两端已在上面关闭），此处各恰好关闭一次后返回错误。
            unsafe {
                CloseHandle(in_write);
                CloseHandle(out_read);
            }
            return Err(e);
        }
    };
    // SAFETY: in_write 是 CreatePipe 建出的有效写端，子进程副本已关闭、宿主独占所有权；from_raw_handle 接管后由 to_relay 负责 CloseHandle，不会双重关闭。
    let to_relay = unsafe { File::from_raw_handle(in_write as RawHandle) };
    // SAFETY: out_read 与 in_write 同源（另一根管道的读端），宿主独占所有权；接管给 from_relay 后由其统一关闭，无双重关闭。
    let from_relay = unsafe { File::from_raw_handle(out_read as RawHandle) };
    pump::<_, _, WinHost>(to_relay, from_relay, ports.to_vec());
    wait_and_reap(pi)
}

/// 目的：中继进程的入口（容器里跑）：解析宿主给的句柄与端口，起监听与真正的命令，命令退了自己也退。
pub fn relay_entry(args: &[String]) -> i32 {
    match relay_child(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("[中继] 起不来：{}", e);
            FENCE_FAILED
        }
    }
}

/// 目的：中继进程的全部动作：关掉自己管道句柄的继承 → 绑端口 → 起真正的命令 → 双向转发 → 等命令退出。
fn relay_child(args: &[String]) -> Result<i32, String> {
    let read_end = parse_handle(args, 0, "宿主→中继的读端")?;
    let write_end = parse_handle(args, 1, "中继→宿主的写端")?;
    let ports = parse_ports(args.get(2))?;
    // 这两端不能再被真正的命令继承：命令拿到管道就等于能顶替中继、自己报端口。
    for h in [read_end, write_end] {
        // SAFETY: h 是宿主经句柄继承交给本进程的有效管道端（parse_handle 已拒空值）；SetHandleInformation 只改标志位、无指针参数。
        if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(format!(
                "SetHandleInformation 失败（{}）",
                std::io::Error::last_os_error()
            ));
        }
    }
    // SAFETY: write_end 是宿主继承来的有效管道写端，宿主侧副本已关闭、本进程独占所有权；接管后由 to_host 负责关闭，不会双重关闭。
    let to_host = Arc::new(Mutex::new(unsafe {
        File::from_raw_handle(write_end as RawHandle)
    }));
    // SAFETY: read_end 是继承来的有效管道读端，本进程独占所有权；接管给 from_host 后由其统一关闭，无双重关闭。
    let mut from_host = unsafe { File::from_raw_handle(read_end as RawHandle) };
    // 先绑好端口再起命令：命令一启动就可能连过来。
    let mut listeners: Vec<(u16, TcpListener)> = Vec::new();
    for port in &ports {
        match TcpListener::bind((RELAY_ADDR, *port)) {
            Ok(l) => listeners.push((*port, l)),
            Err(e) => {
                return Err(format!(
                    "在容器里绑不上 {}:{}（{}）：这个地址端口已被占用",
                    RELAY_ADDR, port, e
                ));
            }
        }
    }
    let child = spawn_inner()?;
    let conns: Arc<Mutex<HashMap<u32, TcpStream>>> = Arc::new(Mutex::new(HashMap::new()));
    let next = Arc::new(AtomicU32::new(1));
    for (port, listener) in listeners {
        let to_host = to_host.clone();
        let conns = conns.clone();
        let next = next.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let conn = next.fetch_add(1, Ordering::Relaxed);
                let _ = stream.set_nodelay(true);
                let reader = match stream.try_clone() {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                lock(&conns).insert(conn, stream);
                // 先报端口：宿主要在**校验通过之后**才会去 dial。
                if send(&to_host, conn, KIND_OPEN, &port.to_le_bytes()).is_err() {
                    break;
                }
                let to_host = to_host.clone();
                let conns = conns.clone();
                std::thread::spawn(move || {
                    let mut reader = reader;
                    let mut buf = [0u8; 16 * 1024];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                if send(&to_host, conn, KIND_DATA, &buf[..n]).is_err() {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    lock(&conns).remove(&conn);
                    let _ = send(&to_host, conn, KIND_CLOSE, &[]);
                });
            }
        });
    }
    // 宿主回来的字节：按 conn 写回容器侧的 socket；CLOSE / REFUSE 就是收尾。
    std::thread::spawn(move || {
        while let Ok(Some((conn, kind, payload))) = read_frame(&mut from_host) {
            match kind {
                KIND_DATA => {
                    let mut map = lock(&conns);
                    if let Some(stream) = map.get_mut(&conn) {
                        let _ = stream.write_all(&payload);
                    }
                }
                KIND_CLOSE | KIND_REFUSE => {
                    if let Some(stream) = lock(&conns).remove(&conn) {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                }
                _ => {}
            }
        }
    });
    let mut code: u32 = FENCE_FAILED as u32;
    // SAFETY: child 来自 spawn_inner 成功的 CreateProcessW，两个句柄本进程独占且未关闭；WaitForSingleObject/GetExitCodeProcess 只读进程状态，&mut code 为本地 out 参数；两个 CloseHandle 各恰好一次。
    unsafe {
        WaitForSingleObject(child.hProcess, INFINITE);
        GetExitCodeProcess(child.hProcess, &mut code);
        CloseHandle(child.hThread);
        CloseHandle(child.hProcess);
    }
    Ok(code as i32)
}

/// 目的：把真正的命令起在容器里（子进程原样继承容器令牌——它仍在围栏内，只 stdio 继承中继的）。
fn spawn_inner() -> Result<PROCESS_INFORMATION, String> {
    let app = env::var(ENV_APP).ok_or_else(|| format!("缺环境变量 {}", ENV_APP))?;
    let cmdline = env::var(ENV_CMD).ok_or_else(|| format!("缺环境变量 {}", ENV_CMD))?;
    let cwd = env::var(ENV_CWD).ok_or_else(|| format!("缺环境变量 {}", ENV_CWD))?;
    let mut line: Vec<u16> = std::ffi::OsStr::new(&cmdline)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let app_wide = to_wide(Path::new(&app));
    let cwd_wide = to_wide(Path::new(&cwd));
    // SAFETY: STARTUPINFOW 全字段为整数/句柄，全零是合法初始值；cb、dwFlags 与三个标准句柄随后显式赋值。
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    si.dwFlags = STARTF_USESTDHANDLES;
    // SAFETY: GetStdHandle 只收常量标识、无指针参数；返回的句柄值原样写入 si，不发生解引用。
    unsafe {
        si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    }
    // SAFETY: PROCESS_INFORMATION 全字段为句柄/整数，全零合法；成功时由 CreateProcessW 完整填充，失败路径不读取。
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // 环境块给 null：命令原样继承中继的环境（它就是围栏的白名单，不必再拼一遍）。
    // SAFETY: app_wide/line/cwd_wide 均为补 NUL 的 UTF-16 缓冲且活到调用结束，line 给可写指针；标志 0 用普通 STARTUPINFOW（cb 已置），环境 null 表继承父环境，&mut pi 为本地 out 参数。
    let created = unsafe {
        CreateProcessW(
            app_wide.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            0,
            std::ptr::null(),
            cwd_wide.as_ptr(),
            &si,
            &mut pi,
        )
    };
    if created == 0 {
        return Err(format!(
            "CreateProcessW 失败（{}）：{}",
            std::io::Error::last_os_error(),
            cmdline
        ));
    }
    Ok(pi)
}

/// 目的：一对匿名管道（两端都可继承；调用方自己决定哪端不给子进程）。
fn pipe() -> Result<(HANDLE, HANDLE), String> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    let mut read: HANDLE = std::ptr::null_mut();
    let mut write: HANDLE = std::ptr::null_mut();
    // SAFETY: sa 的 nLength 取结构尺寸、安全描述符 null 表示默认（文档用法）；&mut read/&mut write 是本地 out 参数，nSize=0 取系统默认缓冲；成功时两个句柄归本函数所有。
    if unsafe { CreatePipe(&mut read, &mut write, &sa, 0) } == 0 {
        return Err(format!(
            "CreatePipe 失败（{}）",
            std::io::Error::last_os_error()
        ));
    }
    Ok((read, write))
}

fn to_wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn parse_handle(args: &[String], index: usize, what: &str) -> Result<HANDLE, String> {
    let text = args
        .get(index)
        .ok_or_else(|| format!("缺 {}（内部协议，参数由宿主给）", what))?;
    let value: usize = text
        .parse()
        .map_err(|_| format!("{} 不是句柄号：{}", what, text))?;
    if value == 0 {
        return Err(format!("{} 是空句柄", what));
    }
    Ok(value as HANDLE)
}

#[cfg(test)]
mod tests {
    use super::WinHost;
    use crate::kernel::detail::container::relay::{RELAY_ADDR, same_executable, served_by_product};

    /// 目的：**产品端口一律拒**的判据本体：查本机监听者是哪个进程、再沿父进程链认归属，
    ///   不维护静态黑名单（端口会漂移：转录中心 3081 默认、QGA 随机、SMB 助手 45678）。
    ///   约束：这条只在真机上说得清（要读系统 TCP 表），所以断言的是"自己进程在听的端口算产品的"。
    #[test]
    fn a_port_listened_by_this_process_belongs_to_the_product() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占一个回环端口");
        let port = listener.local_addr().expect("取端口").port();
        assert!(
            served_by_product::<WinHost>(port, std::process::id()),
            "自己进程在听的端口要认成产品的，否则产品端口会被放行"
        );
        drop(listener);
        assert!(
            !served_by_product::<WinHost>(port, std::process::id()),
            "没人听的端口不该算产品的"
        );
    }

    /// 目的：盖住「用户另起了一个产品实例」——它不在本进程树里，但跑的是同一个可执行文件，控制面一样不该被摸到。
    #[test]
    fn the_product_executable_counts_as_the_product_wherever_it_runs() {
        assert!(
            same_executable::<WinHost>(std::process::id()),
            "本进程自己跑的就是产品这个可执行文件"
        );
    }

    /// 目的：**回归**——中继自己在容器里绑 127.0.0.2:<端口>，它与宿主 127.0.0.1:<端口>
    ///   在 TCP 表里同端口号；只按端口判就会把中继自己认成「产品在听」，每条合法连接都被拒。
    #[test]
    fn a_relay_listener_on_the_other_loopback_address_is_not_a_product_port() {
        let relay = match std::net::TcpListener::bind((RELAY_ADDR, 0)) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[单元] 本机绑不上 {}，跳过：{}", RELAY_ADDR, e);
                return;
            }
        };
        let port = relay.local_addr().expect("取端口").port();
        assert!(
            !served_by_product::<WinHost>(port, std::process::id()),
            "中继自己那条 127.0.0.2 监听不能算成产品端口，否则合法连接全被拒"
        );
    }
}
