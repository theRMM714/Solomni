//! 目的：Windows 容器 profile 建删跨进程锁的真机回归——两个进程并发对同一容器身份建 profile，两者都成功。
//! 管：经真实守门进程（`--fence-run`）并发执行同一 lease + tag 的容器调用，断言两次都真进容器（`enforced`、无 fs 降级 / 无 E_ACCESSDENIED）；按既有台账回收路径清理后确认台账条目与 `%LOCALAPPDATA%/Packages` 下的 profile 都消失。
//! 不管：锁原语与锁名的纯逻辑（在 `crates/kernel/src/kernel/detail/container/windows/profile_lock.rs` 的单元测试）、别的平台。
//! 联动：`tests/helpers/probe.rs` 的夹具（`job_json_home` / `run_launcher_events` / `fence_cleanup`）、`tests/windows/probes/container.rs` 的容器探针；默认不跑，需 --fence-live。

use crate::probe::{
    bin, env_blocks_container, fence_cleanup, job_json_home, run_launcher_events, scratch,
    skip_unless_live,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::{SystemTime, UNIX_EPOCH};

/// 目的：同一身份并发建 profile 的轮数——每轮换一个全新 lease（新 profile 名），让竞争每次都发生在「profile 尚不存在」时。
const ROUNDS: usize = 8;

/// 目的：读这个夹具根台账里记着的全部容器 profile 名（`--fence-ledger` 的 JSON；没有台账就是空）。
fn ledger_profile_names(root: &Path) -> Vec<String> {
    let out = std::process::Command::new(bin())
        .arg("--root")
        .arg(root)
        .arg("--fence-ledger")
        .output()
        .expect("读围栏台账");
    let Ok(view) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return Vec::new();
    };
    view["entries"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter(|e| e["kind"] == "profile")
                .filter_map(|e| e["path"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// 【真机并发探针】两个守门进程并发对同一容器身份走 `ensure_profile`。
/// 没有跨进程锁时，同名 `CreateAppContainerProfile` 的并发可能让其中一方拿到 E_ACCESSDENIED（探针表现为 env-blocked 降级成宿主执行）。
/// 判据：两个进程都在容器里跑完（`enforced` 且无 fs 降级）、退出码 0、输出各自带标记；
/// 跑完后按根台账回收，台账条目与 `%LOCALAPPDATA%/Packages` 下的 profile 都要消失（名字在 `PROFILE_PREFIX` 下，`--fence-clean` 也覆盖得到）。
#[test]
fn two_processes_creating_one_profile_concurrently_both_succeed() {
    if skip_unless_live("two_processes_creating_one_profile_concurrently_both_succeed") {
        return;
    }
    let root = scratch("profile-lock-concurrent");
    let cleanup = fence_cleanup(&root);
    let sandbox = root.join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("建夹具沙箱");
    // 每轮都用一个从未用过的 lease：上一轮 / 上一次运行残留的同名 profile 会让创建退化成 E_ALREADY_EXISTS，竞争就验不到了。
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for round in 0..ROUNDS {
        let lease = format!("profile-lock-{nonce}-{round}");
        let spec = job_json_home(
            std::slice::from_ref(&sandbox),
            &PathBuf::from("C:\\Windows\\System32"),
            &lease,
            true,
            &root,
        );
        let barrier = Arc::new(Barrier::new(2));
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = ["PROFILE-LOCK-A", "PROFILE-LOCK-B"]
                .into_iter()
                .map(|mark| {
                    let spec = spec.clone();
                    let barrier = Arc::clone(&barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        run_launcher_events(&spec, &format!("echo {mark}"), &[])
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("守门进程线程"))
                .collect()
        });
        for (code, out, err, events) in results {
            if env_blocks_container(&events) {
                eprintln!(
                    "[探针] 本环境不允许容器围栏，无法验证容器 profile 并发创建（环境结论，如实跳过）：{}",
                    events.describe()
                );
                return;
            }
            assert_eq!(code, Some(0), "容器里应当跑得起来：{} / {}", out, err);
            assert!(
                events.enforced(),
                "围栏要真装上（降级成宿主执行会让并发创建断言失去意义）：{}",
                events.describe()
            );
            assert!(
                events.degraded_on("fs").is_none(),
                "并发建同一 profile 不该出现 fs 降级（含 E_ACCESSDENIED → env-blocked）：{}",
                events.describe()
            );
            assert!(
                out.contains("PROFILE-LOCK-"),
                "命令输出要透传：{} / {}",
                out,
                err
            );
        }
    }
    let names = ledger_profile_names(&root);
    assert!(
        !names.is_empty(),
        "并发跑过容器后，台账里应当记下这些 profile"
    );
    assert!(
        names.iter().all(|n| n.starts_with("Solomni.Agent.")),
        "profile 名要在产品前缀下（--fence-clean 覆盖得到）：{:?}",
        names
    );
    // 既有回收路径：按这个夹具根的台账收尾（只撤本根的 profile / 授权，不做全机清扫）。
    cleanup.clean_now().expect("并发夹具应当按根收尾成功");
    assert!(
        ledger_profile_names(&root).is_empty(),
        "按根收尾后 profile 台账条目应当销掉"
    );
    if let Some(packages) =
        std::env::var_os("LOCALAPPDATA").map(|v| PathBuf::from(v).join("Packages"))
        && let Ok(entries) = std::fs::read_dir(&packages)
    {
        let still: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| names.iter().any(|want| want.eq_ignore_ascii_case(n)))
            .collect();
        assert!(
            still.is_empty(),
            "按根收尾后 profile 应当从 Packages 消失：{:?}",
            still
        );
    }
}
