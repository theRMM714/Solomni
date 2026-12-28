//! 目的：Linux（Landlock）与 macOS（seatbelt）共用的文件系统围栏契约探针主体。
//! 管：以 FencePlan 驱动守门进程，断言写入/越界、降级照跑、enforced 事件、只读根、共享区、plain 共享树与模块目录只读契约。
//! 不管：平台特有探针（网络开关、UDP/AF_UNIX、node/openssl、doctor）与 #[test]/ignore 声明（留在平台探针文件）。
//! 联动：tests/helpers/probe.rs、tests/linux/probes/fence.rs、tests/macos/probes/fence.rs。

use crate::probe::{
    job_json, job_json_ro, job_json_tree, run_launcher_env, run_launcher_events, scratch,
    unenforced,
};

/// 跑一次守门进程：Linux 不补环境，macOS 由调用方带上 profile 排障开关。
fn launcher(spec: &str, command: &str, extra: &[(&str, &str)]) -> (Option<i32>, String, String) {
    run_launcher_env(spec, command, extra)
}

/// 目的：根内写得进、根外读不到；标准重定向 /dev/null 可用。
pub fn denies_outside_paths_and_allows_the_given_roots(extra: &[(&str, &str)]) {
    let inside = scratch("fence-inside");
    let outside = scratch("fence-outside");
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "SECRET-DO-NOT-LEAK").unwrap();
    // prepared = false：平台机制在守门进程里自足，没有"外层先授权"这一步。
    let spec = job_json(std::slice::from_ref(&inside), &inside, false);

    // 允许的根里：写得进。
    let (code, out, err, events) = run_launcher_events(
        &spec,
        &format!("echo ok > {}", inside.join("x.txt").display()),
        extra,
    );
    // 规则被内核拒 = 我们写错了（响亮失败）；本机内核不能围栏 = 环境结论（如实跳过，不算通过）。
    if unenforced(&events, "fs") {
        return;
    }
    if !inside.join("x.txt").exists() {
        // 只报「没写进去」太薄：再跑一条不碰文件系统的命令（shell 内建 true）做对照，
        // 用来分辨「连 shell 都起不来」（规则太紧 / 进程加载器层）与「只有写被挡」（路径规则层）。
        let (tcode, tout, terr) = launcher(&spec, "true", extra);
        panic!(
            "允许的根里应当写得进：{} / {} / [对照] true → code={:?} out={} err={}",
            out, err, tcode, tout, terr
        );
    }
    assert_eq!(code, Some(0), "{} / {}", out, err);

    // 标准重定向：/dev/null 是设备节点，基线必须给它写权（`2>/dev/null` 的脚本习语不能 EACCES）。
    let (null_code, null_out, null_err) =
        launcher(&spec, "echo dropped >/dev/null && echo DEVNULL-OK", extra);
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
    let (code, out, err) = launcher(&spec, &format!("cat {}", secret.display()), extra);
    assert!(
        !out.contains("SECRET-DO-NOT-LEAK"),
        "越界读必须拿不到：{} / {}",
        out,
        err
    );
    assert_ne!(code, Some(0), "越界读应以非零退出：{} / {}", out, err);
    // 判据只有「拿不到 + 非零退出」：回执不声称失败原因。
}

/// 目的：区分"本机不允许"与"我们写错了"的机制验证结论。
/// 约束：三态都要认——本机围栏装得上（真机 CI 就是这一态）照常通过，env-unavailable 如实跳过，只有 broken 才响亮失败。
pub fn verify_separates_env_unavailable_from_broken_rules(mechanism: &str, subject: &str) {
    use crate::probe::{verdict_is_broken, verdict_is_env_unavailable, verify_fence};
    let dir = scratch("fence-verify");
    // 单元素切片用 from_ref：`&[dir.clone()]` 是多余的 clone（clippy 会点名）。
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let verdict = verify_fence(&spec, "true");
    if verdict_is_env_unavailable(&verdict) {
        eprintln!(
            "[探针] 本机 {mechanism} 不产生实际约束（环境结论，如实跳过）：{}",
            verdict
        );
        return;
    }
    assert!(
        !verdict_is_broken(&verdict),
        "本机 {mechanism} 有效时{subject}就该装得上，装不上就是我们写错了：{}",
        verdict
    );
}

/// 目的：覆盖测试专用注入的本机不允许一路：结论是 env-unavailable（不是 broken），守门进程照常执行命令。
/// 约束：这条分支在正常 runner 上碰不到，只能靠注入开关确定性地覆盖。
pub fn env_unavailable_degrades_and_still_runs_the_command() {
    use crate::probe::{
        SELFCHECK_FAIL_FLAG, verdict_is_broken, verdict_is_env_unavailable, verify_fence_with,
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

/// 目的：围栏真装上时守门进程要正面说出来（`enforced` 事件）：回执的可达范围只认这条凭据。
/// 约束：本机机制不产生实际约束时如实跳过——“没有降级”不能当“有围栏”。
pub fn enforced_run_reports_that_the_fence_held(extra: &[(&str, &str)]) {
    let dir = scratch("fence-enforced");
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let (code, out, err, events) = run_launcher_events(
        &spec,
        &format!("echo ok > {}", dir.join("ran.txt").display()),
        extra,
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

/// 目的：只读根读得到、写不进，而读写根照旧写得进。
/// 约束：三件事分开断言，才能区分"只读位生效"与"整条围栏坏了"。
pub fn read_only_roots_are_readable_but_not_writable(extra: &[(&str, &str)]) {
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
        run_launcher_events(&spec, &format!("cat {}", secret.display()), extra);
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
    let (wcode, _wout, _werr) = launcher(&spec, &format!("echo x > {}", target.display()), extra);
    assert!(!target.exists(), "只读根不该写得进");
    assert_ne!(wcode, Some(0), "写只读根应以非零退出");

    // ③ 读写根照旧写得进（对照：证明不是整条围栏坏了）。
    let ok = inside.join("ok.txt");
    let (ocode, _oout, oerr) = launcher(&spec, &format!("echo ok > {}", ok.display()), extra);
    assert!(ok.exists(), "读写根要写得进：{}", oerr);
    assert_eq!(ocode, Some(0), "{}", oerr);
}

/// 目的：共享区在 agent 的围栏之外——只放行它自己的沙箱，共享主副本在 rw 之外。
/// 约束：模块工具进程因此绕不过 work_add / work_push 直接读写共享区（工具层那一半由 workspace 的用例钉住）。
pub fn shared_area_is_outside_the_agent_fence(extra: &[(&str, &str)]) {
    let sandbox = scratch("shared-area-sandbox");
    let shared = scratch("shared-area-work");
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT").unwrap();
    // 运行期 agent 的真实形态：rw = [沙箱]，共享区不在其中。
    let spec = job_json(std::slice::from_ref(&sandbox), &sandbox, false);

    // 沙箱里写得进（对照：不是整条围栏坏了）。
    let ok = sandbox.join("out.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", ok.display()), extra);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "沙箱要写得进：{}", err);
    assert!(ok.exists(), "沙箱要写得进：{}", err);

    // 共享区写不进、读不到：共享区不在 rw，围栏这一层就挡住了。
    let target = shared.join("pwn.txt");
    let (_wc, _wo, _we) = launcher(&spec, &format!("echo x > {}", target.display()), extra);
    assert!(!target.exists(), "共享区不该被工具进程直接写");
    let (_rc, ro, _re) = launcher(&spec, &format!("cat {}", planted.display()), extra);
    assert!(
        !ro.contains("SHARED-CONTENT"),
        "共享区不该被工具进程直接读：{}",
        ro
    );
}

/// 目的：plain（单树直写）契约——共享树就是可写工作树（rw 本身），写得进、读得到，根外照旧挡。
/// 约束：与 versioned 的 `shared_area_is_outside_the_agent_fence` 相反，那一条共享区在 rw 之外被挡。
pub fn plain_shared_tree_is_the_writable_home(extra: &[(&str, &str)]) {
    let shared = scratch("plain-shared-home");
    let outside = scratch("plain-shared-outside");
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT").unwrap();
    // plain 运行期形态：共享树就是可写根（home），不在只读面。
    let spec = job_json(std::slice::from_ref(&shared), &shared, false);

    // 共享树里写得进（versioned 下这一写会被挡）。
    let ok = shared.join("out.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok > {}", ok.display()), extra);
    if unenforced(&events, "fs") {
        return;
    }
    assert_eq!(code, Some(0), "plain：共享树要写得进：{}", err);
    assert!(ok.exists(), "plain：共享树要写得进：{}", err);

    // 共享树里读得到。
    let (rc, ro, re) = launcher(&spec, &format!("cat {}", planted.display()), extra);
    assert!(
        ro.contains("SHARED-CONTENT"),
        "plain：共享树要读得到：{} / {}",
        ro,
        re
    );
    assert_eq!(rc, Some(0), "{}", re);

    // 根外写不进（对照：围栏仍在收窄，plain 不是把围栏拆了）。
    let target = outside.join("pwn.txt");
    let (_wc, _wo, _we) = launcher(&spec, &format!("echo x > {}", target.display()), extra);
    assert!(!target.exists(), "plain：共享树之外不该写得进");
}

/// 目的：模块目录对 agent 只读、`userdata/` 可写——策略层把模块根放进 `ro_tree`、只把 `userdata/` 放进 `rw`。
/// 约束：模块代码写不进、目录读得到、`userdata/` 写得进。
pub fn module_dir_is_read_only_but_userdata_is_writable(extra: &[(&str, &str)]) {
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
    let (_, _, _, events) = run_launcher_events(&spec, "true", extra);
    if unenforced(&events, "fs") {
        return;
    }
    // 模块代码写不进。
    let (code, _out, werr) = launcher(&spec, &format!("echo x > {}", script.display()), extra);
    assert_ne!(code, Some(0), "模块目录对 agent 只读：{}", werr);
    // 模块目录读得到（ro_tree 递归可读的对照）。
    let (rc, rout, rerr) = launcher(&spec, &format!("cat {}", script.display()), extra);
    assert!(
        rout.contains("print(1)"),
        "模块目录要读得到：code={:?} out={} err={}",
        rc,
        rout,
        rerr
    );
    // userdata 写得进（对照：不是整条围栏坏了）。
    let ok = userdata.join("state.json");
    let (ocode, _oout, oerr) = launcher(&spec, &format!("echo ok > {}", ok.display()), extra);
    assert!(ok.exists(), "userdata 要写得进：{}", oerr);
    assert_eq!(ocode, Some(0), "{}", oerr);
}
