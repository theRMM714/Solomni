//! 目的：Landlock 探针：真机验收 Linux 文件系统围栏与网络开关。
//! 管：共用围栏契约委托 tests/helpers/fence_contract.rs；本文件保留 node 启动读 openssl 配置、net 开关、udp 拒绝保留 unix socket、doctor。
//! 不管：目录 ACL 授权（产品在真实会话里做）。
//! 联动：tests/helpers/fence_contract.rs、tests/helpers/probe.rs、src/guard/、守门进程 --fence-run。

use crate::probe::{
    FENCE_FAILED, SELFCHECK_FAIL_FLAG, bin, job_json_net, job_json_net_policy, job_json_tree,
    python_command, run_launcher_events, scratch, unenforced,
};

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn fence_denies_outside_paths_and_allows_the_given_roots() {
    crate::fence_contract::denies_outside_paths_and_allows_the_given_roots(&[]);
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn verify_separates_env_unavailable_from_broken_rules() {
    crate::fence_contract::verify_separates_env_unavailable_from_broken_rules("Landlock", "规则");
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn env_unavailable_degrades_and_still_runs_the_command() {
    crate::fence_contract::env_unavailable_degrades_and_still_runs_the_command();
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn enforced_run_reports_that_the_fence_held() {
    crate::fence_contract::enforced_run_reports_that_the_fence_held(&[]);
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn read_only_roots_are_readable_but_not_writable() {
    crate::fence_contract::read_only_roots_are_readable_but_not_writable(&[]);
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn shared_area_is_outside_the_agent_fence() {
    crate::fence_contract::shared_area_is_outside_the_agent_fence(&[]);
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn plain_shared_tree_is_the_writable_home() {
    crate::fence_contract::plain_shared_tree_is_the_writable_home(&[]);
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn module_dir_is_read_only_but_userdata_is_writable() {
    crate::fence_contract::module_dir_is_read_only_but_userdata_is_writable(&[]);
}

/// **JS 工具能起**：Node 启动初始化 OpenSSL 会读系统 OpenSSL 配置（python / C++ 不读）——
/// 只读运行基线必须放行它，否则模块工具在脚本执行前就失败。无 node 时如实跳过。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn fence_allows_node_to_start_by_reading_the_openssl_config() {
    let has_node = std::process::Command::new("node")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !has_node {
        eprintln!("[探针] 本机没有 node：跳过 JS 工具启动探针（不静默当作通过）");
        return;
    }
    let module = scratch("fence-node");
    std::fs::write(module.join("listdir.js"), "console.log('NODE-OK')\n").expect("写 node 脚本");
    // Node 会从入口向上找最近的 package.json：模块要自带这份作用域，别靠祖先目录恰好没有。
    std::fs::write(module.join("package.json"), r#"{ "type": "commonjs" }"#)
        .expect("写模块根 package.json");
    // 运行期形态：rw = [模块根]，ro_tree = [模块根]，cwd = 模块根（脚本就在里面）。
    let spec = job_json_tree(
        std::slice::from_ref(&module),
        std::slice::from_ref(&module),
        &module,
        "",
        false,
        None,
    );
    let (code, out, err, events) = run_launcher_events(&spec, "node listdir.js", &[]);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "围栏里 node 要起得来：{} / {}", out, err);
    assert!(
        out.contains("NODE-OK"),
        "node 脚本的 stdout 要透传：{} / {}",
        out,
        err
    );
}

/// **网络开关**：net=false 拒绝出站（回环也拒绝）；net=true 放行。
/// 用本机回环监听做确定性对照：先证明宿主连得上，再验围栏里两种模式的差异。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn network_follows_the_net_flag() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占回环端口");
    let port = listener.local_addr().expect("取回环端口").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            let _ = std::io::Write::write_all(
                &mut stream,
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            );
        }
    });
    // 输出落到 rw 根里：这条断言要看响应体的落点（/dev/null 已单独验证可写，这里用文件便于判定）。
    let dir = scratch("fence-net");
    let body = dir.join("body.txt");
    let cmd = format!(
        "curl -s -m 4 --noproxy '*' -o {} -w '%{{http_code}}' http://127.0.0.1:{}/",
        body.display(),
        port
    );
    let host = std::process::Command::new("sh")
        .arg("-c")
        .arg(&cmd)
        .output()
        .expect("宿主跑一遍");
    if String::from_utf8_lossy(&host.stdout).trim() != "200" {
        eprintln!("[探针] 宿主回环监听没有应答，跳过网络开关断言");
        return;
    }
    let closed = job_json_net(std::slice::from_ref(&dir), &dir, false, false);
    let (code, out, err, events) = run_launcher_events(&closed, &cmd, &[]);
    if unenforced(&events, "net") {
        return;
    }
    assert_ne!(code, Some(0), "net=false 不该连得上回环：{} / {}", out, err);
    assert_eq!(
        out.trim(),
        "000",
        "net=false 不该连得上回环：stderr={}",
        err
    );

    let open = job_json_net(std::slice::from_ref(&dir), &dir, false, true);
    let (code, out, err, events) = run_launcher_events(&open, &cmd, &[]);
    assert!(
        !events.rejected(),
        "围栏规则装不上（规则写错）：{}",
        events.describe()
    );
    assert_eq!(code, Some(0), "net=true 应放行回环出站：{} / {}", out, err);
    assert_eq!(out.trim(), "200", "net=true 应放行回环出站：stderr={}", err);
}

/// **真正断网**：net=false 不只拦 TCP，也拦 UDP；本地 AF_UNIX 仍可用（不误伤本地 IPC）。
/// 用 Python 一次跑完两个断言；本机没有 python 时如实跳过，不静默当作通过。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn network_deny_blocks_udp_but_keeps_unix_sockets() {
    let script = r#"import socket
try:
    socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    print('UDP-OPEN')
except OSError:
    print('UDP-DENIED')
try:
    socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    print('UNIX-OK')
except OSError:
    print('UNIX-DENIED')
"#;
    let Some(cmd) = python_command(script) else {
        eprintln!("[探针] 本机没有 python，跳过 UDP / AF_UNIX 断言");
        return;
    };
    let dir = scratch("fence-net-udp");
    let spec = job_json_net(std::slice::from_ref(&dir), &dir, false, false);
    let (_, out, err, events) = run_launcher_events(&spec, &cmd, &[]);
    if unenforced(&events, "net") {
        return;
    }
    assert!(
        out.contains("UDP-DENIED"),
        "net=false 必须连 UDP socket 都建不出来：{} / {}",
        out,
        err
    );
    assert!(
        out.contains("UNIX-OK"),
        "AF_UNIX 是本地 IPC，不该被网络过滤器误伤：{} / {}",
        out,
        err
    );
    assert!(
        !out.contains("UDP-OPEN") && !out.contains("UNIX-DENIED"),
        "两类 socket 的结论必须与预期一致：{} / {}",
        out,
        err
    );
}

/// **机制不可用时 fail-closed**：要求强制网络围栏、且未同意降级时，守门进程必须拒绝执行，
/// 而不是按无网络围栏继续跑。用测试注入把自检确定性地压成“本机不允许”。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn network_deny_refuses_when_the_mechanism_is_unavailable() {
    let dir = scratch("fence-net-unavailable");
    let spec = job_json_net_policy(
        std::slice::from_ref(&dir),
        &dir,
        false,
        false,
        false,
        true,
        false,
    );
    let (code, out, err, events) =
        run_launcher_events(&spec, "echo should-not-run", &[(SELFCHECK_FAIL_FLAG, "1")]);
    assert_eq!(
        code,
        Some(FENCE_FAILED),
        "机制不可用且未同意降级时必须拒绝执行：{} / {}",
        out,
        err
    );
    assert_eq!(
        events.refused_on("net"),
        Some("unavailable"),
        "拒绝原因要走结构化回报（网络围栏不可用）：{}",
        events.describe()
    );
    assert!(
        !events.exec(),
        "拒绝执行时命令不得起过：{}",
        events.describe()
    );
    assert!(
        !out.contains("should-not-run"),
        "拒绝执行时命令不得跑起来：{} / {}",
        out,
        err
    );
}

/// **能力上报**：机制真的可用时，--doctor 必须报 net=true；否则启动还会把网络围栏当缺失项，
/// 用户仍会被询问降级或拒绝执行——探针通过也不代表收口完成。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn doctor_reports_network_fence_available() {
    let root = scratch("fence-net-doctor");
    let out = std::process::Command::new(bin())
        .arg("--doctor")
        .arg("--root")
        .arg(&root)
        .output()
        .expect("跑 --doctor");
    assert!(
        out.status.success(),
        "--doctor 要能跑完：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("--doctor 的 stdout 是 JSON");
    let net = json
        .get("fence")
        .and_then(|f| f.get("net"))
        .and_then(|v| v.as_bool());
    assert_eq!(
        net,
        Some(true),
        "--doctor 要把 Linux 的网络围栏报成可用：{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// 目的：【真机】长驻服务进程经守门进程按行收发、持续活着，且模块外数据读不到 / 写不进。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn long_lived_service_process_stays_fenced() {
    crate::fence_contract::long_lived_process_keeps_boundary(&[]);
}
