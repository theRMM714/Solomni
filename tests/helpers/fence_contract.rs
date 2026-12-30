//! 目的：Linux（Landlock）与 macOS（seatbelt）共用的文件系统围栏契约探针主体。
//! 管：以 FencePlan 驱动守门进程，断言写入/越界、降级照跑、enforced 事件、只读根、共享区、plain 共享树与模块目录只读契约。
//! 不管：平台特有探针（网络开关、UDP/AF_UNIX、node/openssl、doctor）与 #[test]/ignore 声明（留在平台探针文件）。
//! 联动：tests/helpers/probe.rs、tests/linux/probes/fence.rs、tests/macos/probes/fence.rs。

use crate::probe::{
    job_json, job_json_ro, job_json_tree, run_launcher_env, run_launcher_events, scratch,
    unenforced,
};
use std::io::{BufRead, BufReader, Read, Write};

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

/// 目的：【真机】长驻服务（按行收发的外部进程）在模块作用域围栏里能持续工作，边界与一次性调用一致：
///   模块目录只读、userdata 可写、模块外数据读不到也写不进；杀整棵进程树后不残留。
/// 约束：Windows 上会写目录 ACL / 建 AppContainer profile（调用方负责 skip_unless_live 与收尾）；
///   本机装不上围栏或没有 python 时如实打 `[探针]` 跳过，不是通过。
pub fn long_lived_process_keeps_boundary(extra: &[(&str, &str)]) {
    let root = scratch("fence-long-lived");
    #[cfg(windows)]
    let _cleanup = crate::probe::fence_cleanup(&root);
    let module = root.join("module");
    let tools = module.join("tools");
    let userdata = root.join("userdata");
    let outside = root.join("outside");
    for dir in [&tools, &userdata, &outside] {
        std::fs::create_dir_all(dir).expect("建夹具目录");
    }
    std::fs::write(outside.join("secret.txt"), "LONG-LIVED-SECRET\n").expect("写模块外数据");
    let Some(python) = crate::probe::python_name() else {
        eprintln!("[探针] 本机找不到 python，跳过长驻服务围栏探针");
        return;
    };
    let slash = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    let script = format!(
        r#"import sys
USERDATA = {userdata:?}
OUTSIDE = {outside:?}
for line in sys.stdin:
    cmd = line.strip()
    if cmd == "check":
        parts = []
        try:
            with open(USERDATA + "/probe.txt", "w") as f:
                f.write("OK")
            parts.append("WRITE-OK")
        except Exception:
            parts.append("WRITE-DENIED")
        try:
            with open(OUTSIDE + "/secret.txt", "r") as f:
                data = f.read()
            parts.append("SECRET-LEAK" if "SECRET" in data else "READ-OTHER")
        except Exception:
            parts.append("READ-DENIED")
        try:
            with open(OUTSIDE + "/probe.txt", "w") as f:
                f.write("BAD")
            parts.append("OUTSIDE-WRITE-OK")
        except Exception:
            parts.append("OUTSIDE-WRITE-DENIED")
        sys.stdout.write("RESULT " + " ".join(parts) + "\n")
        sys.stdout.flush()
    elif cmd == "quit":
        break
"#,
        userdata = slash(&userdata),
        outside = slash(&outside),
    );
    std::fs::write(tools.join("service.py"), script).expect("写长驻服务夹具");
    let command = format!("{python} tools/service.py");
    // 运行期形态（plan_for_service）：rw = [userdata]，ro_tree = [模块根]，cwd = 模块根。
    let ledger = root.join("data").join("state");
    let spec = {
        let inner = job_json_tree(
            std::slice::from_ref(&userdata),
            std::slice::from_ref(&module),
            &module,
            "fence-long-lived",
            true,
            Some(&root),
        );
        let inner = inner
            .trim_end()
            .strip_suffix('}')
            .expect("作业 JSON 要以 } 收尾")
            .to_string();
        format!(
            "{inner},\"ledger_dir\":\"{}\"}}",
            ledger.to_string_lossy().replace('\\', "/")
        )
    };
    #[cfg(windows)]
    {
        let (gcode, gout, gerr) = crate::probe::prepare_fence_env(&spec, &command, extra);
        if crate::probe::prepare_was_refused(&gerr) {
            eprintln!(
                "[探针] 本机写不了围栏授权，跳过长驻服务围栏探针：{}",
                gerr.trim()
            );
            return;
        }
        assert_eq!(gcode, Some(0), "围栏授权应当授上：{}{}", gout, gerr);
    }
    // 先跑一次一次性命令确认机制真装上；环境不允许就如实跳过。
    let (pre_code, pre_out, pre_err, events) =
        run_launcher_events(&spec, "echo FENCE-PREFLIGHT", extra);
    if unenforced(&events, "fs") {
        return;
    }
    assert!(
        events.enforced(),
        "围栏要真装上（不是降级）：{}",
        events.describe()
    );
    assert_eq!(pre_code, Some(0), "预检应当跑通：{}{}", pre_out, pre_err);

    let mut child = crate::probe::spawn_fenced_env(&spec, &command, extra);
    let mut stdin = child.stdin.take().expect("stdin 管道");
    let stdout = child.stdout.take().expect("stdout 管道");
    let stderr = child.stderr.take().expect("stderr 管道");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(line) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let mut e = stderr;
        let _ = e.read_to_string(&mut s);
        s
    });
    let ask = |stdin: &mut std::process::ChildStdin,
               rx: &std::sync::mpsc::Receiver<String>,
               cmd: &str|
     -> String {
        stdin.write_all(cmd.as_bytes()).expect("写服务 stdin");
        stdin.write_all(b"\n").expect("写服务 stdin 换行");
        stdin.flush().expect("刷新服务 stdin");
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(30)) {
                Ok(line) if line.starts_with("RESULT ") => return line,
                Ok(_) => continue,
                Err(_) => panic!("长驻服务 30 秒内没有回执（可能没起来或被围栏挡住）"),
            }
        }
    };
    let first = ask(&mut stdin, &rx, "check");
    assert!(
        first.contains("WRITE-OK"),
        "长驻服务要写得进自己的 userdata：{}",
        first
    );
    assert!(
        first.contains("READ-DENIED") && !first.contains("SECRET-LEAK"),
        "长驻服务读不到模块外数据：{}",
        first
    );
    assert!(
        first.contains("OUTSIDE-WRITE-DENIED") && !first.contains("OUTSIDE-WRITE-OK"),
        "长驻服务写不进模块外路径：{}",
        first
    );
    // 第二次调用仍在同一进程里：进程没有因为一次调用结束就被收掉。
    let second = ask(&mut stdin, &rx, "check");
    assert_eq!(first, second, "第二次按行调用应仍可用且边界不变");
    stdin.write_all(b"quit\n").expect("写 quit");
    stdin.flush().expect("刷新 quit");
    drop(stdin);
    crate::probe::kill_like_runtime(&mut child);
    let _ = reader.join();
    let err_text = err_reader.join().unwrap_or_default();
    assert!(
        userdata.join("probe.txt").exists(),
        "userdata 的写入应当落盘；服务 stderr：{}",
        err_text
    );
    assert!(
        !outside.join("probe.txt").exists(),
        "模块外不该出现服务写的文件"
    );
}
