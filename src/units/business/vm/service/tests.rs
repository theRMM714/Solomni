//! 目的：vm 用例面 VmService 的测试：guest 生命周期、按次围栏允许集、诊断与停机。
//! 管：本模块的公开契约与状态机行为；替身来自 `crate::tests::doubles`。
//! 不管：真实 QEMU / 共享后端（在 detail 层）、其它单元。
//! 联动：与 `src/units/business/vm/service.rs` 同模块，`#[cfg(test)] mod tests;` 指到这里。
use super::*;
use crate::kernel::api::fence::{FencePlan, NetPolicy};
use crate::tests::doubles::{FakeEngine, NamedShare};
use crate::units::business::sandbox::api::GuestImage;
use crate::units::business::vm::domain::diagnose as va;
use crate::units::business::vm::ports::{GuestChannel, SharePlan};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn shares() -> Vec<Arc<dyn ShareBackend + Send + Sync>> {
    vec![Arc::new(NamedShare::new("9p", true))]
}

fn spec(lease: &str) -> GuestSpec {
    GuestSpec {
        lease: lease.to_string(),
        image: GuestImage::linux("g", PathBuf::from("/guest/rootfs.qcow2"), None, None),
        mounts: Vec::new(),
        net: false,
        engine_path: None,
        share_path: None,
        shares: Vec::new(),
        seed: None,
        isolated: false,
        cache_disk: None,
        exec_disk: None,
        guest_cli: None,
    }
}

fn run(command: &str) -> GuestRun {
    GuestRun {
        command: command.to_string(),
        args_json: "{}".to_string(),
        env: Vec::new(),
        cwd: String::new(),
        timeout_secs: 30,
        output_limit: OutputLimit::Head,
        local_home: false,
    }
}

#[test]
fn candidates_skip_emergency_unless_explicitly_named() {
    let svc = VmService::new(
        Arc::new(FakeEngine::new()),
        vec![
            Arc::new(NamedShare::new("9p", true)),
            Arc::new(NamedShare::new("copy", true).emergency()),
        ],
    );
    let ids = |xs: Vec<Arc<dyn ShareBackend + Send + Sync>>| -> Vec<&'static str> {
        xs.iter().map(|s| s.id()).collect()
    };
    assert_eq!(ids(svc.candidates(&[])), vec!["9p"], "空候选必须跳过应急档");
    assert_eq!(ids(svc.candidates(&["9p"])), vec!["9p"]);
    assert_eq!(
        ids(svc.candidates(&["copy"])),
        vec!["copy"],
        "显式点名才允许应急档"
    );
    assert!(
        svc.candidates(&["missing"]).is_empty(),
        "不认识的 id 不许 new 一个别的适配器"
    );
}

#[test]
fn fenced_run_adds_read_only_mount_guest_roots_only() {
    let engine = FakeEngine::new();
    let vm = VmService::new(Arc::new(engine.clone()), shares());
    let mut s = spec("L");
    s.mounts = vec![
        GuestMount {
            host: PathBuf::from("/h/ro"),
            guest: "/mnt/ro".to_string(),
            read_only: true,
        },
        GuestMount {
            host: PathBuf::from("/h/rw"),
            guest: "/mnt/rw".to_string(),
            read_only: false,
        },
        GuestMount {
            host: PathBuf::from("/h/empty"),
            guest: String::new(),
            read_only: true,
        },
    ];
    vm.guest_start(&s).expect("guest_start");
    let fence = FencePlan {
        tag: "agent".to_string(),
        lease: "L".to_string(),
        home: PathBuf::new(),
        cwd: PathBuf::new(),
        grants: Vec::new(),
        net: NetPolicy::Off,
    };
    assert!(vm.guest_run_fenced("L", &run("echo hi"), &fence).ok);
    let recorded = engine
        .calls
        .lock()
        .expect("锁")
        .iter()
        .find(|c| c.starts_with("fenced:"))
        .cloned()
        .expect("应有一次 fenced 执行记录");
    assert!(recorded.contains("/mnt/ro"), "{recorded}");
    assert!(
        !recorded.contains("/mnt/rw"),
        "可写挂载不加入只读树：{recorded}"
    );
    assert!(
        !recorded.contains("/h/empty"),
        "空 guest 路径不加入只读树：{recorded}"
    );
}

/// 目的：本地执行卷的家目录只给 shell（local_home）；模块工具仍用模块 userdata 作 HOME。
#[test]
fn local_home_goes_only_to_shell_runs() {
    let engine = FakeEngine::new();
    let vm = VmService::new(Arc::new(engine.clone()), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    let fence = FencePlan {
        tag: "甲".to_string(),
        lease: "L".to_string(),
        home: PathBuf::from("/h/trees/t/s01"),
        cwd: PathBuf::from("/h/trees/t/s01"),
        grants: Vec::new(),
        net: NetPolicy::Off,
    };
    let mut shell = run("echo hi");
    shell.local_home = true;
    assert!(vm.guest_run_fenced("L", &shell, &fence).ok);
    let last = engine
        .calls
        .lock()
        .expect("锁")
        .iter()
        .rev()
        .find(|c| c.starts_with("fenced:"))
        .cloned()
        .expect("要有 fenced 记录");
    assert!(
        last.contains("/var/lib/solomni/work/agents/s01"),
        "shell 要拿 guest 本地执行卷的家目录：{last}"
    );

    let module = run("echo hi");
    assert!(!module.local_home, "模块工具默认不用本地执行卷的家目录");
    assert!(vm.guest_run_fenced("L", &module, &fence).ok);
    let last = engine
        .calls
        .lock()
        .expect("锁")
        .iter()
        .rev()
        .find(|c| c.starts_with("fenced:"))
        .cloned()
        .expect("要有 fenced 记录");
    assert!(
        !last.contains("/var/lib/solomni/work/agents/"),
        "模块工具的 HOME 是模块 userdata，不该被本地执行卷家目录顶掉：{last}"
    );
}

#[test]
fn stage_exec_rejects_entries_outside_the_module() {
    let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
    for bad in ["", "./", "a//b", "a/./b", "a/../b", "a/", "/abs"] {
        let err = vm
            .stage_exec("L", "m", std::path::Path::new("/no/such/file"), bad)
            .expect_err("非法入口必须拒绝");
        assert!(err.contains("模块入口不合法"), "{bad:?} → {err}");
    }
}

#[test]
fn stage_exec_copies_once_per_stamp_and_reports_guest_failure() {
    let dir = crate::tests::scratch("vm-stage-exec");
    let host = dir.join("tool.sh");
    crate::tests::write_fixture(&host, b"#!/bin/sh\necho hi\n");

    let engine = FakeEngine::new();
    let vm = VmService::new(Arc::new(engine.clone()), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    let dest = vm
        .stage_exec("L", "mod", &host, "./bin/tool")
        .expect("stage_exec 应成功");
    assert_eq!(dest, guest::staged_entry_path("mod", "bin/tool"));
    assert_eq!(
        engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .filter(|c| c.starts_with("run:"))
            .count(),
        1,
        "首次要把入口复制进 guest"
    );

    assert_eq!(
        vm.stage_exec("L", "mod", &host, "bin/tool")
            .expect("缓存命中"),
        dest
    );
    assert_eq!(
        engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .filter(|c| c.starts_with("run:"))
            .count(),
        1,
        "文件没变时不重复复制"
    );

    let mut failed = FakeEngine::new();
    failed.exec_result = Some(ToolOutcome::new(false, "boom".to_string()));
    let vm2 = VmService::new(Arc::new(failed), shares());
    vm2.guest_start(&spec("F")).expect("guest_start");
    let err = vm2
        .stage_exec("F", "mod", &host, "bin/tool")
        .expect_err("guest 复制失败要如实拒绝");
    assert!(err.contains("把模块入口落进 guest 失败：boom"), "{err}");
}

#[test]
fn guest_packages_roundtrip_and_unknown_lease_is_none() {
    let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    assert_eq!(
        vm.guest_packages("L"),
        Some(Vec::new()),
        "刚起的 guest 还没有记运行包"
    );
    vm.guest_set_packages("L", vec!["python@1".to_string()]);
    assert_eq!(vm.guest_packages("L"), Some(vec!["python@1".to_string()]));
    assert_eq!(vm.guest_packages("missing"), None);
}

#[test]
fn guest_leases_are_sorted_and_removed_on_stop() {
    let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
    vm.guest_start(&spec("b")).expect("guest_start b");
    vm.guest_start(&spec("a")).expect("guest_start a");
    assert_eq!(vm.guest_leases(), vec!["a".to_string(), "b".to_string()]);
    vm.guest_stop("a");
    assert_eq!(vm.guest_leases(), vec!["b".to_string()]);
}

struct SilentChannel;
impl GuestChannel for SilentChannel {
    fn exec(&mut self, _run: &GuestRun) -> ToolOutcome {
        ToolOutcome::new(false, "silent".to_string())
    }
    fn ping(&mut self) -> bool {
        false
    }
}
struct SilentVm(SilentChannel);
impl GuestVm for SilentVm {
    fn channel(&mut self) -> &mut dyn GuestChannel {
        &mut self.0
    }
    fn stop(&mut self) {}
}
struct SilentEngine;
impl VmEngine for SilentEngine {
    fn id(&self) -> &'static str {
        "silent"
    }
    fn supports(&self, _guest: &GuestImage) -> bool {
        true
    }
    fn boot(&self, _spec: &GuestSpec, _share: &SharePlan) -> Result<Box<dyn GuestVm>, String> {
        Ok(Box::new(SilentVm(SilentChannel)))
    }
}

#[test]
fn guest_wait_agent_has_a_bounded_timeout_and_fast_success() {
    let vm = VmService::new(Arc::new(SilentEngine), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    let started = Instant::now();
    assert!(!vm.guest_wait_agent("L", Duration::from_millis(250)));
    assert!(started.elapsed() >= Duration::from_millis(1500));
    assert!(!vm.guest_wait_agent("missing", Duration::from_millis(1)));

    let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
    vm.guest_start(&spec("T")).expect("guest_start");
    assert!(vm.guest_wait_agent("T", Duration::from_millis(1)));
}

fn fail_diag(text: &str) -> Option<ToolOutcome> {
    Some(ToolOutcome::new(false, text.to_string()))
}
fn ok_diag(text: &str) -> Option<ToolOutcome> {
    Some(ToolOutcome::new(true, text.to_string()))
}

fn diagnose_with(
    fenced_output: Option<String>,
    fenced_result: Option<ToolOutcome>,
    exec_result: Option<ToolOutcome>,
) -> Result<crate::units::business::vm::api::GuestDiagnosis, String> {
    let engine = FakeEngine {
        fenced_output,
        fenced_result,
        exec_result,
        ..Default::default()
    };
    let vm = VmService::new(Arc::new(engine), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    vm.guest_diagnose("L")
}

#[test]
fn guest_diagnose_rejects_missing_and_non_linux_guests() {
    let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
    let err = vm.guest_diagnose("missing").expect_err("没活 guest 要拒绝");
    assert!(err.contains("没有活着的 guest"), "{err}");

    let mut s = spec("W");
    s.image.os = GuestOs::Windows;
    vm.guest_start(&s).expect("guest_start");
    let err = vm
        .guest_diagnose("W")
        .expect_err("非 Linux guest 不假装有诊断");
    assert_eq!(
        err,
        crate::units::business::vm::domain::diagnose::not_linux("windows")
    );
}

#[test]
fn guest_diagnose_parses_the_helper_report_and_maps_failure_reasons() {
    let raw = serde_json::json!({
        "uptime_secs": 1234.5,
        "loadavg": [0.1, 0.2, 0.3],
        "process_total": 1,
        "truncated": false,
        "processes": [{ "pid": 1, "ppid": 0, "state": "S", "cpu_percent": 0.0, "rss_kb": 2048, "etime_secs": 30, "comm": "init", "args": "/sbin/init" }],
        "memory": { "total_kb": 1000, "available_kb": 500, "free_kb": 400, "buffers_kb": 10, "cached_kb": 90, "swap_total_kb": 0, "swap_free_kb": 0, "used_percent": 50.0 },
        "cpu": { "user": 1, "nice": 0, "system": 2, "idle": 97, "iowait": 0, "irq": 0, "softirq": 0, "steal": 0, "idle_percent": 97.0 },
        "mounts": [{ "source": "/dev/sda", "target": "/", "fstype": "ext4", "total_kb": 100, "free_kb": 50 }],
        "guest": { "kernel": "6.1", "nproc": 2 }
    }).to_string();
    let engine = FakeEngine {
        fenced_output: Some(raw),
        ..Default::default()
    };
    let vm = VmService::new(Arc::new(engine), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    let got = vm.guest_diagnose("L").expect("合法 JSON 要能解析");
    assert_eq!(got.lease, "L");
    assert_eq!(got.process_total, 1);
    assert_eq!(got.processes.len(), 1);
    assert_eq!(got.guest.kernel, "6.1");

    // 旧 helper 输出没有 JSON：不能当作空诊断。
    let err = diagnose_with(Some("old helper output".to_string()), None, None)
        .expect_err("没有 JSON 要判助手不可用");
    assert!(err.contains("guest 诊断助手不在或不支持"), "{err}");
    assert!(
        err.contains("old helper output"),
        "错误要带第一行现场：{err}"
    );

    let err = diagnose_with(None, fail_diag(va::HELPER_TIMEOUT_MARKER), None)
        .expect_err("timeout 标记要判超时");
    assert!(err.contains("guest 诊断超时"), "{err}");
    let err = diagnose_with(None, fail_diag("命令超时"), None).expect_err("中文超时也要判超时");
    assert!(err.contains("guest 诊断超时"), "{err}");

    let msg = format!("{}boom", va::HELPER_DIAGNOSE_PREFIX);
    let err =
        diagnose_with(None, fail_diag(&msg), None).expect_err("helper 自己报的诊断失败要原样透出");
    assert!(
        err.contains("guest 诊断执行失败：solomni-guest-diagnose: boom"),
        "{err}"
    );
}

#[test]
fn guest_diagnose_probe_branches_do_not_confuse_their_markers() {
    let fail = || fail_diag("fail");
    let err =
        diagnose_with(None, fail(), fail_diag(va::PROBE_NO_HELPER)).expect_err("no-helper 预检");
    assert!(err.contains("guest 诊断助手不在或不支持"), "{err}");
    let err =
        diagnose_with(None, fail(), fail_diag(va::PROBE_NO_PYTHON)).expect_err("no-python 预检");
    assert!(err.contains("guest 缺 python3"), "{err}");
    let err =
        diagnose_with(None, fail(), ok_diag(va::PROBE_OK)).expect_err("probe ok 说明是执行失败");
    assert!(err.contains("guest 诊断执行失败：fail"), "{err}");
    let err = diagnose_with(None, fail(), fail_diag(va::PROBE_OK))
        .expect_err("probe 未成功就不能当 preflight ok");
    assert!(
        err.contains("QGA 通道不通"),
        "probe.ok=false 不能误判成 exec_failed：{err}"
    );
    let err = diagnose_with(None, fail(), ok_diag("别的输出"))
        .expect_err("probe ok 但标记不在也不能当 preflight ok");
    assert!(err.contains("QGA 通道不通"), "{err}");
    let err = diagnose_with(None, fail(), fail_diag("")).expect_err("空预检输出");
    assert!(err.contains("guest 没有回应诊断预检"), "{err}");
}

#[test]
fn first_detail_skips_blank_lines_and_truncates_after_200_chars() {
    assert_eq!(first_detail("\n   \n  hello \nworld"), "hello");
    assert_eq!(first_detail("  \n\n"), "");
    let long = "x".repeat(201);
    assert_eq!(first_detail(&long).chars().count(), 200);
    let exact = "y".repeat(200);
    assert_eq!(first_detail(&exact), exact);
}
