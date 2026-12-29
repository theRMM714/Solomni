//! 目的：Linux 的容器面——给一次执行新建 netns（里面只有回环），把清单内的宿主回环端口沿继承来的 socket 交给宿主中继。
//! 管：进命名空间（先试裸 `CLONE_NEWNET`，没特权再叠 `CLONE_NEWUSER` 并写一次 id 映射）、拉起回环、能力清零、
//!   中继进程（绑 `127.0.0.2:<端口>`、起真正的命令、按帧双向转发）、Linux 的宿主事实（`/proc/net/tcp`、`/proc/*/fd`、`/proc/*/stat`、`/proc/*/exe`）。
//! 不管：帧协议与端口归属判据（在 `crates/kernel/src/kernel/detail/container/relay.rs`）、Landlock 规则的构造（在
//!   `crates/kernel/src/kernel/detail/confine/linux.rs`——本模块只在子进程里应用宿主交下来的 ruleset fd）、`net=Off` 用的 seccomp 断网、
//!   端口清单从哪来（tools 的 `shell.local_ports`）。
//! 联动：`confine::linux` 在 `net` 是 `Local` 时调 `run_relay`；`local_relay()` 的答案经 `confine::job` 决定拒绝还是执行；
//!   `src/entry/args.rs` 把 `--fence-relay` 分派到 `relay_entry`。

use super::relay::{
    ENV_CMD, ENV_CWD, HostFacts, KIND_CLOSE, KIND_DATA, KIND_OPEN, KIND_REFUSE, RELAY_ADDR, lock,
    parse_ports, ports_arg, pump, read_frame, send,
};
use crate::kernel::contracts::fence::{FENCE_FAILED, FencePlan};
use crate::kernel::detail::io::env;
use crate::kernel::detail::launch::shell_command;
use std::collections::HashMap;
use std::ffi::CString;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// 目的：`ioctl(SIOCSIFFLAGS)`——`libc` 只在部分目标上导出它，这里按 UAPI 的值自己给。
const SIOCSIFFLAGS: libc::c_ulong = 0x8914;
/// 目的：新 netns 里的 `lo` 默认 DOWN，不拉起就连不上任何回环地址。
const IFF_UP: i16 = 1;

/// 目的：`pre_exec` 只能把 errno 传回父进程（std 的形状），所以每一步失败编一个不与真实 errno 重叠的码，父进程再翻译成人话。
const ERR_BASE: i32 = 4600;
const ERR_UNSHARE: i32 = ERR_BASE + 1;
const ERR_SETGROUPS: i32 = ERR_BASE + 2;
const ERR_GID_MAP: i32 = ERR_BASE + 3;
const ERR_UID_MAP: i32 = ERR_BASE + 4;
const ERR_LOOPBACK: i32 = ERR_BASE + 5;
const ERR_NO_NEW_PRIVS: i32 = ERR_BASE + 6;
const ERR_LANDLOCK: i32 = ERR_BASE + 7;

/// 目的：进命名空间要在 fork **之前**备好的东西：写路径的 C 串与映射文本。
/// 约束：`pre_exec` 里不许分配（父进程可能已有多线程）；这些值全部在父线程算完再 move 进闭包。
struct NetnsPre {
    path_setgroups: CString,
    path_gid_map: CString,
    path_uid_map: CString,
    deny: Vec<u8>,
    gid_map: Vec<u8>,
    uid_map: Vec<u8>,
}

/// 目的：备好进命名空间要写的文本。
/// 约束：uid/gid 必须在 `unshare` **之前**读——进了新 user namespace 之后 `geteuid()` 回的是未映射的溢出号（65534），
///   拿它写映射一定被拒；映射本身**写一次**即定，失败不能重试。
fn netns_prep() -> NetnsPre {
    // SAFETY: geteuid 是无参纯查询系统调用，不接收指针、不写内存、恒成功；libc 将全部 extern 函数声明为 unsafe，此处无额外前提。
    let uid = unsafe { libc::geteuid() };
    // SAFETY: getegid 同 geteuid：无参纯查询，不触碰指针与共享状态，恒成功；unsafe 仅因 libc 的 extern 声明。
    let gid = unsafe { libc::getegid() };
    NetnsPre {
        path_setgroups: cstr("/proc/self/setgroups"),
        path_gid_map: cstr("/proc/self/gid_map"),
        path_uid_map: cstr("/proc/self/uid_map"),
        deny: b"deny".to_vec(),
        gid_map: format!("0 {gid} 1\n").into_bytes(),
        uid_map: format!("0 {uid} 1\n").into_bytes(),
    }
}

fn cstr(text: &str) -> CString {
    CString::new(text).expect("静态路径里没有 NUL")
}

/// 目的：进入隔离的网络命名空间并把回环拉起来（能力自检与 `pre_exec` 共用这一条路径）。
/// 参数：`pre` = 预先备好的写入路径与映射文本。
/// 返回：`None` = 本进程已在新 netns 里且回环可连；`Some(码)` = 哪一步失败（父进程按 `explain` 翻译）。
/// 约束：只做系统调用，不分配、不加锁。
/// 错误：先试裸 `CLONE_NEWNET`（有 `CAP_SYS_ADMIN` 时不必动身份，uid 原样保留），被拒才叠 `CLONE_NEWUSER`。
fn enter_netns(pre: &NetnsPre) -> Option<i32> {
    // SAFETY: unshare 只接收整数标志、无指针参数，失败仅返回 -1 并置 errno；只改变本进程的命名空间归属，无内存安全前提。
    let only_net = unsafe { libc::unshare(libc::CLONE_NEWNET) } == 0;
    // SAFETY: unshare 无指针参数；CLONE_NEWUSER 要求调用进程单线程——enter_netns 只在 fork 出的子进程或 pre_exec（fork 后 exec 前）里调用，满足该不变量。
    if !only_net && unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) } != 0 {
        return Some(ERR_UNSHARE);
    }
    if !only_net {
        // 内核要求：不先 `setgroups=deny`，`gid_map` 一律拒写——这一步的错误绝不能吞。
        if write_proc(&pre.path_setgroups, &pre.deny).is_err() {
            return Some(ERR_SETGROUPS);
        }
        if write_proc(&pre.path_gid_map, &pre.gid_map).is_err() {
            return Some(ERR_GID_MAP);
        }
        if write_proc(&pre.path_uid_map, &pre.uid_map).is_err() {
            return Some(ERR_UID_MAP);
        }
    }
    if loopback_up().is_err() {
        return Some(ERR_LOOPBACK);
    }
    None
}

/// 目的：写一个只允许写一次的 proc 文件（`setgroups` / `uid_map` / `gid_map`），只用系统调用。
fn write_proc(path: &CString, text: &[u8]) -> Result<(), std::io::Error> {
    // SAFETY: path 是存活的 CString，as_ptr() 给出以 NUL 结尾的有效 C 串指针，借用保证调用期间不被释放；O_WRONLY|O_CLOEXEC 不含 O_CREAT，第三参 mode 被内核忽略；返回的 fd 由本函数独占管理。
    let fd = unsafe {
        libc::open(
            path.as_ptr(),
            libc::O_WRONLY | libc::O_CLOEXEC,
            0 as libc::c_int,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut off = 0usize;
    while off < text.len() {
        // SAFETY: fd 是上方 open 成功且尚未关闭的描述符；循环条件保证 off < text.len()，text[off..].as_ptr() 起恰有 text.len()-off 个可读字节，切片存活覆盖整个调用。
        let n = unsafe { libc::write(fd, text[off..].as_ptr() as *const _, text.len() - off) };
        if n <= 0 {
            let err = std::io::Error::last_os_error();
            // SAFETY: fd 由本函数 open 独占持有，这是错误路径上唯一一次关闭；关闭后立即返回，不再使用该 fd。
            unsafe { libc::close(fd) };
            return Err(err);
        }
        off += n as usize;
    }
    // SAFETY: 写入循环已结束，fd 仍由本函数独占持有且未关闭；这是成功路径上唯一一次关闭，此后不再使用。
    unsafe { libc::close(fd) };
    Ok(())
}

/// 目的：完整 `struct ifreq` 缓冲（40 字节）：内核按 sizeof(ifreq) 拷贝，须给足；只用接口名与 flags 两项。
#[repr(C)]
struct LoopbackReq {
    name: [u8; 16],
    flags: i16,
    _pad: [u8; 22],
}
const _: () = assert!(std::mem::size_of::<LoopbackReq>() == 40);

/// 目的：把 `lo` 拉起——用原生 `ioctl`，不依赖 `ip` 之类外部程序（发行版要求开箱即用）。
fn loopback_up() -> Result<(), std::io::Error> {
    let sock = std::net::UdpSocket::bind(("0.0.0.0", 0))?;
    let mut req = LoopbackReq {
        name: [0u8; 16],
        flags: IFF_UP,
        _pad: [0u8; 22],
    };
    req.name[0] = b'l';
    req.name[1] = b'o';
    // SAFETY: sock 是存活 UdpSocket 的有效 fd；req 为 #[repr(C)] 的 40 字节栈对象（尺寸断言钉死），
    //   与内核 sizeof(struct ifreq)=40 一致，name[16]+flags(i16) 落在 ifr_name/ifr_flags 偏移；
    //   sock_do_ioctl 的 copy_from_user 读 40 字节完全落在本对象内，无越界；SIOCSIFFLAGS 只解释 name+flags。
    if unsafe { libc::ioctl(sock.as_raw_fd(), SIOCSIFFLAGS, &mut req) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// 目的：`struct __user_cap_*_struct` 的最小形状（`libc` 没导出 gnu 目标的 `capset` 类型）。
#[repr(C)]
struct CapHeader {
    version: u32,
    pid: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CapData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

/// 目的：`_LINUX_CAPABILITY_VERSION_3`（64 位能力集分两段传）。
const CAP_VERSION_3: u32 = 0x2008_0522;

/// 目的：丢掉新 user namespace 里那身能力（拉起回环、绑完端口之后调用）。
/// 约束：uid 仍是 0（映射回宿主是它自己那个 uid），但有效集清空——再建命名空间与特权网络配置都会被拒，
///   而 bind / connect 不受影响（它们不需要能力）。
fn drop_capabilities() -> Result<(), std::io::Error> {
    let header = CapHeader {
        version: CAP_VERSION_3,
        pid: 0,
    };
    let zero = CapData {
        effective: 0,
        permitted: 0,
        inheritable: 0,
    };
    let data = [zero, zero];
    // SAFETY: SYS_capset 按 _LINUX_CAPABILITY_VERSION_3 契约读 8 字节 header 与 2 段各 12 字节 data；CapHeader/CapData 均 #[repr(C)] 且字段与 UAPI 的 __user_cap_header_struct/__user_cap_data_struct 一一对应，version=V3、pid=0 指本线程；两个栈对象调用期间存活、按 u32 对齐，data 恰为 2 元素数组。
    let rc = unsafe { libc::syscall(libc::SYS_capset, &header as *const CapHeader, data.as_ptr()) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// 目的：本平台能不能落 `NetPolicy::Local`——能不能建出 netns 并把回环拉起（结果缓存，只探一次）。
/// 约束：自检走与真实执行同一条 `enter_netns`，否则「自检说行、真跑不行」会漏；
///   探针在 fork 出来的子进程里做——父进程可能已有多线程，而 `CLONE_NEWUSER` 只许单线程进程创建。
/// 返回：`false` = 本机落不出去；调用方（`confine::job`）据此拒绝执行，不降级成回环全通。
pub(crate) fn relay_available() -> bool {
    static EFFECTIVE: OnceLock<bool> = OnceLock::new();
    *EFFECTIVE.get_or_init(probe_netns)
}

/// 目的：在子进程里试一次「建 netns + 拉起回环」，用退出码回结论（不碰本进程的任何状态）。
fn probe_netns() -> bool {
    let pre = netns_prep();
    // SAFETY: fork 无参数；本进程可能多线程，子进程只带调用线程——下方子分支只做系统调用并 _exit，不分配、不加锁、不跑析构，满足 fork 后子进程的执行约束。
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        // fork 之后只做系统调用：失败一律 _exit，不走 Rust 的析构与分配。
        if enter_netns(&pre).is_some() {
            // SAFETY: _exit 是裸终止系统调用，不跑 atexit/析构、不刷缓冲；在 fork 子进程里用它退出正是为避免触碰父进程共享状态。
            unsafe { libc::_exit(0) };
        }
        // SAFETY: 同 _exit(0)：裸终止系统调用，子进程里不跑析构与 atexit，直接带退出码结束。
        unsafe { libc::_exit(1) };
    }
    if pid < 0 {
        return false;
    }
    let mut status: i32 = 0;
    // SAFETY: pid 是本函数 fork 出的子进程号（pid<0 已提前返回，pid==0 是子进程分支不会到此）；&mut status 指向存活的本地 i32，waitpid 只向它写退出状态。
    unsafe {
        libc::waitpid(pid, &mut status, 0);
    }
    libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 1
}

/// 目的：把 `pre_exec` 传回来的码翻译成人话（只有本模块 produced 的码才翻，其余原样交出）。
fn explain(err: &std::io::Error) -> String {
    let text = match err.raw_os_error() {
        Some(ERR_UNSHARE) => "unshare 建不出命名空间（本机不允许非特权 user namespace）",
        Some(ERR_SETGROUPS) => "写 setgroups=deny 失败",
        Some(ERR_GID_MAP) => "写 gid_map 失败",
        Some(ERR_UID_MAP) => "写 uid_map 失败",
        Some(ERR_LOOPBACK) => "拉起回环失败",
        Some(ERR_NO_NEW_PRIVS) => "prctl(PR_SET_NO_NEW_PRIVS) 失败",
        Some(ERR_LANDLOCK) => "应用文件系统围栏失败",
        Some(code) if code >= ERR_BASE => "命名空间准备失败",
        _ => return format!("{}", err),
    };
    format!("{}（{}）", text, err)
}

/// 目的：宿主侧——起容器内的中继，把 `ports` 里每个端口接到宿主的同名端口，返回真正的命令的退出码。
/// 参数：`ruleset_fd` = 宿主已装好规则的 Landlock ruleset；`None` = 本机落不上文件系统围栏（由调用方按降级结论决定）。
///   这个 fd 只在子进程里被应用一次：`pre_exec` 里 `landlock_restrict_self` 之后由 `execve` 关掉，命令继承不到。
/// 返回：命令退出码；任何一步起不来都是 `Err`。
/// 约束：起不来必须由调用方**拒绝执行**——退回「在宿主命名空间里跑」等于白送整个回环。
pub(crate) fn run_relay(
    plan: &FencePlan,
    command: &str,
    ports: &[u16],
    ruleset_fd: Option<RawFd>,
) -> Result<i32, String> {
    let exe = env::current_exe().map_err(|e| format!("取本产品可执行文件路径失败：{e}"))?;
    let (to_relay, relay_read) = UnixStream::pair().map_err(|e| format!("建中继管道失败：{e}"))?;
    let (relay_write, from_relay) =
        UnixStream::pair().map_err(|e| format!("建中继管道失败：{e}"))?;
    let in_fd = relay_read.as_raw_fd();
    let out_fd = relay_write.as_raw_fd();
    let pre = netns_prep();
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg(super::RELAY_FLAG)
        .arg(in_fd.to_string())
        .arg(out_fd.to_string())
        .arg(ports_arg(ports))
        .env(ENV_CMD, command)
        .env(ENV_CWD, &plan.cwd);
    // SAFETY: pre_exec 闭包在 fork 后 exec 前的子进程里执行，须 async-signal-safe：闭包内只有 prctl/fcntl/open/write/close/unshare/ioctl/syscall 等裸系统调用（enter_netns 及其内部只走系统调用，见其约束），不分配、不加锁、不 panic。
    // SAFETY: in_fd/out_fd 对应的 UnixStream 在父进程活到 spawn 之后，闭包执行期间两端有效；pre 与 ruleset_fd 按值 move 进闭包，无借用悬挂。
    unsafe {
        cmd.pre_exec(move || {
            // 守门进程一死中继跟着死：别留一个占着 netns 的孤儿。
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
            // 这两端要跨 execve 活着（std 建的 socket 带 CLOEXEC）；中继会在起命令前把它们设回去。
            libc::fcntl(in_fd, libc::F_SETFD, 0);
            libc::fcntl(out_fd, libc::F_SETFD, 0);
            if let Some(code) = enter_netns(&pre) {
                return Err(std::io::Error::from_raw_os_error(code));
            }
            if let Some(fd) = ruleset_fd {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(std::io::Error::from_raw_os_error(ERR_NO_NEW_PRIVS));
                }
                if libc::syscall(libc::SYS_landlock_restrict_self, fd, 0) != 0 {
                    return Err(std::io::Error::from_raw_os_error(ERR_LANDLOCK));
                }
            }
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Err(explain(&e)),
    };
    // 孩子那两端在宿主侧立刻放掉：留着宿主自己就永远等不到 EOF（转发线程会挂死）。
    drop(relay_read);
    drop(relay_write);
    pump::<UnixStream, UnixStream, LinuxHost>(to_relay, from_relay, ports.to_vec());
    match child.wait() {
        Ok(st) => Ok(st.code().unwrap_or(FENCE_FAILED)),
        Err(e) => Err(format!("等中继进程退出失败：{}", e)),
    }
}

/// 目的：中继进程的入口（在容器里跑）：解析宿主给的 fd 与端口，起监听与真正的命令，命令退了自己也退。
pub fn relay_entry(args: &[String]) -> i32 {
    match relay_child(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("[中继] 起不来：{}", e);
            FENCE_FAILED
        }
    }
}

/// 目的：中继进程的全部动作：关掉管道 fd 的可继承性 → 绑端口 → 丢能力 → 起命令 → 双向转发 → 等命令退出。
fn relay_child(args: &[String]) -> Result<i32, String> {
    let in_fd = parse_fd(args, 0, "宿主→中继的读端")?;
    let out_fd = parse_fd(args, 1, "中继→宿主的写端")?;
    let ports = parse_ports(args.get(2))?;
    // 这两端不能被真正的命令继承：命令拿到管道就等于能顶替中继、自己报端口。
    for fd in [in_fd, out_fd] {
        // SAFETY: fd 是宿主经 execve 继承来的管道端（宿主在 pre_exec 里已清 CLOEXEC），在本进程里是有效打开的描述符；fcntl(F_SETFD) 只改该 fd 标志位，无指针参数。
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return Err(format!(
                "fcntl(F_SETFD) 失败（{}）",
                std::io::Error::last_os_error()
            ));
        }
    }
    // SAFETY: in_fd 是宿主 UnixStream::pair 建出、经 execve 继承的 socket 端；宿主侧已在 spawn 后 drop 自己的副本，本进程独占所有权，from_raw_fd 接管后由 from_host 负责关闭，不会双重关闭。
    let mut from_host = unsafe { UnixStream::from_raw_fd(in_fd) };
    // SAFETY: out_fd 与 in_fd 同源（宿主 UnixStream::pair 的另一端），继承后本进程独占所有权；接管给 to_host 后由其统一关闭，无双重关闭。
    let to_host = Arc::new(Mutex::new(unsafe { UnixStream::from_raw_fd(out_fd) }));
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
    // 绑完端口才丢能力：清单里可能有特权端口（<1024），绑那一步还要 `CAP_NET_BIND_SERVICE`。
    drop_capabilities().map_err(|e| format!("丢能力失败：{}", e))?;
    let mut child = spawn_inner()?;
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
    match child.wait() {
        Ok(st) => Ok(st.code().unwrap_or(FENCE_FAILED)),
        Err(_) => Ok(FENCE_FAILED),
    }
}

/// 目的：把真正的命令起在容器里（继承本进程的 netns、已应用的文件系统围栏与已清零的能力；stdio 沿用中继的）。
fn spawn_inner() -> Result<std::process::Child, String> {
    let script = env::var(ENV_CMD).ok_or_else(|| format!("缺环境变量 {}", ENV_CMD))?;
    let cwd = env::var(ENV_CWD).ok_or_else(|| format!("缺环境变量 {}", ENV_CWD))?;
    let mut cmd = shell_command(&script);
    cmd.current_dir(Path::new(&cwd));
    // 中继一死命令跟着死：别让它在容器里变成孤儿。
    // SAFETY: pre_exec 闭包在 fork 后 exec 前执行，须 async-signal-safe；闭包只调 prctl(PR_SET_PDEATHSIG) 这一个裸系统调用，不分配、不加锁、不 panic。
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
            Ok(())
        });
    }
    cmd.spawn().map_err(|e| format!("起命令失败：{}", e))
}

fn parse_fd(args: &[String], index: usize, what: &str) -> Result<RawFd, String> {
    let text = args
        .get(index)
        .ok_or_else(|| format!("缺 {}（内部协议，参数由宿主给）", what))?;
    let value: RawFd = text
        .parse()
        .map_err(|_| format!("{} 不是 fd 号：{}", what, text))?;
    if value < 0 {
        return Err(format!("{} 是非法 fd：{}", what, value));
    }
    Ok(value)
}

/// 目的：Linux 给共享判据补的三样宿主事实——全部从 `/proc` 读，不引额外依赖、不要求特权。
pub(crate) struct LinuxHost;

impl HostFacts for LinuxHost {
    /// 目的：本机**从回环可达**地监听这个端口的进程号；查不到就当作没人听。
    /// 约束：TCP 表只给 inode，不给 pid，所以要再走一遍 `/proc/<pid>/fd`；
    ///   读不到别人的 fd（权限不足）就当那个进程没在听——判定失败只能更宽松，不能把用户自己的服务拒掉。
    fn listening_pids(port: u16) -> Vec<u32> {
        let inodes = listening_inodes(port);
        if inodes.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<u32> = Vec::new();
        let Ok(procs) = std::fs::read_dir("/proc") else {
            return out;
        };
        for entry in procs.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            let hit = fds.flatten().any(|fd| {
                std::fs::read_link(fd.path())
                    .map(|t| inodes.contains(&socket_inode(&t.to_string_lossy())))
                    .unwrap_or(false)
            });
            if hit {
                out.push(pid);
            }
        }
        out
    }

    /// 目的：`/proc/<pid>/stat` 里的「子 → 父」表；读不到的进程不进表（按「不在本产品进程树里」处理）。
    fn parent_map() -> HashMap<u32, u32> {
        let mut map = HashMap::new();
        let Ok(procs) = std::fs::read_dir("/proc") else {
            return map;
        };
        for entry in procs.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if let Some(ppid) = parent_of(pid) {
                map.insert(pid, ppid);
            }
        }
        map
    }

    /// 目的：进程镜像的完整路径（`/proc/<pid>/exe` 是符号链接）；读不到（权限不足 / 已退出）返回 `None`。
    fn process_image(pid: u32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{}/exe", pid)).ok()
    }
}

/// 目的：`/proc/net/tcp` 与 `/proc/net/tcp6` 里这个端口的 LISTEN 行的 socket inode 号。
fn listening_inodes(port: u16) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 10 || cols[3] != "0A" {
                continue;
            }
            let Some((addr, hex)) = cols[1].split_once(':') else {
                continue;
            };
            if u16::from_str_radix(hex, 16).ok() != Some(port) {
                continue;
            }
            if !reachable_from_loopback(addr) || cols[9].parse::<u64>().is_err() {
                continue;
            }
            out.push(cols[9].parse::<u64>().unwrap_or(0));
        }
    }
    out
}

/// 目的：这条本地地址是不是「从回环摸得到」的那一类。
/// 约束：`/proc/net/tcp` 的地址是**按字节反写的十六进制**：IPv4 的 `127.0.0.1` 写成 `0100007F`、
///   `0.0.0.0` 写成 `00000000`；IPv6 的 `::1` 是每四字节一组反写、`::` 全零。
fn reachable_from_loopback(addr: &str) -> bool {
    matches!(addr, "0100007F" | "00000000")
        || addr.eq_ignore_ascii_case("00000000000000000000000001000000")
        || addr.chars().all(|c| c == '0')
}

/// 目的：从 `/proc/<pid>/fd/<n>` 的链接目标里取 socket inode；不是 socket 就给一个永不匹配的哨兵值。
fn socket_inode(target: &str) -> u64 {
    let Some(rest) = target.strip_prefix("socket:[") else {
        return u64::MAX;
    };
    rest.strip_suffix(']')
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX)
}

/// 目的：某个进程的父进程号；`/proc/<pid>/stat` 的第二个字段是带括号的命令名、可能含空格，所以从最后一个 `)` 之后数起。
fn parent_of(pid: u32) -> Option<u32> {
    let text = std::fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
    let tail = text.rfind(')')?;
    text[tail + 1..].split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::detail::container::relay::{same_executable, served_by_product};

    /// 目的：`/proc/net/tcp` 的地址筛法——回环可达的两种 IPv4 与 IPv6 形态要认，别的一律不认。
    #[test]
    fn only_loopback_reachable_addresses_count() {
        assert!(reachable_from_loopback("0100007F"));
        assert!(reachable_from_loopback("00000000"));
        assert!(reachable_from_loopback("00000000000000000000000001000000"));
        assert!(reachable_from_loopback("00000000000000000000000000000000"));
        assert!(!reachable_from_loopback("0100007F000000000000000000000000"));
        assert!(!reachable_from_loopback("0101A8C0"));
    }

    /// 目的：fd 链接目标只有 socket 形态才解析出 inode；其它（普通文件、管道）给永不匹配的哨兵。
    #[test]
    fn only_socket_links_yield_an_inode() {
        assert_eq!(socket_inode("socket:[4242]"), 4242);
        assert_eq!(socket_inode("/dev/null"), u64::MAX);
        assert_eq!(socket_inode("pipe:[1]"), u64::MAX);
        assert_eq!(socket_inode("socket:[]"), u64::MAX);
    }

    /// 目的：`parent_of` 要按最后一个 `)` 之后数——命令名带空格也不许错位（这是 `/proc/pid/stat` 的经典坑）。
    #[test]
    fn parent_of_agrees_with_the_kernel_getppid() {
        let me = std::process::id();
        // SAFETY: getppid 是无参纯查询系统调用，只读本进程父进程号，无指针与内存副作用。
        assert_eq!(parent_of(me), Some(unsafe { libc::getppid() } as u32));
    }

    /// 目的：本进程在 `127.0.0.1` 上的监听要能被查出来（判据要能落到真实 pid 上，否则产品端口永远判不出）。
    #[test]
    fn a_loopback_listener_of_this_process_is_found() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占一个回环端口");
        let port = l.local_addr().expect("取端口").port();
        assert!(
            LinuxHost::listening_pids(port).contains(&std::process::id()),
            "自己进程在听的回环端口要查得到"
        );
    }

    /// 目的：中继在容器里绑的是 `127.0.0.2:<端口>`；按地址筛之后，它不能被算成「产品在听」。
    /// 约束：这条与 Windows 侧同名用例钉同一件事——只按端口号判会把中继自己认成产品，合法连接全被拒。
    #[test]
    fn a_listener_on_the_other_loopback_address_is_not_a_product_port() {
        let Ok(relay) = std::net::TcpListener::bind((RELAY_ADDR, 0)) else {
            eprintln!("[单元] 本机绑不上 {}，跳过", RELAY_ADDR);
            return;
        };
        let port = relay.local_addr().expect("取端口").port();
        assert!(
            !LinuxHost::listening_pids(port).contains(&std::process::id()),
            "127.0.0.2 上的监听不是从宿主回环可达的产品端口"
        );
    }

    /// 目的：`netns_prep` 读到的必须是**本进程真实**的 euid/egid（进了新命名空间之后这两个值会变成溢出号）。
    #[test]
    fn the_map_texts_use_the_real_ids() {
        let pre = netns_prep();
        // SAFETY: geteuid 是无参纯查询系统调用，不触碰指针与共享状态，恒成功；unsafe 仅因 libc 的 extern 声明。
        let uid = unsafe { libc::geteuid() };
        // SAFETY: getegid 同 geteuid：无参纯查询，恒成功，无内存安全前提。
        let gid = unsafe { libc::getegid() };
        assert_eq!(pre.uid_map, format!("0 {uid} 1\n").into_bytes());
        assert_eq!(pre.gid_map, format!("0 {gid} 1\n").into_bytes());
        assert_ne!(
            String::from_utf8_lossy(&pre.uid_map).as_bytes()[2],
            255,
            "映射里不许是未映射的溢出号"
        );
    }

    /// 目的：本进程的监听按判据算产品端口（与 Windows 侧同名用例同一条判据，走真实的 `/proc`）。
    #[test]
    fn a_port_listened_by_this_process_belongs_to_the_product() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占一个回环端口");
        let port = l.local_addr().expect("取端口").port();
        assert!(
            served_by_product::<LinuxHost>(port, std::process::id()),
            "自己进程在听的端口要认成产品的，否则产品端口会被放行"
        );
        drop(l);
        assert!(
            !served_by_product::<LinuxHost>(port, std::process::id()),
            "没人听的端口不该算产品的"
        );
    }

    /// 目的：跑的是本产品可执行文件的进程，即使不在本进程树里，也算产品端口（用户另起的一个实例同样拒）。
    #[test]
    fn the_product_executable_counts_as_the_product_wherever_it_runs() {
        assert!(same_executable::<LinuxHost>(std::process::id()));
    }

    /// 目的：中继的入口参数缺一样就起不来，不能拿默认值凑（凑出来的「能用」是假象）。
    #[test]
    fn the_relay_arguments_are_all_mandatory() {
        let good = vec!["3".to_string(), "4".to_string(), "80,443".to_string()];
        assert_eq!(parse_fd(&good, 0, "x").expect("合法 fd"), 3);
        assert!(parse_fd(&good, 3, "x").is_err());
        assert!(parse_fd(&["-1".to_string()], 0, "x").is_err());
        assert!(parse_fd(&["fd".to_string()], 0, "x").is_err());
    }

    /// 目的：解释器只翻译本模块编出的码，其它 errno 原样交出（不掩盖真实原因）。
    #[test]
    fn explained_codes_do_not_swallow_real_errors() {
        let mine = explain(&std::io::Error::from_raw_os_error(ERR_UID_MAP));
        assert!(mine.contains("uid_map"), "本模块的码要翻译成人话：{}", mine);
        // 判据只认错误码，不认文案（Display 是本地化的）。
        let foreign = explain(&std::io::Error::from_raw_os_error(libc::EPERM));
        assert!(
            foreign.contains(&format!("os error {}", libc::EPERM)),
            "真实 errno 要原样交出去：{}",
            foreign
        );
    }
}
