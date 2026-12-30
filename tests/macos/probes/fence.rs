//! 目的：seatbelt 探针：真机验收 macOS 文件系统围栏与网络开关。
//! 管：共用围栏契约委托 tests/helpers/fence_contract.rs；本文件保留 net 开关。
//! 不管：其它平台。
//! 联动：tests/helpers/fence_contract.rs、tests/helpers/probe.rs、src/guard/、守门进程 --fence-run、SOLOMNI_FENCE_PROFILE=1。

use crate::probe::{run_launcher_events, scratch, unenforced};

/// 排障开关不在运行期白名单里，由探针自己带给守门进程（探针的环境与运行期一致，见 probe.rs）。
const PROFILE: &[(&str, &str)] = &[("SOLOMNI_FENCE_PROFILE", "1")];

/// **网络开关**：`net=false` 拒绝出站；`net=true` 只放 `network-outbound`（不放入站/绑定）。
/// 用本机回环监听做确定性对照：先证明宿主连得上，再验容器里两种模式的差异。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn network_follows_the_net_flag() {
    use crate::probe::job_json_net;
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
    let cmd = format!(
        "curl -s -m 4 -o /dev/null -w '%{{http_code}}' http://127.0.0.1:{}/",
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
    let dir = scratch("fence-net");
    let closed = job_json_net(std::slice::from_ref(&dir), &dir, false, false);
    let (_, out, err, events) = run_launcher_events(&closed, &cmd, &[]);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(
        out.trim(),
        "000",
        "net=false 不该连得上回环：stderr={}",
        err
    );
    let open = job_json_net(std::slice::from_ref(&dir), &dir, false, true);
    let (_, out, err, events) = run_launcher_events(&open, &cmd, &[]);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(
        out.trim(),
        "200",
        "net=true 应放行 network-outbound（回环对照）：stderr={}",
        err
    );
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn fence_denies_outside_paths_and_allows_the_given_roots() {
    crate::fence_contract::denies_outside_paths_and_allows_the_given_roots(PROFILE);
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn verify_separates_env_unavailable_from_a_rejected_profile() {
    crate::fence_contract::verify_separates_env_unavailable_from_broken_rules(
        "seatbelt", "profile",
    );
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn env_unavailable_degrades_and_still_runs_the_command() {
    crate::fence_contract::env_unavailable_degrades_and_still_runs_the_command();
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn enforced_run_reports_that_the_fence_held() {
    crate::fence_contract::enforced_run_reports_that_the_fence_held(PROFILE);
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn read_only_roots_are_readable_but_not_writable() {
    crate::fence_contract::read_only_roots_are_readable_but_not_writable(PROFILE);
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn shared_area_is_outside_the_agent_fence() {
    crate::fence_contract::shared_area_is_outside_the_agent_fence(PROFILE);
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn plain_shared_tree_is_the_writable_home() {
    crate::fence_contract::plain_shared_tree_is_the_writable_home(PROFILE);
}

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn module_dir_is_read_only_but_userdata_is_writable() {
    crate::fence_contract::module_dir_is_read_only_but_userdata_is_writable(PROFILE);
}

/// 目的：【真机】长驻服务进程经守门进程按行收发、持续活着，且模块外数据读不到 / 写不进。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn long_lived_service_process_stays_fenced() {
    crate::fence_contract::long_lived_process_keeps_boundary(PROFILE);
}
