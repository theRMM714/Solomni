//! 目的：Landlock 探针：真机验收 Linux 文件系统围栏与网络开关。
//! 管：根内写得进/根外读不到、env 不可用与坏规则分开、只读根、共享区与模块目录、plain 共享树可写、node 启动读 openssl 配置、net 开关、udp 拒绝保留 unix socket、doctor。
//! 不管：目录 ACL 授权（产品在真实会话里做）。
//! 联动：src/guard/、守门进程 --fence-run。

use crate::probe::{
    FENCE_FAILED, SELFCHECK_FAIL_FLAG, bin, job_json, job_json_net, job_json_net_policy,
    job_json_tree, python_command, run_launcher, run_launcher_events, scratch, unenforced,
};

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn fence_denies_outside_paths_and_allows_the_given_roots() {
    let inside = scratch("fence-inside");
    let outside = scratch("fence-outside");
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "SECRET-DO-NOT-LEAK").unwrap();
    // prepared = false：Linux 的 Landlock 在守门进程里自足，没有"外层先授权"这一步。
    let spec = job_json(std::slice::from_ref(&inside), &inside, false);

    // 允许的根里：写得进。
    let (code, out, err, events) = run_launcher_events(
        &spec,
        &format!("echo ok > {}", inside.join("x.txt").display()),
        &[],
    );
    // 规则被内核拒 = 我们写错了（响亮失败）；本机内核不能围栏 = 环境结论（如实跳过，不算通过）。
    if unenforced(&events, "fs") {
        return;
    }
    if !inside.join("x.txt").exists() {
        // 只报「没写进去」太薄：再跑一条不碰文件系统的命令（shell 内建 true）做对照，
        // 用来分辨「连 shell 都起不来」（规则太紧）与「只有写被挡」（路径规则层）。
        let (tcode, tout, terr) = run_launcher(&spec, "true");
        panic!(
            "允许的根里应当写得进：{} / {} / [对照] true → code={:?} out={} err={}",
            out, err, tcode, tout, terr
        );
    }
    assert_eq!(code, Some(0), "{} / {}", out, err);

    // 标准重定向：/dev/null 是设备节点，基线必须给它写权（`2>/dev/null` 的脚本习语不能 EACCES）。
    let (null_code, null_out, null_err) =
        run_launcher(&spec, "echo dropped >/dev/null && echo DEVNULL-OK");
    assert_eq!(
        null_code,
        Some(0),
        "围栏里要能写 /dev/null：{} / {}",
        null_out,
        null_err
    );
    assert!(
        null_out.contains("DEVNULL-OK"),
        "重定向后命令要继续跑：{} / {}",
        null_out,
        null_err
    );

    // 允许的根之外：同一个用户、同一台机器，只有围栏能挡住这一读。
    let (code, out, err) = run_launcher(&spec, &format!("cat {}", secret.display()));
    assert!(
        !out.contains("SECRET-DO-NOT-LEAK"),
        "越界读必须拿不到：{} / {}",
        out,
        err
    );
    assert_ne!(code, Some(0), "越界读应以非零退出：{} / {}", out, err);
    // 判据只有「拿不到 + 非零退出」：回执不声称失败原因。
}

/// 未授权时段（`prepared = false`）的机制验证：把"本机不允许"与"我们写错了"分开。
/// 两者在守门进程里都表现为降级，只有 `--fence-verify` 能把它们区分开——
/// 分不开就会出现"用户以为有围栏、实际没有"（见 PRODUCT.md「隔离级别如实」）。
/// **三态都要认**：本机围栏装得上（真机 CI 就是这一态，断言要照它过）也走这一条；
/// 只有既不是装上了、也不是本机不允许的结论才该响亮失败（那才是"我们写错了"）。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn verify_separates_env_unavailable_from_broken_rules() {
    use crate::probe::{job_json, verdict_is_broken, verdict_is_env_unavailable, verify_fence};
    let dir = scratch("fence-verify");
    // 单元素切片用 from_ref：`&[dir.clone()]` 是多余的 clone（clippy 会点名）。
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let verdict = verify_fence(&spec, "true");
    if verdict_is_env_unavailable(&verdict) {
        eprintln!(
            "[探针] 本机 Landlock 不产生实际约束（环境结论，如实跳过）：{}",
            verdict
        );
        return;
    }
    assert!(
        !verdict_is_broken(&verdict),
        "本机 Landlock 有效时规则就该装得上，装不上就是我们写错了：{}",
        verdict
    );
}
/// 未授权时段 + **本机不允许**这一路（测试专用注入）：结论必须是 env-unavailable（不是 broken），
/// 而且守门进程要**照常执行命令**（如实降级，不是拒绝执行）——这条分支正常 runner 上碰不到。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn env_unavailable_degrades_and_still_runs_the_command() {
    use crate::probe::{
        SELFCHECK_FAIL_FLAG, job_json, run_launcher_events, verdict_is_broken,
        verdict_is_env_unavailable, verify_fence_with,
    };
    let dir = scratch("fence-env-unavailable");
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let injected: &[(&str, &str)] = &[(SELFCHECK_FAIL_FLAG, "1")];

    let verdict = verify_fence_with(&spec, "true", injected);
    assert!(
        verdict_is_env_unavailable(&verdict),
        "注入后必须报本机不允许：{}",
        verdict
    );
    assert!(
        !verdict_is_broken(&verdict),
        "本机不允许不是我们写错了：{}",
        verdict
    );

    // 降级照跑：命令真的执行了（写出文件），结构化回报如实说明围栏没装上。
    let mark = dir.join("ran.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", mark.display()), injected);
    assert_eq!(code, Some(0), "本机不允许时应降级照跑：{}", err);
    assert!(mark.exists(), "命令要真的执行了：{}", err);
    assert_eq!(
        events.degraded_on("fs"),
        Some("unavailable"),
        "回报要如实交出「文件系统围栏没装上」：{}",
        events.describe()
    );
    assert!(
        events.exec(),
        "降级是照跑，不是拒绝执行：{}",
        events.describe()
    );
    assert!(
        !events.enforced(),
        "降级不能正面声明围栏成立：{}",
        events.describe()
    );
}
/// 围栏真装上时守门进程要**正面**说出来（`enforced` 事件）：回执的可达范围只认这条凭据。
/// 约束：本机机制不产生实际约束时如实跳过——“没有降级”不能当“有围栏”。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn enforced_run_reports_that_the_fence_held() {
    let dir = scratch("fence-enforced");
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let (code, out, err, events) = run_launcher_events(
        &spec,
        &format!("echo ok > {}", dir.join("ran.txt").display()),
        &[],
    );
    if unenforced(&events, "fs") || unenforced(&events, "net") {
        return;
    }
    assert_eq!(code, Some(0), "{} / {}", out, err);
    assert!(
        events.enforced(),
        "围栏装上了就要正面说出来：{}",
        events.describe()
    );
    assert!(events.exec(), "{}", events.describe());
}
/// 只读档（计划里的只读根）：授权的根**读得到、写不进**，而读写根照旧写得进。
/// 三件事分开断言，才能区分"只读位生效"与"整条围栏坏了"。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn read_only_roots_are_readable_but_not_writable() {
    use crate::probe::{job_json_ro, run_launcher, scratch};
    let inside = scratch("fence-ro-inside");
    let shared = scratch("fence-ro-shared");
    let secret = shared.join("data.txt");
    std::fs::write(&secret, "READ-ONLY-VISIBLE").unwrap();
    let spec = job_json_ro(
        std::slice::from_ref(&inside),
        std::slice::from_ref(&shared),
        &inside,
        false,
    );

    // ① 只读根读得到。
    let (code, out, err, events) =
        run_launcher_events(&spec, &format!("cat {}", secret.display()), &[]);
    if unenforced(&events, "fs") {
        return;
    }
    assert!(
        out.contains("READ-ONLY-VISIBLE"),
        "只读根要读得到：{} / {}",
        out,
        err
    );
    assert_eq!(code, Some(0), "{} / {}", out, err);

    // ② 只读根写不进。
    let target = shared.join("should-not-exist.txt");
    let (wcode, _wout, _werr) = run_launcher(&spec, &format!("echo x > {}", target.display()));
    assert!(!target.exists(), "只读根不该写得进");
    assert_ne!(wcode, Some(0), "写只读根应以非零退出");

    // ③ 读写根照旧写得进（对照：证明不是整条围栏坏了）。
    let ok = inside.join("ok.txt");
    let (ocode, _oout, oerr) = run_launcher(&spec, &format!("echo ok > {}", ok.display()));
    assert!(ok.exists(), "读写根要写得进：{}", oerr);
    assert_eq!(ocode, Some(0), "{}", oerr);
}

/// **共享区产品契约**：agent 的围栏只放行它自己的沙箱，共享主副本在 rw 之外——
/// 模块工具进程因此绕不过 work_pull / work_push 直接读写共享区（工具层那一半由 workspace 的用例钉住）。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn shared_area_is_outside_the_agent_fence() {
    let sandbox = scratch("shared-area-sandbox");
    let shared = scratch("shared-area-work");
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT").unwrap();
    // 运行期 agent 的真实形态：rw = [沙箱]，共享区不在其中。
    let spec = job_json(std::slice::from_ref(&sandbox), &sandbox, false);

    // 沙箱里写得进（对照：不是整条围栏坏了）。
    let ok = sandbox.join("out.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", ok.display()), &[]);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "沙箱要写得进：{}", err);
    assert!(ok.exists(), "沙箱要写得进：{}", err);

    // 共享区写不进、读不到：共享区不在 rw，围栏这一层就挡住了。
    let target = shared.join("pwn.txt");
    let (_wc, _wo, _we) = run_launcher(&spec, &format!("echo x > {}", target.display()));
    assert!(!target.exists(), "共享区不该被工具进程直接写");
    let (_rc, ro, _re) = run_launcher(&spec, &format!("cat {}", planted.display()));
    assert!(
        !ro.contains("SHARED-CONTENT"),
        "共享区不该被工具进程直接读：{}",
        ro
    );
}

/// **plain（单树直写）契约**：不版本化时共享树就是可写工作树——围栏把它当可写根整棵授，
/// 写得进、读得到，根外照旧挡。与 versioned 的 `shared_area_is_outside_the_agent_fence` 相反：
/// 那一条共享区在 rw 之外被挡，这一条共享区就是 rw 本身（home）。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn plain_shared_tree_is_the_writable_home() {
    let shared = scratch("plain-shared-home");
    let outside = scratch("plain-shared-outside");
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT").unwrap();
    // plain 运行期形态：共享树就是可写根（home），不在只读面。
    let spec = job_json(std::slice::from_ref(&shared), &shared, false);

    // 共享树里写得进（versioned 下这一写会被挡）。
    let ok = shared.join("out.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", ok.display()), &[]);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "plain：共享树要写得进：{}", err);
    assert!(ok.exists(), "plain：共享树要写得进：{}", err);

    // 共享树里读得到。
    let (rc, ro, re) = run_launcher(&spec, &format!("cat {}", planted.display()));
    assert!(
        ro.contains("SHARED-CONTENT"),
        "plain：共享树要读得到：{} / {}",
        ro,
        re
    );
    assert_eq!(rc, Some(0), "{}", re);

    // 根外写不进（对照：围栏仍在收窄，plain 不是把围栏拆了）。
    let target = outside.join("pwn.txt");
    let (_wc, _wo, _we) = run_launcher(&spec, &format!("echo x > {}", target.display()));
    assert!(!target.exists(), "plain：共享树之外不该写得进");
}

/// **模块目录对 agent 只读**（策略层把模块根放进 `ro_tree`、只把 `userdata/` 放进 `rw`）：
/// 模块代码写不进、目录读得到、`userdata/` 写得进。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 主机：本探针只在 Linux 真机上跑"
)]
#[test]
fn module_dir_is_read_only_but_userdata_is_writable() {
    let module = scratch("fence-module");
    let userdata = module.join("userdata");
    std::fs::create_dir_all(&userdata).unwrap();
    let script = module.join("script.py");
    std::fs::write(&script, "print(1)\n").unwrap();
    // 运行期形态：rw = [userdata]，ro_tree = [模块根]，cwd = 模块根。
    let spec = job_json_tree(
        std::slice::from_ref(&userdata),
        std::slice::from_ref(&module),
        &module,
        "",
        false,
        None,
    );
    let (_, _, _, events) = run_launcher_events(&spec, "true", &[]);
    if unenforced(&events, "fs") {
        return;
    }
    // 模块代码写不进。
    let (code, _out, werr) = run_launcher(&spec, &format!("echo x > {}", script.display()));
    assert_ne!(code, Some(0), "模块目录对 agent 只读：{}", werr);
    // 模块目录读得到（ro_tree 递归可读的对照）。
    let (rc, rout, rerr) = run_launcher(&spec, &format!("cat {}", script.display()));
    assert!(
        rout.contains("print(1)"),
        "模块目录要读得到：code={:?} out={} err={}",
        rc,
        rout,
        rerr
    );
    // userdata 写得进（对照：不是整条围栏坏了）。
    let ok = userdata.join("state.json");
    let (ocode, _oout, oerr) = run_launcher(&spec, &format!("echo ok > {}", ok.display()));
    assert!(ok.exists(), "userdata 要写得进：{}", oerr);
    assert_eq!(ocode, Some(0), "{}", oerr);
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
