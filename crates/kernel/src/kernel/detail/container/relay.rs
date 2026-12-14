//! 目的：回环中继的**平台无关**部分——帧协议、宿主侧转发骨架、「这个端口是不是本产品自己在听」的判据。
//! 管：帧的编解码与边界（`HEAD_LEN` / `MAX_FRAME`）；宿主侧按帧分发与真正 dial 前的两道校验（端口清单 + 非产品端口）；
//!   端口归属判据——「监听者的 pid 落在本产品进程树里，或它跑的就是本产品这个可执行文件」，不维护端口表；
//!   中继进程要读的三份事实的变量名（命令行 / cwd / 系统 shell）、端口清单的解析与拼装。
//! 不管：容器身份与在容器里拉起进程（Windows 在 `crates/kernel/src/kernel/detail/container/windows.rs`）、
//!   句柄或 fd 怎么跨进程传（各平台后端自己实现）、围栏本身（在 `crates/kernel/src/kernel/detail/confine/`）、
//!   端口清单从哪来（在 tools 的 `shell.local_ports`）、宿主回环上有哪些产品端口（现查进程归属，不列清单）。
//! 联动：被 `crates/kernel/src/kernel/detail/container/windows/relay.rs` 消费，`RELAY_FLAG` 取本机制门面；
//!   平台事实只经 `HostFacts` 这一个口子进来；
//!   宿主侧拨号复用 `crates/kernel/src/kernel/detail/io/net/tcp.rs` 的 `dial`，本模块不建第二套回环客户端。

use crate::kernel::detail::io::env;
use crate::kernel::domain::platform::host_path_eq;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// 目的：容器侧监听地址——宿主的 `127.0.0.1:<端口>` 在容器里以**同一端口、这个地址**出现。
/// 约束：三平台共用这一个地址，工具侧口径不随平台变；各平台为什么必须另占一个地址见各自后端。
pub(crate) const RELAY_ADDR: &str = "127.0.0.2";

/// 目的：宿主交给中继进程的三份事实——已经算好的整条命令行、它的 cwd、以及系统 shell 的路径。
/// 约束：为什么经环境变量给：命令行本身含中文与引号，塞进中继的命令行会被宿主 shell 再解释一遍。
pub(crate) const ENV_CMD: &str = "SOLOMNI_FENCE_RELAY_CMD";
pub(crate) const ENV_CWD: &str = "SOLOMNI_FENCE_RELAY_CWD";
/// 目的：系统 shell 的路径——只有 Windows 侧要传，Linux 的中继直接取 `detail::launch` 的 `shell_command`。
/// 约束：非 Windows 构建里它没有调用点，`allow` 只豁免这一条并带着这条理由。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const ENV_APP: &str = "SOLOMNI_FENCE_RELAY_APP";

/// 目的：一帧的种类：容器侧要连一个端口 / 一段字节 / 收尾 / 宿主拒绝。
pub(crate) const KIND_OPEN: u8 = 1;
pub(crate) const KIND_DATA: u8 = 2;
pub(crate) const KIND_CLOSE: u8 = 3;
pub(crate) const KIND_REFUSE: u8 = 4;

/// 目的：帧头长度（conn:u32 + kind:u8 + len:u32）。
const HEAD_LEN: usize = 9;

/// 目的：单帧载荷上限（两条管道都是本机句柄，超过这个数只可能是帧错位）。
const MAX_FRAME: usize = 1 << 20;

/// 目的：宿主后端要补的三样平台事实：谁在听这个端口、进程父子关系、进程跑的是哪个可执行文件。
/// 约束：只有这三样随平台变；转发与判据本身不许再分平台。
pub(crate) trait HostFacts {
    /// 目的：本机（IPv4）**从回环可达**地监听这个端口的进程号；查不到就当作没人听。
    fn listening_pids(port: u16) -> Vec<u32>;

    /// 目的：本机进程表里的「子 → 父」映射；查不到就返回空表，按「不是本产品」处理。
    fn parent_map() -> HashMap<u32, u32>;

    /// 目的：某个进程的镜像完整路径；读不到（权限不足 / 已退出）返回 `None`。
    fn process_image(pid: u32) -> Option<PathBuf>;
}

/// 目的：这个端口是不是**本产品自己**在听（转录中心、guest 通道、共享适配器都在内）：是就一律拒。
/// 约束：判定靠进程归属现查，不靠端口表——端口会漂移（转录中心默认 3081、QGA 随机、共享助手 45678），表会漏。
pub(crate) fn served_by_product<H: HostFacts>(port: u16, owner: u32) -> bool {
    H::listening_pids(port)
        .into_iter()
        .any(|pid| in_process_tree::<H>(pid, owner) || same_executable::<H>(pid))
}

/// 目的：`pid` 跑的是不是本产品这个可执行文件——盖住「用户另起了一个产品实例」：它不在本进程树里，控制面一样不该被摸到。
/// 约束：读不到镜像路径（受保护或已退出）就当不是——判定失败只能更宽松，不能把用户自己的服务拒掉。
pub(crate) fn same_executable<H: HostFacts>(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    let Ok(mine) = env::current_exe() else {
        return false;
    };
    let Some(theirs) = H::process_image(pid) else {
        return false;
    };
    host_path_eq(&mine, &theirs)
}

/// 目的：`pid` 是不是 `owner` 自己或它的后代（沿父进程链走，最多 64 层防环）。
fn in_process_tree<H: HostFacts>(pid: u32, owner: u32) -> bool {
    let parents = H::parent_map();
    let mut cur = pid;
    for _ in 0..64 {
        if cur == owner {
            return true;
        }
        match parents.get(&cur).copied() {
            Some(parent) if parent != 0 && parent != cur => cur = parent,
            _ => return false,
        }
    }
    false
}

/// 目的：宿主侧转发——一个线程按帧分发，每条连接再各起一个线程把宿主 socket 的字节读回来。
/// 参数：`to_relay` = 写给中继的一端；`from_relay` = 读中继的一端；`ports` = 这次调用的端口白名单。
/// 约束：白名单**只在这里判**（dial 之前）：中继进程说什么都只当不可信的客户端，不给它降级执行的余地。
pub(crate) fn pump<W: Write + Send + 'static, R: Read + Send + 'static, H: HostFacts>(
    to_relay: W,
    mut from_relay: R,
    ports: Vec<u16>,
) {
    let writer = Arc::new(Mutex::new(to_relay));
    let conns: Arc<Mutex<HashMap<u32, TcpStream>>> = Arc::new(Mutex::new(HashMap::new()));
    let owner = std::process::id();
    std::thread::spawn(move || {
        while let Ok(Some((conn, kind, payload))) = read_frame(&mut from_relay) {
            match kind {
                KIND_OPEN => open_conn::<_, H>(conn, &payload, &ports, owner, &writer, &conns),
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
}

/// 目的：容器侧报来一个端口——**在这里**校验（白名单 + 不是本产品自己的端口）并 dial 宿主的同名端口。
/// 约束：校验不通过一律回 `REFUSE`：容器侧只会看到连接被关，
///   不告诉它「这个端口存在但你不许连」——那本身就是信息。
fn open_conn<W: Write + Send + 'static, H: HostFacts>(
    conn: u32,
    payload: &[u8],
    ports: &[u16],
    owner: u32,
    writer: &Arc<Mutex<W>>,
    conns: &Arc<Mutex<HashMap<u32, TcpStream>>>,
) {
    let port = match open_payload_port(payload) {
        Some(port) => port,
        None => {
            let _ = send(writer, conn, KIND_REFUSE, &[]);
            return;
        }
    };
    if !ports.contains(&port) || served_by_product::<H>(port, owner) {
        let _ = send(writer, conn, KIND_REFUSE, &[]);
        return;
    }
    let stream = match crate::kernel::detail::io::net::tcp::dial(port) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[中继] 宿主 127.0.0.1:{} 连不上（{}）", port, e);
            let _ = send(writer, conn, KIND_REFUSE, &[]);
            return;
        }
    };
    let _ = stream.set_nodelay(true);
    let reader = match stream.try_clone() {
        Ok(r) => r,
        Err(_) => {
            let _ = send(writer, conn, KIND_REFUSE, &[]);
            return;
        }
    };
    lock(conns).insert(conn, stream);
    let writer = writer.clone();
    let conns = conns.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut buf = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if send(&writer, conn, KIND_DATA, &buf[..n]).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        lock(&conns).remove(&conn);
        let _ = send(&writer, conn, KIND_CLOSE, &[]);
    });
}

/// 目的：读 `OPEN` 帧的载荷——只接受「正好一个非零端口」，长度不符或端口 0 都按帧错位处理（不猜端口号）。
fn open_payload_port(payload: &[u8]) -> Option<u16> {
    if payload.len() != 2 {
        return None;
    }
    let port = u16::from_le_bytes([payload[0], payload[1]]);
    (port != 0).then_some(port)
}

/// 目的：发一帧（头与载荷在同一把锁里写完，两条连接不会互相切字节）。
pub(crate) fn send(
    writer: &Arc<Mutex<impl Write>>,
    conn: u32,
    kind: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    let mut head = [0u8; HEAD_LEN];
    head[0..4].copy_from_slice(&conn.to_le_bytes());
    head[4] = kind;
    head[5..HEAD_LEN].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut file = lock(writer);
    file.write_all(&head)?;
    file.write_all(payload)?;
    file.flush()
}

/// 目的：收一帧；对端关掉就给 `None`（帧错位与超长都按收尾处理，不猜）。
pub(crate) fn read_frame(mut reader: impl Read) -> std::io::Result<Option<(u32, u8, Vec<u8>)>> {
    let mut head = [0u8; HEAD_LEN];
    if !read_full(&mut reader, &mut head)? {
        return Ok(None);
    }
    let conn = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let kind = head[4];
    let len = u32::from_le_bytes([head[5], head[6], head[7], head[8]]) as usize;
    if len > MAX_FRAME {
        return Ok(None);
    }
    let mut payload = vec![0u8; len];
    if len > 0 && !read_full(&mut reader, &mut payload)? {
        return Ok(None);
    }
    Ok(Some((conn, kind, payload)))
}

/// 目的：读满一个缓冲；对端先关就给 `false`（调用方按收尾处理，不当成一次成功读取）。
fn read_full(reader: &mut impl Read, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut off = 0;
    while off < buf.len() {
        match reader.read(&mut buf[off..]) {
            Ok(0) => return Ok(false),
            Ok(n) => off += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// 目的：拿锁（被 poison 也继续：这里没有「锁里的状态不能再用」的情形）。
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 目的：中继进程命令行里的端口清单，只收合法端口；`0` 静默跳过（宿主 dial 前还会按清单再判一次）。
/// 参数：`text` = 逗号分隔的端口串（由宿主拼给中继）。
/// 返回：按给定顺序摊开的端口清单（不排序、不去重：宿主给的就是去重后的）。
/// 错误：缺串、元素不是数字、或超出 `u16`——中继起不来比默默少放一个端口好。
pub(crate) fn parse_ports(text: Option<&String>) -> Result<Vec<u16>, String> {
    let text = text.ok_or_else(|| "缺端口清单（内部协议，参数由宿主给）".to_string())?;
    let mut ports: Vec<u16> = Vec::new();
    for one in text.split(',') {
        let port: u16 = one
            .trim()
            .parse()
            .map_err(|_| format!("端口清单里有非法端口：{}", one))?;
        if port != 0 {
            ports.push(port);
        }
    }
    Ok(ports)
}

/// 目的：把端口清单拼成中继命令行里的那一段（宿主侧唯一一处写端口串的地方）。
pub(crate) fn ports_arg(ports: &[u16]) -> String {
    ports
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::Path;

    /// 目的：替身宿主——三样平台事实都答「查不到」，用来钉判据在**无知**时的取向。
    struct UnknownHost;

    impl HostFacts for UnknownHost {
        fn listening_pids(_port: u16) -> Vec<u32> {
            Vec::new()
        }
        fn parent_map() -> HashMap<u32, u32> {
            HashMap::new()
        }
        fn process_image(_pid: u32) -> Option<PathBuf> {
            None
        }
    }

    /// 目的：替身宿主——父进程链成环与断链都在表里，钉住「走不到 owner 就不算产品进程」。
    struct CyclicHost;

    impl HostFacts for CyclicHost {
        fn listening_pids(_port: u16) -> Vec<u32> {
            Vec::new()
        }
        fn parent_map() -> HashMap<u32, u32> {
            [(1u32, 1u32), (2, 3), (3, 2), (4, 0)].into_iter().collect()
        }
        fn process_image(_pid: u32) -> Option<PathBuf> {
            None
        }
    }

    /// 目的：帧的往返——头与载荷按写序读出，连续多帧不会互相切字节，空载荷也读得回来。
    #[test]
    fn frames_round_trip_in_write_order() {
        let mut sink: Cursor<Vec<u8>> = Cursor::new(Vec::new());
        {
            let writer = Arc::new(Mutex::new(&mut sink));
            send(&writer, 7, KIND_OPEN, &4444u16.to_le_bytes()).expect("发 OPEN");
            send(&writer, 7, KIND_DATA, b"payload").expect("发 DATA");
            send(&writer, 8, KIND_CLOSE, &[]).expect("发空载荷");
        }
        let written = sink.into_inner();
        let mut reader = Cursor::new(written);

        let first = read_frame(&mut reader).expect("可读").expect("第一帧");
        assert_eq!(first.0, 7, "连接号按写序读回");
        assert_eq!(first.1, KIND_OPEN);
        assert_eq!(open_payload_port(&first.2), Some(4444));
        let second = read_frame(&mut reader).expect("可读").expect("第二帧");
        assert_eq!((second.0, second.1), (7, KIND_DATA), "同一连接的两帧不串号");
        assert_eq!(second.2, b"payload");
        let third = read_frame(&mut reader).expect("可读").expect("第三帧");
        assert_eq!((third.0, third.1), (8, KIND_CLOSE));
        assert!(third.2.is_empty());
        assert_eq!(read_frame(&mut reader).expect("对端已尽"), None);
    }

    /// 目的：`OPEN` 的载荷只接受「正好一个非零端口」——长度不符与端口 0 都按帧错位拒掉。
    #[test]
    fn an_open_frame_carries_exactly_one_real_port() {
        assert_eq!(open_payload_port(&8080u16.to_le_bytes()), Some(8080));
        assert_eq!(open_payload_port(&[]), None);
        assert_eq!(open_payload_port(&[0x1f]), None);
        assert_eq!(open_payload_port(&[0x1f, 0x90, 0x00]), None);
        assert_eq!(open_payload_port(&0u16.to_le_bytes()), None);
    }

    /// 目的：端口清单只收合法端口；`0` 静默跳过，非数字、越界与缺串都如实报错。
    #[test]
    fn the_port_list_takes_legal_ports_only() {
        let good = "997,8080".to_string();
        assert_eq!(parse_ports(Some(&good)).expect("合法"), vec![997, 8080]);
        assert_eq!(
            parse_ports(Some(&"0".to_string())).expect("0 跳过"),
            Vec::<u16>::new()
        );
        assert!(parse_ports(Some(&"http".to_string())).is_err());
        assert!(parse_ports(Some(&"70000".to_string())).is_err());
        assert!(parse_ports(None).is_err());
    }

    /// 目的：宿主清单与中继参数之间的端口串只有一种写法（拼出去再读回来要等价）。
    #[test]
    fn the_port_list_survives_the_command_line_round_trip() {
        let ports = [997u16, 8080, 3081];
        let text = ports_arg(&ports);
        assert_eq!(text, "997,8080,3081");
        assert_eq!(parse_ports(Some(&text)).expect("回读"), ports.to_vec());
    }

    /// 目的：查不到监听者时按「不是产品端口」处理——判定失败只能更宽松，不能把用户自己的服务全拒掉。
    #[test]
    fn an_unknown_listener_is_not_a_product_port() {
        assert!(
            !served_by_product::<UnknownHost>(3081, std::process::id()),
            "空事实不该被当成产品端口"
        );
    }

    /// 目的：本进程跑的就是产品这个可执行文件——即使替身读不到任何镜像路径，pid 相等这一条也要命中。
    #[test]
    fn this_process_always_runs_the_product_executable() {
        assert!(same_executable::<UnknownHost>(std::process::id()));
    }

    /// 目的：父进程链成环、自环、断链都不能被认成产品进程树；走到 owner 那一步才算。
    #[test]
    fn a_cyclic_or_broken_parent_chain_is_not_the_product_tree() {
        assert!(
            !in_process_tree::<CyclicHost>(1, 9),
            "自环不能死循环也不能命中"
        );
        assert!(!in_process_tree::<CyclicHost>(2, 9), "互环同理");
        assert!(!in_process_tree::<CyclicHost>(4, 9), "父号 0 = 断链");
        assert!(
            in_process_tree::<CyclicHost>(1, 1),
            "owner 就是自己时直接命中"
        );
        assert!(in_process_tree::<CyclicHost>(2, 3), "沿链走一层要认得父");
    }

    /// 目的：路径相等这一条按宿主平台的事实判（Windows 大小写不敏感、unix 敏感），本模块不自己写第二套。
    #[test]
    fn path_equality_follows_the_host_fact() {
        let same = Path::new("/x/y");
        assert!(host_path_eq(same, same));
        let other = Path::new("/x/z");
        assert!(!host_path_eq(same, other));
    }
}
