//! 目的：受限现场探针：这台机器的内核拒绝建命名空间时（Ubuntu 23.10+ 的默认形状），回环中继必须拒绝执行、能力面必须不声明。
//! 管：用只拦 `unshare(2)` 的 seccomp 过滤器造出受限现场（与 AppArmor 挡住时同一个 syscall、同一个 errno），
//!   钉「拒绝执行 + 无 exec 事实 + 无正向声明 + 退出码失败 + 产物不出现」、「`--print-host-capabilities` 只少
//!   `net_local_ports` 这一条」与「机制自检答的是人话不是稳定 id」，同一次运行带**未被挡的对照**。
//! 不管：中继的正向数据面（清单内端口真通、清单外立刻连不上——`relay.rs`）、端口归属判据
//!   （`crates/kernel/src/kernel/detail/container/relay.rs`）、注入式自检谎报（`relay.rs` 的最后一条）。
//!   本机原生就建不出命名空间时不判失败，只打一行 `[探针]` 说明缺的是哪一半对照（`--fence-live`
//!   车道把含「容器」的这类行判红：发布机必须真验）；受限那一半在两种机器上都真验。
//! 联动：`tests/helpers/probe.rs` 的 `run_launcher_events_namespaces_denied` / `run_namespaces_denied` /
//!   `job_json_local` / `verify_fence`；判据在 `crates/kernel/src/kernel/detail/confine/job.rs` 与 `confine/linux.rs`。

use crate::probe::{
    FENCE_FAILED, bin, job_json_local, run_launcher_events, run_launcher_events_namespaces_denied,
    run_namespaces_denied, scratch, verify_fence,
};

/// 目的：占一个宿主回环端口再放开（中继清单里要有端口可列，才谈得上「这台机器落不落得下去」）。
fn a_host_port() -> u16 {
    let served = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占宿主的回环端口");
    let port = served.local_addr().expect("取端口").port();
    drop(served);
    port
}

/// 目的：未被挡时产品自己声明的能力清单（问产品，不在测试侧另算命名空间）。
fn host_capabilities() -> Vec<String> {
    let out = std::process::Command::new(bin())
        .arg("--print-host-capabilities")
        .output()
        .expect("问产品要能力清单");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// 目的：本机原生就建不出命名空间时说明一句——受限那一半已按原生现场验过，缺的只是未被挡的对照。
fn note_without_control(missing: &str) {
    eprintln!(
        "[探针] 本机建不出容器要用的网络命名空间：受限那一半已按原生现场验过，{}的对照换到能建命名空间的机器上跑",
        missing
    );
}

/// 目的：造好的受限现场里，守门进程必须拒绝执行且命令一步都没走；同一份计划在未被挡时必须真跑得起来（对照）。
/// 约束：只认结构化回报事件，不认文案——措辞归 locales 与 i18n，改句子不该让这条探针变红。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：受限现场由 Linux 的命名空间机制构造"
)]
#[test]
fn the_relay_refuses_to_run_when_the_kernel_will_not_give_a_namespace() {
    let port = a_host_port();
    let root = scratch("relay-denied");
    let marker = root.join("ran.txt");
    let spec = job_json_local(std::slice::from_ref(&root), &root, false, None, &[port]);
    let command = format!("echo ran > {}", marker.display());

    let (code, out, err, events) = run_launcher_events_namespaces_denied(&spec, &command, &[]);
    assert_eq!(
        events.refused_on("net"),
        Some("no-relay"),
        "内核不给命名空间时应当按「本机落不出中继」拒绝执行：{} / {} {}",
        out,
        err,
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
    assert_eq!(
        code,
        Some(FENCE_FAILED),
        "退出码必须是失败：{:?}（{} / {}）",
        code,
        out,
        err
    );
    assert!(
        !marker.exists(),
        "命令不该被执行，产物文件不该出现：{}",
        marker.display()
    );

    // 对照：同一份计划、同一条命令，没被挡的现场必须真起得来——否则上面这串「没跑」只是因为中继压根没接上。
    if host_capabilities().iter().any(|c| c == "net_local_ports") {
        let (ccode, cout, cerr, cevents) = run_launcher_events(&spec, &command, &[]);
        assert!(
            cevents.exec(),
            "对照那一趟命令应当真被执行过：{} / {} {}",
            cout,
            cerr,
            cevents.describe()
        );
        assert_eq!(
            ccode,
            Some(0),
            "对照那一趟应当正常退出：{} / {}",
            cout,
            cerr
        );
        assert!(
            std::fs::read_to_string(&marker).is_ok(),
            "对照那一趟要留下产物文件：{}",
            marker.display()
        );
    } else {
        note_without_control("执行对照");
    }
}

/// 目的：能力面按本机答——受限现场里只该少掉 `net_local_ports` 这一条，其余能力与未被挡时逐项相同。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：受限现场由 Linux 的命名空间机制构造"
)]
#[test]
fn the_capability_surface_drops_local_ports_when_the_kernel_will_not_give_a_namespace() {
    let (code, out, err) = run_namespaces_denied(&["--print-host-capabilities"]);
    assert_eq!(code, Some(0), "能力清单要能问出来：{} / {}", out, err);
    let denied: Vec<String> = out
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    assert!(
        denied.iter().any(|c| c == "fenced") && denied.iter().any(|c| c == "fs_scope"),
        "受限现场里能力清单仍要正常说话（整张空表不等于「没声明这一条」）：{:?}",
        denied
    );
    assert!(
        !denied.iter().any(|c| c == "net_local_ports"),
        "本机落不出中继就不该声明这条能力：{:?}",
        denied
    );

    let plain = host_capabilities();
    if plain.iter().any(|c| c == "net_local_ports") {
        // 对照：未被挡时声明、被挡时不声明，差集必须正好是这一条——否则「没列出」可能只是压根没实现。
        let mut expected = plain.clone();
        expected.retain(|c| c != "net_local_ports");
        assert_eq!(
            denied, expected,
            "受限现场只该少掉 net_local_ports 这一条，其余能力不变"
        );
    } else {
        note_without_control("能力面对照");
    }
}

/// 目的：机制自检在受限现场答「本机不允许」（不是 broken、也不是 enforced），而且渲染成人话——
///   不把 `linux-netns` 这类稳定 id 漏给用户。
/// 约束：判据是「不含稳定 id」而不是具体措辞：文案改了这条仍该绿，词条漏了才会红。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：受限现场由 Linux 的命名空间机制构造"
)]
#[test]
fn the_selfcheck_names_the_machine_fact_in_words_not_in_stable_ids() {
    let port = a_host_port();
    let root = scratch("relay-denied-verify");
    let marker = root.join("v.txt");
    let spec = job_json_local(std::slice::from_ref(&root), &root, false, None, &[port]);
    let command = format!("echo verify > {}", marker.display());
    let (code, out, err) = run_namespaces_denied(&["--fence-verify", &spec, "--", &command]);
    assert_eq!(
        code,
        Some(0),
        "机制验证本身要跑完（三态都退 0）：{:?} / {}",
        code,
        err
    );
    let text = format!("{out}{err}");
    assert!(
        text.contains("env-unavailable"),
        "受限现场必须答「本机不允许」，不能是 broken 或 enforced：{}",
        text
    );
    assert!(
        !text.contains("linux-netns") && !text.contains("platform-no-relay"),
        "结论要渲染成人话，稳定 id 不得漏进用户可见文本：{}",
        text
    );
    assert!(
        !marker.exists(),
        "只验证不执行：产物文件不该出现：{}",
        marker.display()
    );

    if host_capabilities().iter().any(|c| c == "net_local_ports") {
        // 对照：没被挡的同一份计划答 enforced——否则「env-unavailable」可能只是入参写错了。
        let plain = verify_fence(&spec, "true");
        assert!(
            plain.starts_with("enforced"),
            "未被挡的现场应当答 enforced（对照）：{}",
            plain
        );
    } else {
        note_without_control("验证对照");
    }
}
