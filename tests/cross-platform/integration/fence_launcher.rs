//! 目的：钉跨平台守门进程的退出码、围栏失败与超时杀树契约。
//! 管：围栏失败如实报、退出码回传、超时杀整棵进程树、verify 三种判定。
//! 不管：平台围栏机制本身（tests/<平台>/）。
//! 联动：src/guard/、rules/testing/levels.md。

use crate::probe::{
    FENCE_FAILED, bin, job_json, kill_like_runtime, python_command, run_launcher,
    run_launcher_events, scratch, spawn_fenced, wait,
};
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn fence_failure_is_reported_honestly() {
    // 围栏参数非法 = 守门进程如实报错并退出 FENCE_FAILED，绝不无围栏地跑命令。
    let dir = scratch("bad-spec");
    let out = Command::new(bin())
        .arg("--fence-run")
        .arg("这不是 JSON")
        .arg("--")
        .arg("echo 不该被执行")
        .output()
        .expect("跑守门进程");
    assert_eq!(
        out.status.code(),
        Some(FENCE_FAILED),
        "围栏装不上必须如实失败"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("fence.bad-job"),
        "要按稳定 ASCII 锚点说明原因（面向用户的结论才有结构化回报，这条走排障通道）"
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("不该被执行"),
        "命令不得执行"
    );
    let _ = dir;
}

#[test]
fn a_tool_exiting_111_is_not_a_fence_failure() {
    // 退出码 111 同时是 FENCE_FAILED 与某个工具自己的约定：靠通道里的 exec 事件区分——
    // 命令真跑过就不是「没有进入围栏」，回执那边由 fence_refused_to_run 判（见 process 的单测）。
    let dir = scratch("tool-111");
    let (code, out, err, events) = run_launcher_events(
        &job_json(std::slice::from_ref(&dir), &dir, false),
        "exit 111",
        &[],
    );
    assert_eq!(
        code,
        Some(FENCE_FAILED),
        "退出码如实回传：{} / {}",
        out,
        err
    );
    assert!(
        events.exec(),
        "命令确实跑过，通道里必须有 exec 事件：{}",
        events.describe()
    );
    assert!(
        events.refused_on("fs").is_none() && events.refused_on("net").is_none(),
        "没有哪一项被拒绝，不许冒充围栏拒绝：{}",
        events.describe()
    );
}

#[test]
fn launcher_runs_the_command_and_passes_its_exit_code() {
    // prepared = false = Windows 未授权机器上的真实路径：守门进程不装容器；Unix 仍按平台围栏跑，Windows 如实降级。
    let dir = scratch("ok");
    let (code, out, err) = run_launcher(
        &job_json(std::slice::from_ref(&dir), &dir, false),
        "echo hello-from-tool",
    );
    assert_eq!(code, Some(0), "退出码要如实回传：{} / {}", out, err);
    assert!(out.contains("hello-from-tool"), "{}", out);
}

#[test]
fn killing_the_guarded_process_takes_the_whole_tree_with_it() {
    // 工具里 fork 出来的孙进程必须跟着死（不留孤儿）：让孙进程 5 秒后写标记，1.5 秒就杀，
    // 之后等够了再断言标记不存在——存在即说明有孤儿活下来了。
    let dir = scratch("tree");
    let late = dir.join("late.txt");
    let path = late.to_string_lossy().replace('\\', "/");
    // 孙进程：5 秒后写标记，然后父进程长睡——被围栏连根杀掉时它不该活下来。
    #[cfg(windows)]
    let grandchild = format!("cmd /C ping -n 6 127.0.0.1 > nul & echo late> {}", path);
    #[cfg(not(windows))]
    let grandchild = format!("sleep 5; echo late > {}", path);
    #[cfg(windows)]
    let spawn = format!(
        "import subprocess,time;subprocess.Popen(['cmd','/C','{}']);time.sleep(30)",
        grandchild
    );
    #[cfg(not(windows))]
    let spawn = format!(
        "import subprocess,time;subprocess.Popen(['sh','-c','{}']);time.sleep(30)",
        grandchild
    );
    let script = spawn;
    let command = match python_command(&script) {
        Some(c) => c,
        None => {
            eprintln!("[探针] 本机没有 python，跳过进程树围栏探针（不静默当作通过）");
            return;
        }
    };
    let mut child = spawn_fenced(&job_json(std::slice::from_ref(&dir), &dir, false), &command);
    wait(Duration::from_millis(1500));
    kill_like_runtime(&mut child);
    let deadline = Instant::now() + Duration::from_secs(7);
    while Instant::now() < deadline {
        if late.exists() {
            panic!("超时后仍有孤儿进程活着（孙进程写下了 {}）", late.display());
        }
        wait(Duration::from_millis(250));
    }
}
/// 机制验证协议（跨平台）：`--fence-verify` **不装围栏、不写权限项**，只如实报三态之一。
/// 三种结论各自是什么由平台探针验收（tests/<平台>/），这里钉的是**协议**：
/// 任何平台都必须给出可判定的结论，不能空着、也不能把"装不上"说成别的。
#[test]
fn fence_verify_always_reports_one_of_three_verdicts() {
    use crate::probe::{job_json, verdict_is_broken, verdict_is_env_unavailable, verify_fence};
    let dir = scratch("verify-contract");
    // prepared = false = 未授权机器上的真实形态：外层不写 ACL，只问机制能不能强制住。
    let spec = job_json(std::slice::from_ref(&dir), &dir, false);
    let verdict = verify_fence(&spec, "echo hi");
    assert!(
        verdict == "enforced"
            || verdict_is_env_unavailable(&verdict)
            || verdict_is_broken(&verdict),
        "结论必须是三态之一，不能是别的：{}",
        verdict
    );
    // 验证不改本机状态：目录里不该多出任何东西。
    let extra: Vec<String> = std::fs::read_dir(&dir)
        .expect("读验证落点")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        extra.is_empty(),
        "机制验证不该在落点里留下任何东西：{:?}",
        extra
    );
}
