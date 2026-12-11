//! 目的：回环中继探针：真机验收 Linux 的端口级回环——netns 只留回环，清单内端口经宿主中继接通。
//! 管：清单内端口经中继拿到宿主应答、清单外端口立刻连不上、容器内自起服务与中继同端口并存、
//!   netns 里宿主回环与公网都不可达、注入「本机不允许」时 fail-closed（拒绝执行且不写 exec）。
//! 不管：端口归属判据本身（单元用例在 `crates/kernel/src/kernel/detail/container/linux.rs` 与 `crates/kernel/src/kernel/detail/container/relay.rs`，走真实 `/proc`）、
//!   产品端口在真会话里不可达（要一个真在听的产品实例，端到端那条挂在 L4 的 `shell` 段：
//!   `tests/cross-platform/e2e/driver.js` 把转录中心的端口报进 `local_ports` 判拒绝形状）。
//! 联动：守门进程 `--fence-run`；`tests/helpers/probe.rs` 的 `job_json_local` / `run_launcher_events` / `scratch`。

use crate::probe::{SELFCHECK_FAIL_FLAG, job_json_local, run_launcher_events, scratch};
use std::path::Path;

/// 目的：探针用的容器侧客户端——连一个地址端口，把结果写进文件（判据读文件，不靠 stdout：容器 stdio 会混进别的输出）。
/// 约束：三种结果 `OK <载荷>` / `ERR <errno> <说明>` / `TIMEOUT`；超时给 6 秒，比中继的任何一步都长。
const RELAY_CLIENT: &str = r#"
import socket, sys
mode, port, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
def report(text):
    with open(out, "w") as f:
        f.write(text)
s = socket.socket(); s.settimeout(6)
try:
    s.connect((sys.argv[4] if len(sys.argv) > 4 else "127.0.0.2", port))
    if mode == "self":
        s.sendall(b"PING")
    data = s.recv(4096)
    report("OK " + (data.decode("utf-8", "replace").strip() if data else "empty"))
except socket.timeout:
    report("TIMEOUT")
except OSError as e:
    report("ERR %s %s" % (e.errno, e.strerror))
"#;

/// 目的：容器内自起服务再自连——验中继绑 `127.0.0.2` 与工具自己的 `127.0.0.1` 同端口并存。
const SELF_SERVER: &str = r#"
import socket, sys, threading
out, port = sys.argv[1], int(sys.argv[2])
l = socket.socket(); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
l.bind(("127.0.0.1", port)); l.listen(4)
def serve():
    while True:
        try:
            c, _ = l.accept()
        except OSError:
            return
        c.recv(64); c.sendall(b"SELF-OK"); c.close()
threading.Thread(target=serve, daemon=True).start()
c = socket.socket(); c.settimeout(6)
try:
    c.connect(("127.0.0.1", port)); c.sendall(b"PING")
    got = c.recv(64).decode()
except OSError as e:
    got = "ERR %s %s" % (e.errno, e.strerror)
open(out, "w").write(got)
"#;

/// 目的：把探针脚本写进夹具根，返回它的绝对路径。
fn script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).expect("写探针脚本");
    path
}

/// 目的：本机建不出网络命名空间时的如实跳过（环境结论，不是通过）。
/// 约束：措辞带上「容器」，`--fence-live` 车道会把这类跳过判成 quality-fail——发布机必须真验，不许静默放行。
fn no_namespace(events: &crate::probe::FenceEvents) -> bool {
    if events.refused_on("net") == Some("no-relay") {
        eprintln!("[探针] 本机建不出网络命名空间：容器回环中继这一档如实拒绝执行，跳过");
        return true;
    }
    false
}

/// 目的：清单内的宿主端口要真的经中继到达；清单外的端口在容器里立刻连不上。
/// 约束：两个方向都断言——只证「通」会把「全放行」当通过，只证「不通」会把「机制根本没起来」当通过。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn container_reaches_listed_host_ports_through_the_relay() {
    const MARK: &str = "RELAY-MARK-7731";
    let served = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占宿主的回环端口");
    let port = served.local_addr().expect("取端口").port();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = hits.clone();
    std::thread::spawn(move || {
        for stream in served.incoming() {
            let Ok(mut s) = stream else { continue };
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = std::io::Write::write_all(&mut s, MARK.as_bytes());
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
    // 一个没人监听、也没进清单的端口：容器里应当立刻连不上（不是超时）。
    let free = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("取一个空端口");
    let unlisted = free.local_addr().expect("取端口").port();
    drop(free);

    let root = scratch("relay-ports");
    let client = script(&root, "relay-client.py", RELAY_CLIENT);
    let allowed_out = root.join("allowed.txt");
    let blocked_out = root.join("blocked.txt");
    // prepared = false：Linux 的围栏在守门进程里自足，没有「外层先授权」这一步。
    let spec = job_json_local(std::slice::from_ref(&root), &root, false, None, &[port]);
    let client_call = |out: &Path, p: u16| {
        format!(
            "python3 -I {} connect {} {}",
            client.display(),
            p,
            out.display()
        )
    };

    let (code, out, err, events) =
        run_launcher_events(&spec, &client_call(&allowed_out, port), &[]);
    if no_namespace(&events) {
        return;
    }
    assert!(
        events.enforced(),
        "两项围栏都装上时才有正向声明：{}",
        events.describe()
    );
    assert!(events.exec(), "命令应当被执行过：{}", events.describe());
    let got = std::fs::read_to_string(&allowed_out).unwrap_or_default();
    assert!(
        got.contains(MARK),
        "容器应当经中继拿到宿主的应答（exit={:?} 结果={:?} 宿主被连={}）：{} / {}",
        code,
        got,
        hits.load(std::sync::atomic::Ordering::SeqCst),
        out,
        err
    );
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "宿主服务应当只被中继连过一次"
    );

    let (bcode, bout, berr, bevents) =
        run_launcher_events(&spec, &client_call(&blocked_out, unlisted), &[]);
    assert!(bevents.exec(), "命令应当被执行过：{}", bevents.describe());
    let got = std::fs::read_to_string(&blocked_out).unwrap_or_default();
    assert!(
        got.starts_with("ERR"),
        "清单外的端口不该连得上（exit={:?} 结果={:?}）：{} / {}",
        bcode,
        got,
        bout,
        berr
    );
}

/// 目的：容器内自起服务与中继并存——同一个端口号，`127.0.0.1` 是工具自己的、`127.0.0.2` 是宿主中继的。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn container_keeps_its_own_loopback_service_alongside_the_relay() {
    let served = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占宿主的回环端口");
    let port = served.local_addr().expect("取端口").port();
    std::thread::spawn(move || {
        for stream in served.incoming() {
            let Ok(mut s) = stream else { continue };
            let _ = std::io::Write::write_all(&mut s, b"HOST-OK");
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
    let root = scratch("relay-self");
    let server = script(&root, "self-server.py", SELF_SERVER);
    let client = script(&root, "relay-client.py", RELAY_CLIENT);
    let self_out = root.join("self.txt");
    let relay_out = root.join("relay.txt");
    let spec = job_json_local(std::slice::from_ref(&root), &root, false, None, &[port]);
    let cmd = format!(
        "python3 -I {} {} {} && python3 -I {} self {} {}",
        server.display(),
        self_out.display(),
        port,
        client.display(),
        port,
        relay_out.display()
    );
    let (_code, out, err, events) = run_launcher_events(&spec, &cmd, &[]);
    if no_namespace(&events) {
        return;
    }
    assert!(events.exec(), "命令应当被执行过：{}", events.describe());
    let self_got = std::fs::read_to_string(&self_out).unwrap_or_default();
    assert_eq!(
        self_got, "SELF-OK",
        "容器内自起服务并自连要通（同一端口号与中继并存）：{} / {}",
        out, err
    );
    let relay_got = std::fs::read_to_string(&relay_out).unwrap_or_default();
    assert!(
        relay_got.contains("HOST-OK"),
        "同一次执行里，中继那条也要通：{} / {}",
        out,
        err
    );
}

/// 目的：netns 的隔离面——宿主回环端口与公网在容器里都不可达（`Local` 不是「放开一点网络」，是换个网络栈）。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn container_cannot_reach_host_loopback_or_the_internet() {
    let served = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占宿主的回环端口");
    let port = served.local_addr().expect("取端口").port();
    std::thread::spawn(move || {
        for stream in served.incoming() {
            let Ok(mut s) = stream else { continue };
            let _ = std::io::Write::write_all(&mut s, b"HOST-LEAK");
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
    let root = scratch("relay-isolation");
    let client = script(&root, "relay-client.py", RELAY_CLIENT);
    let host_out = root.join("host-loopback.txt");
    let net_out = root.join("internet.txt");
    let spec = job_json_local(std::slice::from_ref(&root), &root, false, None, &[port]);
    let cmd = format!(
        "python3 -I {} self {} {} 127.0.0.1; python3 -I {} self {} {} 1.1.1.1",
        client.display(),
        port,
        host_out.display(),
        client.display(),
        443,
        net_out.display()
    );
    let (_code, out, err, events) = run_launcher_events(&spec, &cmd, &[]);
    if no_namespace(&events) {
        return;
    }
    assert!(events.exec(), "命令应当被执行过：{}", events.describe());
    let host_got = std::fs::read_to_string(&host_out).unwrap_or_default();
    assert!(
        host_got.starts_with("ERR") || host_got.starts_with("TIMEOUT"),
        "容器里直连宿主的 127.0.0.1:<端口> 不该通（结果={:?}）：{} / {}",
        host_got,
        out,
        err
    );
    assert!(
        !host_got.contains("HOST-LEAK"),
        "宿主回环的内容绝不能漏进容器：{:?}",
        host_got
    );
    let net_got = std::fs::read_to_string(&net_out).unwrap_or_default();
    assert!(
        net_got.starts_with("ERR") || net_got.starts_with("TIMEOUT"),
        "容器里不该有公网出站（结果={:?}）：{} / {}",
        net_got,
        out,
        err
    );
}

/// 目的：注入「本机不允许」后必须 fail-closed——拒绝执行、命令一步都不走，不降级成回环全通。
/// 约束：注入开关只在探针里给守门进程带（运行期永不设置）；判据是结构化事件，不认文案。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn relay_refuses_to_run_when_the_host_says_the_mechanism_is_unavailable() {
    let served = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占宿主的回环端口");
    let port = served.local_addr().expect("取端口").port();
    drop(served);
    let root = scratch("relay-injected");
    let client = script(&root, "relay-client.py", RELAY_CLIENT);
    let out = root.join("injected.txt");
    let spec = job_json_local(std::slice::from_ref(&root), &root, false, None, &[port]);
    let cmd = format!(
        "python3 -I {} connect {} {}",
        client.display(),
        port,
        out.display()
    );
    let (code, _out, _err, events) =
        run_launcher_events(&spec, &cmd, &[(SELFCHECK_FAIL_FLAG, "1")]);
    assert_eq!(
        events.refused_on("net"),
        Some("no-relay"),
        "注入后应当按「本机落不出中继」拒绝执行：{}",
        events.describe()
    );
    assert!(
        !events.exec(),
        "拒绝执行时不该有 exec 事实：{}",
        events.describe()
    );
    assert!(
        !events.enforced(),
        "拒绝执行时不该有正向声明：{}",
        events.describe()
    );
    assert_ne!(code, Some(0), "退出码必须是失败：{:?}", code);
    assert!(
        !out.exists(),
        "命令不该被执行，产物文件不该出现：{}",
        out.display()
    );
}
