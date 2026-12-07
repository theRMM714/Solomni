//! 目的：seatbelt 探针：真机验收 macOS 文件系统围栏与网络开关。
//! 管：根内写得进/根外读不到、net 开关、env 不可用与 profile 被拒分开、只读根、共享区与模块目录、plain 共享树可写。
//! 不管：其它平台。
//! 联动：src/guard/、守门进程 --fence-run、SOLOMNI_FENCE_PROFILE=1。

use crate::probe::{job_json, run_launcher_env, run_launcher_events, scratch, unenforced};

#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn fence_denies_outside_paths_and_allows_the_given_roots() {
    // 排障开关不在运行期白名单里，由探针自己带给守门进程（探针的环境与运行期一致，见 probe.rs）。
    let profile: &[(&str, &str)] = &[("SOLOMNI_FENCE_PROFILE", "1")];
    let inside = scratch("fence-inside");
    let outside = scratch("fence-outside");
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "SECRET-DO-NOT-LEAK").unwrap();
    // prepared = false：macOS 的 seatbelt 在守门进程里自足，没有"外层先授权"这一步。
    let spec = job_json(std::slice::from_ref(&inside), &inside, false);

    // 允许的根里：写得进。
    let (code, out, err, events) = run_launcher_events(
        &spec,
        &format!("echo ok > {}", inside.join("x.txt").display()),
        profile,
    );
    // profile 被拒 = 我们写错了（响亮失败）；本机该私有 ABI 失效 = 环境结论（如实跳过，不算通过）。
    if unenforced(&events, "fs") {
        return;
    }
    if !inside.join("x.txt").exists() {
        // 只报「没写进去」太薄：再跑一条不碰文件系统的命令（shell 内建 true）做对照，
        // 用来分辨「连 shell 都起不来」（进程/加载器层）与「只有写被挡」（路径规则层）。
        let (tcode, tout, terr) = run_launcher_env(&spec, "true", profile);
        panic!(
            "允许的根里应当写得进：{} / {} / [对照] true → code={:?} out={} err={}",
            out, err, tcode, tout, terr
        );
    }
    assert_eq!(code, Some(0), "{} / {}", out, err);

    // 标准重定向：/dev/null 是设备节点，基线必须给它写权（`2>/dev/null` 的脚本习语不能 EACCES）。
    let (null_code, null_out, null_err) =
        run_launcher_env(&spec, "echo dropped >/dev/null && echo DEVNULL-OK", profile);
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
    let (code, out, err) = run_launcher_env(&spec, &format!("cat {}", secret.display()), profile);
    assert!(
        !out.contains("SECRET-DO-NOT-LEAK"),
        "越界读必须拿不到：{} / {}",
        out,
        err
    );
    assert_ne!(code, Some(0), "越界读应以非零退出：{} / {}", out, err);
    // 判据只有「拿不到 + 非零退出」：回执不声称失败原因。
}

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

/// 未授权时段（`prepared = false`）的机制验证：把"本机 ABI 失效"与"我们的 profile 写错"分开。
/// 与 `fence_denies_outside_paths_and_allows_the_given_roots` 同一把尺子，只是这里要的是**结论**，不是跑命令。
/// **三态都要认**：本机 seatbelt 装得上（真机 CI 就是这一态，断言要照它过）也走这一条；
/// 只有既不是装上了、也不是本机不允许的结论才该响亮失败（那才是"profile 写错"）。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn verify_separates_env_unavailable_from_a_rejected_profile() {
    use crate::probe::{job_json, verdict_is_broken, verdict_is_env_unavailable, verify_fence};
    let dir = scratch("fence-verify");
    // 单元素切片用 from_ref：`&[dir.clone()]` 是多余的 clone（clippy 会点名）。
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let verdict = verify_fence(&spec, "true");
    if verdict_is_env_unavailable(&verdict) {
        eprintln!(
            "[探针] 本机 seatbelt 不产生实际约束（环境结论，如实跳过）：{}",
            verdict
        );
        return;
    }
    assert!(
        !verdict_is_broken(&verdict),
        "本机 seatbelt 有效时 profile 就该装得上，装不上就是 profile 写错：{}",
        verdict
    );
}
/// 未授权时段 + **本机不允许**这一路（测试专用注入）：结论必须是 env-unavailable（不是 broken），
/// 而且守门进程要**照常执行命令**（如实降级，不是拒绝执行）——这条分支正常 runner 上碰不到。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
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
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn enforced_run_reports_that_the_fence_held() {
    use crate::probe::{job_json, run_launcher_events, scratch, unenforced};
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
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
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
/// seatbelt 的 profile 排障开关与既有探针一致。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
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
    let profile: &[(&str, &str)] = &[("SOLOMNI_FENCE_PROFILE", "1")];
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", ok.display()), profile);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "沙箱要写得进：{}", err);
    assert!(ok.exists(), "沙箱要写得进：{}", err);

    // 共享区写不进、读不到：共享区不在 rw，围栏这一层就挡住了。
    let target = shared.join("pwn.txt");
    let (_wc, _wo, _we) =
        run_launcher_env(&spec, &format!("echo x > {}", target.display()), profile);
    assert!(!target.exists(), "共享区不该被工具进程直接写");
    let (_rc, ro, _re) = run_launcher_env(&spec, &format!("cat {}", planted.display()), profile);
    assert!(
        !ro.contains("SHARED-CONTENT"),
        "共享区不该被工具进程直接读：{}",
        ro
    );
}

/// **plain（单树直写）契约**：共享树就是可写工作树，写得进、读得到、根外挡。
/// 与 versioned 的 `shared_area_is_outside_the_agent_fence` 相反。seatbelt profile 排障开关与既有探针一致；
/// 本机 fs 围栏失效（新版 macOS 的 sandbox_init 不产生实际约束）时如实跳过。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn plain_shared_tree_is_the_writable_home() {
    let profile: &[(&str, &str)] = &[("SOLOMNI_FENCE_PROFILE", "1")];
    let shared = scratch("plain-shared-home");
    let outside = scratch("plain-shared-outside");
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT").unwrap();
    let spec = job_json(std::slice::from_ref(&shared), &shared, false);

    let ok = shared.join("out.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", ok.display()), profile);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "plain：共享树要写得进：{}", err);
    assert!(ok.exists(), "plain：共享树要写得进：{}", err);

    let (rc, ro, re) = run_launcher_env(&spec, &format!("cat {}", planted.display()), profile);
    assert!(
        ro.contains("SHARED-CONTENT"),
        "plain：共享树要读得到：{} / {}",
        ro,
        re
    );
    assert_eq!(rc, Some(0), "{}", re);

    let target = outside.join("pwn.txt");
    let (_wc, _wo, _we) =
        run_launcher_env(&spec, &format!("echo x > {}", target.display()), profile);
    assert!(!target.exists(), "plain：共享树之外不该写得进");
}

/// **模块目录对 agent 只读**（策略层把模块根放进 `ro_tree`、只把 `userdata/` 放进 `rw`）：
/// 模块代码写不进、目录读得到、`userdata/` 写得进。
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "非 macOS 主机：本探针只在 macOS 真机上跑"
)]
#[test]
fn module_dir_is_read_only_but_userdata_is_writable() {
    use crate::probe::{job_json_tree, run_launcher, scratch};
    let profile: &[(&str, &str)] = &[("SOLOMNI_FENCE_PROFILE", "1")];
    let module = scratch("fence-module");
    let userdata = module.join("userdata");
    std::fs::create_dir_all(&userdata).unwrap();
    let script = module.join("script.py");
    std::fs::write(&script, "print(1)\n").unwrap();
    let spec = job_json_tree(
        std::slice::from_ref(&userdata),
        std::slice::from_ref(&module),
        &module,
        "",
        false,
        None,
    );
    let (_, _, _, events) = run_launcher_events(&spec, "true", profile);
    if unenforced(&events, "fs") {
        return;
    }
    let (code, _out, werr) = run_launcher(&spec, &format!("echo x > {}", script.display()));
    assert_ne!(code, Some(0), "模块目录对 agent 只读：{}", werr);
    let (rc, rout, rerr) = run_launcher(&spec, &format!("cat {}", script.display()));
    assert!(
        rout.contains("print(1)"),
        "模块目录要读得到：code={:?} out={} err={}",
        rc,
        rout,
        rerr
    );
    let ok = userdata.join("state.json");
    let (ocode, _oout, oerr) = run_launcher(&spec, &format!("echo ok > {}", ok.display()));
    assert!(ok.exists(), "userdata 要写得进：{}", oerr);
    assert_eq!(ocode, Some(0), "{}", oerr);
}
