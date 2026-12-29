//! 目的：进程适配器 的测试：适配器的真实契约（真起进程、真收输出、真判退出码）。
//! 管：只覆盖本模块的公开契约与平台分支；夹具在本文件内。
//! 不管：上层调用方的装配（在 `src/tests/`）、其它适配器。
//! 联动：与 `crates/kernel/src/kernel/detail/process.rs` 同模块，`#[cfg(test)] mod tests;` 指到这里。

use super::*;
use crate::kernel::contracts::fence::FencePlan;
use crate::kernel::domain::receipt::STDERR_HEADER;
// 测试夹具按 &Path 收参（clippy 的 ptr_arg）：Path 显式写在测试模块里，
// 顶层只按需导入 PathBuf——否则顶层会多出一次"只被 glob 用到"的导入。
use std::path::{Path, PathBuf};

/// 环境白名单：父进程的无关变量（密钥之类）不进子进程；HOME / TEMP 落在该 agent 的私有沙箱里。
#[test]
fn env_whitelist_drops_foreign_vars_and_moves_home_into_the_sandbox() {
    // SAFETY: 只改本用例独占的探针变量，用例内即改即清。
    unsafe {
        std::env::set_var("SOLOMNI_PROBE_SECRET", "leak-me");
    }
    let private = PathBuf::from("demo").join("agent-a");
    let spec = FencePlan {
        tag: "a".to_string(),
        lease: String::new(),
        cwd: PathBuf::from("mods").join("m0"),
        net: false.into(),
        home: private.clone(),
        grants: crate::kernel::contracts::fence::grants_of(
            vec![PathBuf::from("demo").join("work"), private.clone()],
            Vec::new(),
            Vec::new(),
        ),
    };
    let env: Vec<(String, String)> =
        crate::kernel::detail::confine::fence_env(&spec, "python tools/x.py")
            .into_iter()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect();
    let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    assert!(
        !env.iter().any(|(_, v)| v.contains("leak-me")),
        "无关变量不得进子进程"
    );
    assert!(get("SOLOMNI_PROBE_SECRET").is_none());
    assert_eq!(
        get("HOME").as_deref(),
        Some(private.to_string_lossy().as_ref()),
        "HOME 落在私有沙箱"
    );
    assert_eq!(
        get("TEMP").as_deref(),
        Some(private.to_string_lossy().as_ref())
    );
    // Windows 建 AppContainer 进程要读 LOCALAPPDATA：白名单里没有它，CreateProcessW 直接失败（os error 203），
    // 容器整条路会静默降级成无围栏——落户同样指进私有沙箱。
    assert_eq!(
        get("LOCALAPPDATA").as_deref(),
        Some(private.to_string_lossy().as_ref()),
        "LOCALAPPDATA 也落在私有沙箱"
    );
    assert_eq!(
        get("PYTHONIOENCODING").as_deref(),
        Some("utf-8"),
        "编码统一 UTF-8"
    );
    // SAFETY: 同上。
    unsafe {
        std::env::remove_var("SOLOMNI_PROBE_SECRET");
    }
}

/// 目的：测试里普遍不关心可达范围——补一份最小计划（空的可写根、0 个只读根、断网）。
fn plain_plan() -> FencePlan {
    FencePlan {
        tag: "probe".to_string(),
        lease: String::new(),
        cwd: PathBuf::from("demo").join("mods").join("m0"),
        net: false.into(),
        home: PathBuf::new(),
        grants: Vec::new(),
    }
}

/// 目的：给「只关心说明」的用例省掉可达范围参数。
impl ProcTools {
    fn assemble_plain(
        &self,
        out: String,
        err: String,
        timed_out: bool,
        code: Option<i32>,
        events: &[confine::Event],
    ) -> crate::kernel::contracts::run::RunOutcome {
        let plan = plain_plan();
        self.assemble(
            out,
            err,
            timed_out,
            code,
            FenceTrace {
                events,
                plan: &plan,
            },
        )
    }
}

/// 目的：把回执的说明压成码序列——断言只看稳定码，不看任何文案。
fn codes_of(out: &crate::kernel::contracts::run::RunOutcome) -> Vec<&str> {
    out.notes.iter().map(|n| n.code.as_str()).collect()
}

/// 回执的收尾说明只给稳定码（它们随 [工具结果] 渲染进模型上下文）；正文只放进程自己的输出。
#[test]
fn receipt_markers_are_structured_codes() {
    let tools = ProcTools::new(
        PathBuf::from("solomni"),
        PathBuf::from("target").join("test-scratch"),
        crate::kernel::layout_fixture::state(&PathBuf::from("target").join("test-scratch")),
        acl_off(),
    );

    let ok = tools.assemble_plain("正常输出".to_string(), String::new(), false, Some(0), &[]);
    assert!(ok.ok);
    assert_eq!(ok.severity, Severity::Info);
    assert_eq!(ok.output, "正常输出", "没有异常就不加任何标记");
    assert!(ok.notes.is_empty());

    let with_err =
        tools.assemble_plain("正文".to_string(), "警告".to_string(), false, Some(0), &[]);
    assert!(with_err.output.contains(STDERR_HEADER) && with_err.output.contains("警告"));
    assert!(with_err.notes.is_empty(), "stderr 只是正文分区，不是说明");

    let failed = tools.assemble_plain(String::new(), String::new(), false, Some(3), &[]);
    assert!(!failed.ok);
    assert_eq!(failed.severity, Severity::Error);
    assert!(failed.notes.is_empty(), "非 shell 执行的退出码不进说明");

    let timed = tools.assemble_plain(String::new(), String::new(), true, None, &[]);
    assert!(!timed.ok);
    assert_eq!(codes_of(&timed), vec![codes::RUN_TIMEOUT]);
    assert!(timed.output.is_empty(), "文案不进正文");

    let fenced = tools.assemble_plain(
        String::new(),
        String::new(),
        false,
        Some(confine::FENCE_FAILED),
        &[],
    );
    assert!(!fenced.ok);
    assert_eq!(codes_of(&fenced), vec![codes::FENCE_FAILED]);
    assert!(fenced.output.is_empty(), "文案不进正文");

    // 装配层不做截断：超限只由送回模型前的工具预算统一收口（units::business::tools::domain::budget）。
    let long = "字".repeat(20_000);
    let whole = tools.assemble_plain(long, String::new(), false, Some(0), &[]);
    assert_eq!(whole.output.chars().count(), 20_000, "装配层原样交出");
    assert!(!whole.output.contains("[截断]"), "装配层不许自己加截断标记");
}

/// 守门进程交回的事件决定说明：降级按块出码、拒绝出「拒绝执行」+ 机制原因两条、工具自己退 111 不冒充"没进入围栏"。
#[test]
fn fence_events_decide_the_receipt() {
    use confine::{Cause, Event, Piece};
    let tools = ProcTools::new(
        PathBuf::from("solomni"),
        PathBuf::from("target").join("test-scratch"),
        crate::kernel::layout_fixture::state(&PathBuf::from("target").join("test-scratch")),
        acl_off(),
    );

    let degraded = tools.assemble_plain(
        String::new(),
        String::new(),
        false,
        Some(0),
        &[Event::Degraded {
            piece: Piece::Fs,
            cause: Cause::Unavailable,
        }],
    );
    assert!(degraded.ok, "降级照样跑完了，成功与否只看退出码");
    assert_eq!(codes_of(&degraded), vec![codes::FENCE_DEGRADED_FS]);
    assert_eq!(degraded.severity, Severity::Warning, "降级要人看见");
    assert_eq!(
        degraded.notes[0].args.get("cause").map(String::as_str),
        Some("unavailable"),
        "参数只放机制词汇的稳定 id"
    );
    assert!(degraded.output.is_empty(), "文案不进正文");

    let net = tools.assemble_plain(
        String::new(),
        String::new(),
        false,
        Some(0),
        &[Event::Degraded {
            piece: Piece::Net,
            cause: Cause::NoRelay,
        }],
    );
    assert_eq!(codes_of(&net), vec![codes::FENCE_DEGRADED_NET]);

    let refused = tools.assemble_plain(
        String::new(),
        String::new(),
        false,
        Some(confine::FENCE_FAILED),
        &[Event::Refused {
            piece: Piece::Net,
            cause: Cause::NoRelay,
        }],
    );
    assert!(!refused.ok);
    assert_eq!(
        codes_of(&refused),
        vec![codes::FENCE_REFUSED, codes::FENCE_MECH_UNAVAILABLE],
        "回环中继落不下去是本机环境结论：除了「拒绝执行」还要把原因与出路交出去"
    );
    assert_eq!(refused.severity, Severity::Error);
    let reason = refused.notes[1]
        .args
        .get("reason")
        .map(String::as_str)
        .unwrap_or_default();
    assert!(
        matches!(reason, "linux-netns" | "platform-no-relay" | "selfcheck"),
        "原因必须是码表里那条稳定的 id，不是 OS 原话：{reason:?}"
    );
    // 文案归 i18n 单元；内核这一层只保证说明是稳定码 + 类型化参数。
    let note = &refused.notes[1];
    assert_eq!(
        note.code,
        crate::kernel::contracts::note::codes::FENCE_MECH_UNAVAILABLE,
        "原因那条要用围栏机制的稳定码"
    );
    assert_eq!(
        note.args.get("reason").map(String::as_str),
        Some(reason),
        "稳定 id 进参数，不进文案"
    );

    // 工具自己退出 111：它真的跑过（有 exec），不能再报"命令未执行"。
    let own_111 = tools.assemble_plain(
        String::new(),
        String::new(),
        false,
        Some(confine::FENCE_FAILED),
        &[Event::Exec],
    );
    assert!(!own_111.ok);
    assert!(own_111.notes.is_empty(), "退出码 111 不构成围栏结论");

    // 有事件但没有 exec 也没有拒绝（守门进程半路死了）：仍然如实说命令没跑起来。
    let half = tools.assemble_plain(
        String::new(),
        String::new(),
        false,
        Some(confine::FENCE_FAILED),
        &[Event::Degraded {
            piece: Piece::Fs,
            cause: Cause::Broken,
        }],
    );
    assert_eq!(
        codes_of(&half),
        vec![codes::FENCE_DEGRADED_FS, codes::FENCE_FAILED]
    );
}

/// 正向边界声明只认 `enforced`：围栏真的装上且工具失败时才说范围，其余一概不说。
/// 约束：参数是机器可读的范围事实，不带因果断言（越界与否由工具自己的输出决定）。
#[test]
fn fence_scope_is_declared_only_when_the_fence_held() {
    use crate::kernel::contracts::fence::Grant;
    use confine::{Cause, Event, Piece};
    let tools = ProcTools::new(
        PathBuf::from("solomni"),
        PathBuf::from("target").join("test-scratch"),
        crate::kernel::layout_fixture::state(&PathBuf::from("target").join("test-scratch")),
        acl_off(),
    );
    let home = PathBuf::from("demo").join(".agent").join("probe");
    let shared = PathBuf::from("demo").join("shared");
    let scoped = FencePlan {
        home: home.clone(),
        grants: vec![
            Grant::write_tree(home.clone()),
            Grant::read_tree(shared.clone()),
        ],
        ..plain_plan()
    };

    let failed = tools.assemble(
        String::new(),
        String::new(),
        false,
        Some(3),
        FenceTrace {
            events: &[Event::Enforced, Event::Exec],
            plan: &scoped,
        },
    );
    assert_eq!(codes_of(&failed), vec![codes::FENCE_SCOPE]);
    assert_eq!(
        failed.severity,
        Severity::Warning,
        "范围说明本身是 info 事实，但非零退出的整条回执是失败，不能降到 info"
    );
    let args = &failed.notes[0].args;
    assert_eq!(
        args.get("write").map(String::as_str),
        Some(home.to_string_lossy().as_ref()),
        "可写根只列 home 与写授予"
    );
    assert_eq!(args.get("read").map(String::as_str), Some("1"));
    assert_eq!(args.get("net").map(String::as_str), Some("off"));
    assert!(!args.contains_key("cause"), "范围说明不带因果");

    // 工具成功退出：没有要解释的失败，不附范围。
    let ok = tools.assemble(
        String::new(),
        String::new(),
        false,
        Some(0),
        FenceTrace {
            events: &[Event::Enforced, Event::Exec],
            plan: &scoped,
        },
    );
    assert!(ok.notes.is_empty(), "成功退出不附范围：{:?}", codes_of(&ok));

    // 围栏没装上（降级）：不能说成“在围栏里跑的”。
    let degraded = tools.assemble(
        String::new(),
        String::new(),
        false,
        Some(3),
        FenceTrace {
            events: &[
                Event::Degraded {
                    piece: Piece::Fs,
                    cause: Cause::Unavailable,
                },
                Event::Exec,
            ],
            plan: &scoped,
        },
    );
    assert_eq!(codes_of(&degraded), vec![codes::FENCE_DEGRADED_FS]);
}

/// 这趟执行的要求：缺机制且不允许降级时拒绝；允许降级或选无沙箱时放行；"允许联网"不再要求网络围栏。
#[test]
fn fence_run_policy_refuses_missing_requirements_until_degraded() {
    use crate::kernel::contracts::fence::FenceRunPolicy;
    use crate::kernel::contracts::fence::NetPolicy;
    use crate::kernel::domain::fence::FenceMode;
    let spec = FencePlan {
        tag: "a".to_string(),
        lease: String::new(),
        cwd: PathBuf::new(),
        net: NetPolicy::Off,
        home: PathBuf::new(),
        grants: crate::kernel::contracts::fence::grants_of(Vec::new(), Vec::new(), Vec::new()),
    };
    // 本机什么都没装：四项要求都缺。permissive() 会把四种机制都标成可用：
    // Windows 靠 prepared=false 仍能拒，Unix 没有外层 ACL 步骤，断言会假通过成 Ok。
    let mode = FenceMode::new(false, false, false, false);
    let strict = FenceRunPolicy {
        require_fs: true,
        require_net: true,
        allow_degraded: false,
        ..Default::default()
    };
    assert!(
        mode.check_run(&strict, &spec, false).is_err(),
        "缺机制且不许降级时默认拒绝"
    );
    let degraded = FenceRunPolicy {
        allow_degraded: true,
        ..strict
    };
    assert!(
        mode.check_run(&degraded, &spec, false).is_ok(),
        "这条会话允许降级后放行"
    );
    let unfenced = FenceRunPolicy {
        unfenced: true,
        ..strict
    };
    assert!(
        mode.check_run(&unfenced, &spec, false).is_ok(),
        "选无沙箱时不查任何机制"
    );
    let allow_net = FencePlan {
        net: NetPolicy::Public,
        ..spec.clone()
    };
    // 文件系统仍然缺，所以还是拒绝；但"网络围栏"不应再单独要求（missing 只含 fs）。
    let err = mode
        .check_run(&strict, &allow_net, false)
        .expect_err("文件系统仍缺");
    assert_eq!(err.code, crate::kernel::contracts::note::codes::FENCE_UNMET);
    assert_eq!(
        err.args.get("missing").map(String::as_str),
        Some("fs"),
        "{:?}",
        err
    );
}

/// 机器级授权是运行期事实：同一份 `FenceMode` 不重建，开关授权要立刻改变路径围栏的裁决。
#[cfg(windows)]
#[test]
fn machine_authority_flips_the_path_fence_without_rebuilding_the_mode() {
    use crate::kernel::contracts::fence::{FenceRunPolicy, NetPolicy};
    use crate::kernel::domain::fence::{FenceAuthority, FenceMode};
    let spec = FencePlan {
        tag: "a".to_string(),
        lease: String::new(),
        cwd: PathBuf::new(),
        net: NetPolicy::Off,
        home: PathBuf::new(),
        grants: crate::kernel::contracts::fence::grants_of(Vec::new(), Vec::new(), Vec::new()),
    };
    let strict = FenceRunPolicy {
        require_fs: true,
        allow_degraded: false,
        ..Default::default()
    };
    let authority = std::sync::Arc::new(FenceAuthority::new(false, false));
    let mode =
        FenceMode::new(true, true, true, true).with_authority(std::sync::Arc::clone(&authority));
    assert!(
        mode.check_run(&strict, &spec, true).is_err(),
        "未授权时路径围栏必须判为不可用"
    );
    authority.begin_prepare();
    assert!(
        mode.check_run(&strict, &spec, true).is_ok(),
        "运行中授权后同一份 mode 立刻放行"
    );
    authority.off();
    assert!(
        mode.check_run(&strict, &spec, true).is_err(),
        "运行中撤授权后立刻恢复拒绝"
    );
}

/// 未授权时段的放行规矩：**只有本机装不上能降级**。
/// 自检已确认机制有效却仍装不上 = 我们写错了，那一路必须拒绝执行——
/// 按无围栏跑等于用户以为有围栏、实际什么都没有（回执只给稳定码，文案在目录里）。
#[cfg(windows)]
#[test]
fn broken_mechanism_refuses_execution_instead_of_degrading() {
    let broken = refuse_when_broken(
        confine::FenceVerdict::Broken(
            crate::kernel::contracts::note::Note::error(codes::FENCE_MECH_BROKEN)
                .arg("reason", "install")
                .arg("detail", "：profile 写错"),
        ),
        &crate::kernel::ports::NoopLog,
    )
    .expect("我们写错了必须拒绝执行");
    assert!(!broken.ok, "拒绝执行时 ok 必须为假");
    assert_eq!(broken.severity, Severity::Error);
    assert_eq!(codes_of(&broken), vec![codes::FENCE_FAILED]);
    assert!(broken.output.is_empty(), "文案不进正文");
    assert!(
        refuse_when_broken(
            confine::FenceVerdict::Enforced,
            &crate::kernel::ports::NoopLog
        )
        .is_none(),
        "机制装上了就没有拒绝的理由"
    );
    assert!(
        refuse_when_broken(
            confine::FenceVerdict::EnvUnavailable(
                crate::kernel::contracts::note::Note::error(codes::FENCE_MECH_UNAVAILABLE)
                    .arg("reason", "linux-landlock")
                    .arg("detail", ""),
            ),
            &crate::kernel::ports::NoopLog,
        )
        .is_none(),
        "本机不允许是环境结论：如实降级照跑，不拒绝"
    );
}

// ---------- 真实工具进程（T2 真实适配器边界；见 rules/testing/doubles.md 的 ProcessRunner 行） ----------
/// 已构建的产品可执行文件（守门进程就是它自己）：`cargo build` 之后才存在；没有就如实跳过。
/// 门禁用 SOLOMNI_TEST_BIN 直接给路径（cargo check/clippy 可能移走 uplift 的副本）；单跑 cargo test 时按 target 布局找。
fn built_exe() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SOLOMNI_TEST_BIN").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let me = std::env::current_exe().ok()?;
    let profile_dir = me.parent()?.parent()?; // target/<profile>/deps → target/<profile>
    let name = if cfg!(windows) {
        "solomni.exe"
    } else {
        "solomni"
    };
    let p = profile_dir.join(name);
    if p.is_file() { Some(p) } else { None }
}

/// 本机可用的 python（没有就如实跳过需要解释器的用例）。
fn python() -> Option<&'static str> {
    for name in ["python", "python3"] {
        if let Ok(o) = std::process::Command::new(name)
            .arg("-c")
            .arg("print(1)")
            .output()
            && o.status.success()
        {
            return Some(name);
        }
    }
    None
}

/// 本机可用的 node（没有就如实跳过需要它的用例）。解释器基线只在 Windows 的容器围栏上需要。
#[cfg(windows)]
fn node() -> Option<&'static str> {
    let ok = std::process::Command::new("node")
        .arg("-v")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if ok { Some("node") } else { None }
}

/// 目的：测试执行器的授权步骤——按机器授权开关的「未授权」档造；这些用例都不写 ACL。
fn acl_off() -> AclStep {
    AclStep::Machine(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
        false,
    )))
}

/// 目的：同上，已授权档（只有会真写 ACL 的真机探针才用）。
#[cfg(windows)]
fn acl_on() -> AclStep {
    AclStep::Machine(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
        true,
    )))
}

/// 未授权提示是授权步骤的产物：不参与这一步的执行器（构建）既不写 ACL，也不该报「用户没授权」。
#[test]
fn unauthorized_notice_skips_a_runner_without_the_acl_step() {
    let disclosed = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(AclStep::NotApplicable.authorized(), None);
    assert!(!unauthorized_notice_once(
        &AclStep::NotApplicable,
        &disclosed
    ));
    assert!(
        !disclosed.load(std::sync::atomic::Ordering::Relaxed),
        "不参与授权步骤的执行器不该占用一次性提示标记"
    );
}

/// 参与授权步骤的执行器：未授权提示一次，已授权不提示。
#[test]
fn unauthorized_notice_fires_once_for_the_machine_step() {
    let off = acl_off();
    let disclosed = std::sync::atomic::AtomicBool::new(false);
    assert!(unauthorized_notice_once(&off, &disclosed));
    assert!(
        !unauthorized_notice_once(&off, &disclosed),
        "同一执行器只提示一次"
    );
    let on = AclStep::Machine(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
        true,
    )));
    assert!(!unauthorized_notice_once(
        &on,
        &std::sync::atomic::AtomicBool::new(false)
    ));
}

/// 造一个按「cwd = 隔离根」跑真工具的 runner（命令用裸文件名，避免命令行里出现引号）。
fn real_runner(exe: PathBuf, home: &std::path::Path, timeout_secs: u64) -> ProcTools {
    let mut t = ProcTools::new(
        exe,
        home.to_path_buf(),
        crate::kernel::layout_fixture::state(home),
        acl_off(),
    );
    t.timeout = Duration::from_secs(timeout_secs);
    t
}

fn spec_for(dir: &Path) -> FencePlan {
    FencePlan {
        tag: "proc".to_string(),
        lease: String::new(),
        home: PathBuf::new(),
        cwd: dir.to_path_buf(),
        net: (false).into(),
        grants: crate::kernel::contracts::fence::grants_of(
            vec![dir.to_path_buf()],
            Vec::new(),
            Vec::new(),
        ),
    }
}

/// 真实工具进程：stdin 的 JSON 原样送达，退出码决定 ok（不猜、不吞）。
#[test]
fn real_tool_process_receives_stdin_json_and_reports_success() {
    let Some(exe) = built_exe() else {
        eprintln!(
            "[探针] 未找到已构建的 solomni 可执行文件（先 cargo build），跳过真实工具进程契约"
        );
        return;
    };
    let Some(py) = python() else {
        eprintln!("[探针] 本机没有可用的 python，跳过真实工具进程契约");
        return;
    };
    let dir = crate::testkit::scratch("proc-tools-stdin");
    std::fs::write(
        dir.join("echo_stdin.py"),
        "import sys\nprint(sys.stdin.read().strip())\n",
    )
    .expect("写脚本");
    let tools = real_runner(exe, &dir, 60);
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &format!("{} echo_stdin.py", py),
        "{\"k\":\"v\"}",
        &[],
        None,
        None,
        None,
    );
    assert!(out.ok, "工具应当成功：{}", out.output);
    assert!(
        out.output.contains("{\"k\":\"v\"}"),
        "stdin 的 JSON 必须原样送达工具：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 真实工具进程：父进程的无关变量（密钥之类）不得进工具进程——环境白名单要在真进程上生效。
#[test]
fn real_tool_process_does_not_inherit_foreign_env() {
    let Some(exe) = built_exe() else {
        eprintln!(
            "[探针] 未找到已构建的 solomni 可执行文件（先 cargo build），跳过工具进程环境白名单契约"
        );
        return;
    };
    let Some(py) = python() else {
        eprintln!("[探针] 本机没有可用的 python，跳过工具进程环境白名单契约");
        return;
    };
    let dir = crate::testkit::scratch("proc-tools-env");
    std::fs::write(
        dir.join("echo_env.py"),
        "import os\nprint('LEAK=' + str(os.environ.get('SOLOMNI_PROBE_ENV_LEAK')))\n",
    )
    .expect("写脚本");
    // SAFETY: 只改本用例独占的探针变量，用例内即改即清。
    unsafe {
        std::env::set_var("SOLOMNI_PROBE_ENV_LEAK", "leak-me");
    }
    let tools = real_runner(exe, &dir, 60);
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &format!("{} echo_env.py", py),
        "{}",
        &[],
        None,
        None,
        None,
    );
    // SAFETY: 同上。
    unsafe {
        std::env::remove_var("SOLOMNI_PROBE_ENV_LEAK");
    }
    assert!(out.ok, "工具应当成功：{}", out.output);
    assert!(
        out.output.contains("LEAK=None"),
        "无关变量不得进工具进程：{}",
        out.output
    );
    assert!(
        !out.output.contains("leak-me"),
        "密钥不得进工具进程：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 解释器基线要在**真进程**上成立：`node <文件>` 的工具进程拿到 `NODE_OPTIONS`（容器里 node 靠它跳过
/// realpath，否则脚本执行前就 EPERM 死）；别的解释器看不到它——注入面只覆盖真正需要它的那一种命令。
#[cfg(windows)]
#[test]
fn real_node_tool_process_carries_the_realpath_skip() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的 solomni 可执行文件（先 cargo build），跳过解释器基线契约");
        return;
    };
    let Some(node) = node() else {
        eprintln!("[探针] 本机没有可用的 node，跳过解释器基线契约");
        return;
    };
    let dir = crate::testkit::scratch("proc-tools-node-env");
    std::fs::write(
        dir.join("echo_node_opts.js"),
        "process.stdout.write('OPTS=' + String(process.env.NODE_OPTIONS));",
    )
    .expect("写脚本");
    let tools = real_runner(exe, &dir, 60);
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &format!("{} echo_node_opts.js", node),
        "{}",
        &[],
        None,
        None,
        None,
    );
    assert!(out.ok, "node 工具应当成功：{}", out.output);
    for flag in ["--preserve-symlinks", "--preserve-symlinks-main"] {
        assert!(
            out.output.contains(flag),
            "工具进程要拿到解释器基线（缺 {}）：{}",
            flag,
            out.output
        );
    }
    if let Some(py) = python() {
        std::fs::write(
            dir.join("echo_node_opts.py"),
            "import os\nprint('OPTS=' + str(os.environ.get('NODE_OPTIONS')))\n",
        )
        .expect("写 python 脚本");
        let out = tools.run(
            &spec_for(&dir),
            &crate::kernel::contracts::fence::FenceRunPolicy::default(),
            &format!("{} echo_node_opts.py", py),
            "{}",
            &[],
            None,
            None,
            None,
        );
        assert!(out.ok, "python 工具应当成功：{}", out.output);
        assert!(
            out.output.contains("OPTS=None"),
            "非 node 命令不该带解释器基线：{}",
            out.output
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 命令里的**程序名**写成带正斜杠的相对路径也必须跑得起来：Windows 的 cmd 不认程序名里的 `/`
/// （`build/indexer build` 会被它读成命令 `build` + 开关 `/indexer`），守门进程要按平台把程序名里的 `/` 转成 `\`。
/// 参数里的正斜杠不受影响——`node tools/report.js` 这类命令靠的就是它。
#[test]
fn real_tool_process_runs_a_relative_program_path() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的 solomni 可执行文件（先 cargo build），跳过相对程序名契约");
        return;
    };
    let dir = crate::testkit::scratch("proc-tools-relative-program");
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).expect("建子目录");
    let (name, body, command) = if cfg!(windows) {
        (
            "probe.cmd",
            "@echo off\r\necho PROBE-OK\r\n",
            "sub/probe.cmd",
        )
    } else {
        ("probe.sh", "echo PROBE-OK\n", "sub/probe.sh")
    };
    let script = sub.join(name);
    std::fs::write(&script, body).expect("写脚本");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(&script).expect("读权限位").permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&script, perm).expect("加执行位");
    }
    let tools = real_runner(exe, &dir, 60);
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        command,
        "{}",
        &[],
        None,
        None,
        None,
    );
    assert!(out.ok, "带正斜杠的相对程序名必须能跑起来：{}", out.output);
    assert!(
        out.output.contains("PROBE-OK"),
        "工具输出要如实回来：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 超时：连根杀掉整棵树并如实回执失败（不静默、不无限等它自然结束）。
#[test]
fn real_tool_process_is_killed_on_timeout_and_reported() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的 solomni 可执行文件，跳过超时杀树契约");
        return;
    };
    let Some(py) = python() else {
        eprintln!("[探针] 本机没有可用的 python，跳过超时杀树契约");
        return;
    };
    if !crate::kernel::detail::confine::capability().tree {
        eprintln!("[探针] 本机进程树围栏不可用，跳过超时杀树契约");
        return;
    }
    let dir = crate::testkit::scratch("proc-tools-timeout");
    std::fs::write(dir.join("sleep60.py"), "import time\ntime.sleep(60)\n").expect("写脚本");
    let tools = real_runner(exe, &dir, 2);
    let started = Instant::now();
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &format!("{} sleep60.py", py),
        "{}",
        &[],
        None,
        None,
        None,
    );
    assert!(!out.ok, "超时必须如实回执失败：{}", out.output);
    // 本机的文件系统 / 网络围栏可能装不上（未授权写 ACL 时属如实降级）：那几条只能当警告追加，
    // 不许冒充「命令未执行」的围栏失败；超时说明必须排在最前。
    let got = codes_of(&out);
    assert_eq!(
        got.first(),
        Some(&codes::RUN_TIMEOUT),
        "回执要带上超时说明：{got:?}"
    );
    assert!(
        got.iter().skip(1).all(|code| matches!(
            *code,
            codes::FENCE_DEGRADED_FS | codes::FENCE_DEGRADED_NET | codes::FENCE_DEGRADED_TREE
        )),
        "超时回执里只允许追加降级警告：{got:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "超时后不得继续等它自然结束（实际 {:?}）",
        started.elapsed()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 开了授权的 runner：只有开了才会走到"必要落点授不上"这条路（关着是用户自己选的档位）。
/// 授权是把本机目录 ACL 写给容器身份（真机探针才用，所以它在 `--fence-live` 之外没人调）。
#[cfg(windows)]
fn real_runner_with_write(exe: PathBuf, home: &std::path::Path) -> ProcTools {
    let mut t = ProcTools::new(
        exe,
        home.to_path_buf(),
        crate::kernel::layout_fixture::state(home),
        acl_on(),
    );
    t.timeout = Duration::from_secs(60);
    t
}

/// 是否允许跑"会改本机状态"的真机探针（默认否：测试不该在真机上留下痕迹）。
#[cfg(windows)]
fn fence_live() -> bool {
    std::env::var("SOLOMNI_FENCE_LIVE")
        .map(|v| v == "1")
        .unwrap_or(false)
}

/// 探针用的提问端口替身：记下每次问到的选项 id，按脚本作答（`None` = 拒绝 / 没人答）。
#[cfg(windows)]
struct RecordingAsk {
    answer: Option<String>,
    asked: std::sync::Mutex<Vec<Vec<String>>>,
    halted: std::sync::Mutex<Vec<String>>,
}

#[cfg(windows)]
impl RecordingAsk {
    fn new(answer: Option<&str>) -> RecordingAsk {
        RecordingAsk {
            answer: answer.map(|s| s.to_string()),
            asked: std::sync::Mutex::new(Vec::new()),
            halted: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn asked_ids(&self) -> Vec<Vec<String>> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(windows)]
impl crate::kernel::ports::AskUser for RecordingAsk {
    fn ask(
        &self,
        ask: &crate::kernel::contracts::types::Ask,
    ) -> crate::kernel::contracts::types::AskOutcome {
        use crate::kernel::contracts::types::AskOutcome;
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(ask.options.iter().map(|(id, _)| id.clone()).collect());
        match &self.answer {
            Some(id) => AskOutcome::Chosen(id.clone()),
            // 替身按脚本作答；脚本没写 = 没人答（发起方按声明 / fail-closed 收场）。
            None => AskOutcome::NoAnswer,
        }
    }

    fn halt(&self, why: &str) {
        self.halted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(why.to_string());
    }
}

/// **真机探针（T4）**：**必要落点授不上时绝不静默无围栏执行**。
/// 本机构造这一态：解释器装在属主不是当前用户的目录里（系统级安装，当前用户对那个目录没有写 DACL 的权限）——
/// 那里的 DACL 写不进（错误码 5），于是**任何**这种解释器的工具都曾静默变成无围栏跑。
/// 断言三条：选了"本轮无围栏跑一次"才跑（且回执如实标为无围栏）；选"放弃"不执行；没有可回答的前端也不执行。
/// 本机构造不出这一态（解释器目录授得进）就如实 env-skip——不静默当作通过。
#[cfg(windows)]
#[test]
fn unwritable_interpreter_dir_never_silently_runs_unfenced() {
    #[cfg(windows)]
    let _fence = crate::testkit::fence_acl_guard();
    use crate::kernel::detail::acl::FencePart;
    // 裁决策略在工具单元；内核探针只用一个最小替身走同一条契约（问两个选项、按答案分类）。
    struct TestFenceGate;
    const OPT_FENCE_UNFENCED: &str = "fence_unfenced_once";
    const OPT_FENCE_ABORT: &str = "fence_abort";
    impl crate::kernel::ports::FenceGate for TestFenceGate {
        fn decide(
            &self,
            case: &crate::kernel::ports::FenceCase<'_>,
        ) -> crate::kernel::ports::FenceVerdict {
            use crate::kernel::contracts::types::{Ask, AskOutcome};
            if case.strict {
                return crate::kernel::ports::FenceVerdict::Refused {
                    output: "没有执行；严格模式".to_string(),
                };
            }
            let request = Ask {
                role: "test".to_string(),
                name: case.tag.to_string(),
                title: String::new(),
                body: String::new(),
                detail: String::new(),
                options: vec![
                    (OPT_FENCE_UNFENCED.to_string(), String::new()),
                    (OPT_FENCE_ABORT.to_string(), String::new()),
                ],
                kind: String::new(),
                payload: serde_json::Value::Null,
                notes: Vec::new(),
            };
            match crate::kernel::ports::ask_user(case.ask, &request) {
                AskOutcome::Chosen(id) if id == OPT_FENCE_UNFENCED => {
                    crate::kernel::ports::FenceVerdict::Unfenced {
                        note: "无围栏".to_string(),
                    }
                }
                _ => crate::kernel::ports::FenceVerdict::Refused {
                    output: "没有执行；怎么补".to_string(),
                },
            }
        }
    }
    if !fence_live() {
        eprintln!("[探针] 未开启真机围栏测试：本探针要写本机权限项，已跳过；要真跑加 --fence-live");
        return;
    }
    let Some(node) = node() else {
        eprintln!("[探针] 本机没有可用的 node：这条探针构造不出解释器目录授不上，跳过");
        return;
    };
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的 solomni 可执行文件（先 cargo build），跳过真机探针");
        return;
    };
    let dir = crate::testkit::scratch("proc-tools-fence-blocked");
    let home = dir.join(".home");
    std::fs::write(dir.join("probe.js"), "process.stdout.write('RAN');").expect("写脚本");
    let spec = spec_for(&dir);
    let command = format!("{} probe.js", node);
    // 先问机制：这一态在本机构造得出来吗（真授不上才继续，能授权就如实跳过）。
    let prep = confine::windows::prepare_fence(
        &spec,
        &command,
        &home,
        &crate::kernel::layout_fixture::state(&home),
        &crate::kernel::ports::NoopLog,
    );
    let Some(blocked) = prep.blocked.as_ref() else {
        eprintln!(
            "[探针] 本机解释器目录授得进（构造不出\"授不上\"这一态）：真机探针跳过（不静默当作通过）"
        );
        let _ = confine::clean(&crate::kernel::layout_fixture::state(&home));
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    if blocked.part != FencePart::Interpreter {
        eprintln!(
            "[诊断] 本机授不上的不是解释器目录，而是 {}：这条探针仍按同一条规矩断言",
            crate::kernel::domain::render::blocked(blocked)
        );
    }
    let tools = real_runner_with_write(exe, &home);
    let gate = TestFenceGate;
    // ① 用户选"本轮无围栏跑一次"：命令真跑，回执**如实标为无围栏**。
    let ask = RecordingAsk::new(Some(OPT_FENCE_UNFENCED));
    let out = tools.run(
        &spec,
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &command,
        "{}",
        &[],
        None,
        Some(&ask),
        Some(&gate),
    );
    assert_eq!(
        ask.asked_ids(),
        vec![vec![
            OPT_FENCE_UNFENCED.to_string(),
            OPT_FENCE_ABORT.to_string()
        ]],
        "必要落点授不上要**问**用户（选项 id 是契约）"
    );
    assert!(
        !blocked.why.contains("回滚失败"),
        "写入没成功就不许报“回滚失败”（否则用户以为本机权限被改了一半）：{}",
        blocked.why
    );
    assert!(
        ask.halted.lock().expect("锁").is_empty(),
        "有选项就不该停会话"
    );
    assert!(
        // 册子文案带占位符，渲染后才进回执：只断言"如实标为无围栏"这个稳定事实，不复制整段文案。
        out.output.contains("无围栏"),
        "回执要如实标为无围栏：{}",
        out.output
    );
    assert!(
        out.output.contains("RAN"),
        "选了跑一次就要真跑起来：{}",
        out.output
    );
    // ② 用户选"放弃这次调用"：不执行，回执写清哪一环、哪个目录、缺什么、怎么补。
    let ask = RecordingAsk::new(Some(OPT_FENCE_ABORT));
    let out = tools.run(
        &spec,
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &command,
        "{}",
        &[],
        None,
        Some(&ask),
        Some(&gate),
    );
    assert!(!out.ok, "放弃 = 不执行");
    assert!(
        !out.output.contains("RAN"),
        "放弃之后命令绝不许跑：{}",
        out.output
    );
    for want in ["没有执行", "怎么补"] {
        assert!(
            out.output.contains(want),
            "回执要写清 {}：{}",
            want,
            out.output
        );
    }
    // ③ 没有可回答的前端（纯终端 / e2e）：没有可点的选项 = 不执行（fail-closed）。
    let out = tools.run(
        &spec,
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        &command,
        "{}",
        &[],
        None,
        None,
        Some(&gate),
    );
    assert!(!out.ok, "没有可回答的前端 = 不执行");
    assert!(
        !out.output.contains("RAN"),
        "没有可回答的前端时命令绝不许跑：{}",
        out.output
    );
    assert!(out.output.contains("没有执行"), "{}", out.output);
    // 收尾：撤掉这次写下的授权、删掉台账——测试不在本机留痕。
    if let Err(e) = confine::release_fence(&spec, &home) {
        eprintln!("[诊断] 撤权未完成（{}）：要收尾请跑 --fence-clean", e);
    }
    confine::clean(&crate::kernel::layout_fixture::state(&home)).ok();
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- 一次性 shell（T3 真实进程） ----------
#[cfg(unix)]
fn shell_fence_ready() -> bool {
    let c = confine::capability();
    c.fs && c.net
}

#[cfg(unix)]
#[test]
fn real_shell_reports_chinese_and_exit_code() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过 shell 契约");
        return;
    };
    if !shell_fence_ready() {
        eprintln!("[探针] 本机围栏不可用（环境结论），跳过 shell 契约");
        return;
    }
    let dir = crate::testkit::scratch("proc-shell-basic");
    let tools = real_runner(exe, &dir, 30);
    let out = tools.run_shell(
        &crate::kernel::ports::ShellRun {
            fence: &spec_for(&dir),
            script: "printf '中文\\n'; exit 3",
            timeout: Duration::from_secs(10),
            cancel: None,
            path: None,
            ask: None,
            gate: None,
        },
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
    );
    assert!(!out.ok, "退出码 3 应如实失败：{}", out.output);
    assert!(out.output.contains("中文"), "{}", out.output);
    // 执行事实排在最前；其后只允许围栏自己交回的事实（围栏确已装上加工具失败 → fence.scope）。
    let codes = codes_of(&out);
    assert_eq!(
        codes.first().copied(),
        Some(codes::SHELL_EXIT),
        "{}",
        out.output
    );
    assert!(
        codes[1..].iter().all(|code| *code == codes::FENCE_SCOPE),
        "围栏说明只许是正向范围声明：{:?}",
        codes
    );
    assert_eq!(
        out.notes[0].args.get("code").map(String::as_str),
        Some("3"),
        "说明要带退出码：{}",
        out.output
    );
    let body = crate::kernel::domain::render::render_receipt(&out.output, &out.notes);
    assert!(body.contains("shell.exit"), "模型通道要看到稳定码：{body}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn real_shell_returns_the_whole_body_because_the_budget_truncates() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过 shell 长输出契约");
        return;
    };
    if !shell_fence_ready() {
        eprintln!("[探针] 本机围栏不可用（环境结论），跳过 shell 长输出契约");
        return;
    }
    let dir = crate::testkit::scratch("proc-shell-long");
    let tools = real_runner(exe, &dir, 30);
    let out = tools.run_shell(
        &crate::kernel::ports::ShellRun {
            fence: &spec_for(&dir),
            script: "i=0; while [ $i -lt 20000 ]; do printf a; i=$((i+1)); done; printf TAIL",
            timeout: Duration::from_secs(10),
            cancel: None,
            path: None,
            ask: None,
            gate: None,
        },
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
    );
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("TAIL"), "结尾要保留：{}", out.output);
    assert!(
        out.output.len() > 20_000,
        "内核只装配、不裁正文（截断统一由回执预算做）：{} 字符",
        out.output.len()
    );
    assert!(
        !out.output.contains("[结果截断]") && !out.output.contains("[截断] 输出共"),
        "内核不得自带截断标记：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn real_shell_timeout_and_cancel_kill_the_tree() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过 shell 超时契约");
        return;
    };
    if !shell_fence_ready() {
        eprintln!("[探针] 本机围栏不可用（环境结论），跳过 shell 超时契约");
        return;
    }
    let dir = crate::testkit::scratch("proc-shell-stop");
    let tools = real_runner(exe, &dir, 30);
    let spec = spec_for(&dir);
    let started = Instant::now();
    let out = tools.run_shell(
        &crate::kernel::ports::ShellRun {
            fence: &spec,
            script: "sleep 5",
            timeout: Duration::from_secs(1),
            cancel: None,
            path: None,
            ask: None,
            gate: None,
        },
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
    );
    assert!(!out.ok, "{}", out.output);
    assert_eq!(codes_of(&out), vec![codes::SHELL_TIMEOUT], "{}", out.output);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "超时后不得继续等"
    );

    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let set = std::sync::Arc::clone(&flag);
    let spec2 = spec.clone();
    let started = Instant::now();
    let h = std::thread::spawn(move || {
        tools.run_shell(
            &crate::kernel::ports::ShellRun {
                fence: &spec2,
                script: "sleep 5",
                timeout: Duration::from_secs(30),
                cancel: Some(&set),
                path: None,
                ask: None,
                gate: None,
            },
            &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        )
    });
    std::thread::sleep(Duration::from_millis(300));
    flag.store(true, std::sync::atomic::Ordering::Relaxed);
    let out = h.join().expect("shell 线程");
    assert!(!out.ok, "{}", out.output);
    assert_eq!(
        codes_of(&out),
        vec![codes::SHELL_CANCELLED],
        "{}",
        out.output
    );
    assert!(started.elapsed() < Duration::from_secs(5), "停止要立刻收树");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn real_shell_fence_denies_outside_paths_without_claiming_a_reason() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过 shell 围栏契约");
        return;
    };
    if !shell_fence_ready() {
        eprintln!("[探针] 本机围栏不可用（环境结论），跳过 shell 围栏契约");
        return;
    }
    let inside = crate::testkit::scratch("proc-shell-inside");
    let outside = crate::testkit::scratch("proc-shell-outside");
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "SHELL-SECRET").expect("写 secret");
    let mut spec = spec_for(&inside);
    spec.home = inside.clone();
    let tools = real_runner(exe, &inside, 30);
    let out = tools.run_shell(
        &crate::kernel::ports::ShellRun {
            fence: &spec,
            script: &format!("cat {}", secret.display()),
            timeout: Duration::from_secs(10),
            cancel: None,
            path: None,
            ask: None,
            gate: None,
        },
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
    );
    assert!(!out.ok, "{}", out.output);
    assert!(!out.output.contains("SHELL-SECRET"), "{}", out.output);
    // 拒绝发生在工具进程内部：回执交执行事实与正向范围声明，不声称"被围栏拒绝"（那是猜的）。
    let codes = codes_of(&out);
    assert_eq!(
        codes.first().copied(),
        Some(codes::SHELL_EXIT),
        "{}",
        out.output
    );
    if codes.len() > 1 {
        assert_eq!(codes[1], codes::FENCE_SCOPE, "{}", out.output);
        let write = out.notes[1]
            .args
            .get("write")
            .map(String::as_str)
            .unwrap_or("");
        assert!(
            write.contains(inside.to_string_lossy().as_ref()),
            "范围要与授权同一份清单：{}",
            write
        );
    }
    assert!(!out.output.contains("被围栏拒绝"), "{}", out.output);
    let _ = std::fs::remove_dir_all(&inside);
    let _ = std::fs::remove_dir_all(&outside);
}

/// 目的：生成的 .ps1 让**未处理的 PowerShell 错误**以非 0 收场；显式容错与原生退出码不变。
///   同时钉住两条容易被当成工具缺陷的回执口径：调用方降级错误后失败不进退出码；首个原生命令之前
///   `$LASTEXITCODE` 是空而不是 0。
/// 约束：这条契约只测脚本包装本身，不装容器围栏（CI 无 ACL 也能跑）；缺 PowerShell 就如实跳过。
#[cfg(windows)]
#[test]
fn generated_shell_script_fails_on_unhandled_powershell_errors() {
    let dir = crate::testkit::scratch("proc-shell-script-stop");
    let tools = ProcTools::new(
        PathBuf::from("not-used"),
        dir.clone(),
        crate::kernel::layout_fixture::state(&dir),
        acl_off(),
    );
    let program =
        tools.powershell_program_for(&crate::kernel::contracts::fence::FenceRunPolicy::default());
    if crate::kernel::detail::host_probe::find_exe(program).is_none() {
        eprintln!("[探针] 本机没有 {}：跳过 PowerShell 脚本契约", program);
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let spec = spec_for(&dir);
    let cases = [
        (
            "Get-Content C:\\definitely-missing-solomni-xyz",
            Some(1),
            "未处理的 cmdlet 错误要以 1 中止",
            None,
        ),
        (
            "Write-Error \"boom\"",
            Some(1),
            "Write-Error 要以 1 中止",
            None,
        ),
        (
            "Get-Content C:\\definitely-missing-solomni-xyz -ErrorAction SilentlyContinue; Write-Output ok",
            Some(0),
            "显式静默的错误不算失败",
            Some("ok"),
        ),
        ("cmd /c exit 3", Some(3), "原生退出码照旧转发", None),
        // 报告 #2 的现场：调用方自己把错误降级以后，失败只进 stderr——包装器不假装成功，也不替脚本猜。
        (
            "$ErrorActionPreference = 'Continue'; New-Item -ItemType File -Path no-such-dir\\x.txt -ErrorAction Continue | Out-Null; Write-Output done",
            Some(0),
            "降级后的失败不进退出码（要靠退出码判成败就别降级）",
            Some("done"),
        ),
        // 报告 #3 的现场：cmdlet 不写 $LASTEXITCODE，首个原生命令之前它是空，不是 0。
        (
            "if ($null -eq $LASTEXITCODE) { Write-Output 'last-exit-null' } else { Write-Output \"last-exit=$LASTEXITCODE\" }",
            Some(0),
            "首个原生命令之前 $LASTEXITCODE 是空",
            Some("last-exit-null"),
        ),
        (
            "if (($OutputEncoding.GetPreamble().Length -eq 0) -and ([Console]::OutputEncoding.GetPreamble().Length -eq 0)) { Write-Output 'utf8-no-bom' } else { Write-Output 'utf8-has-bom' }",
            Some(0),
            "Windows PowerShell 5.1 的 UTF8 编码不能带 BOM（管道给原生程序会脏输入）",
            Some("utf8-no-bom"),
        ),
    ];
    for (script, want, why, must_see) in cases {
        let (_, path) = tools
            .shell_script_file(&crate::kernel::ports::ShellRun {
                fence: &spec,
                script,
                timeout: Duration::from_secs(10),
                cancel: None,
                path: None,
                ask: None,
                gate: None,
            })
            .expect("生成 shell 脚本");
        let out = std::process::Command::new(program)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&path)
            .output()
            .expect("跑 PowerShell");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            want,
            "{}（{}，script = {}）",
            why,
            stderr,
            script
        );
        if want == Some(1) {
            assert!(!stderr.trim().is_empty(), "错误要留在 stderr：{}", script);
        }
        if let Some(needle) = must_see {
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                stdout.contains(needle),
                "stdout 缺少 {needle:?}（{stdout}，script = {script}）"
            );
        }
        let _ = std::fs::remove_file(&path);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：真的用无沙箱策略跑一次 shell：PATH 里只有 Store 别名时也必须选到 pwsh 7，而不是回退 5.1。
#[cfg(windows)]
#[test]
fn unfenced_real_shell_uses_pwsh7_when_the_store_alias_is_in_path() {
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过无沙箱 pwsh 7 契约");
        return;
    };
    if crate::kernel::detail::host_probe::find_exe("pwsh").is_none() {
        eprintln!("[探针] 本机没有 pwsh：跳过无沙箱 pwsh 7 契约");
        return;
    }
    let dir = crate::testkit::scratch("proc-shell-unfenced-pwsh");
    let home = dir.join(".home");
    let _ = std::fs::create_dir_all(&home);
    let tools = ProcTools::new(
        exe,
        home.clone(),
        crate::kernel::layout_fixture::state(&home),
        acl_off(),
    );
    let mut spec = spec_for(&dir);
    spec.home = dir.clone();
    let out = tools.run_shell(
        &crate::kernel::ports::ShellRun {
            fence: &spec,
            script: "Write-Output ('PSMAJOR=' + $PSVersionTable.PSVersion.Major)",
            timeout: Duration::from_secs(30),
            cancel: None,
            path: None,
            ask: None,
            gate: None,
        },
        &crate::kernel::contracts::fence::FenceRunPolicy {
            unfenced: true,
            ..Default::default()
        },
    );
    assert!(out.ok, "无沙箱 shell 应成功：{}", out.output);
    assert!(
        out.output.contains("PSMAJOR=7"),
        "无沙箱会话应走 pwsh 7（而不是回退 5.1）：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：环境块用的 shell 描述来自真实探测——不再写“可能是 5.1”，无沙箱档和围栏档各按实际选择。
#[test]
fn host_shell_description_reports_the_selected_interpreter() {
    let fenced = super::host_shell_description(false);
    let unfenced = super::host_shell_description(true);
    eprintln!("fenced={fenced}");
    eprintln!("unfenced={unfenced}");
    assert!(!fenced.trim().is_empty() && !unfenced.trim().is_empty());
    assert!(!fenced.contains("可能是"), "不能再用猜测文案：{fenced}");
    assert!(!unfenced.contains("可能是"), "不能再用猜测文案：{unfenced}");
    #[cfg(windows)]
    {
        assert!(
            fenced.contains("PowerShell"),
            "Windows 宿主应报告 PowerShell：{fenced}"
        );
        assert!(
            unfenced.contains("PowerShell"),
            "Windows 宿主应报告 PowerShell：{unfenced}"
        );
    }
    #[cfg(unix)]
    {
        assert!(
            fenced.contains("bash") || fenced.contains("sh") || fenced.contains("dash"),
            "POSIX 宿主应报告 bash/sh/dash：{fenced}"
        );
    }
}

#[cfg(windows)]
#[test]
fn real_shell_uses_powershell_utf8_exit_code_and_cleans_its_script() {
    #[cfg(windows)]
    let _fence = crate::testkit::fence_acl_guard();
    if !fence_live() {
        eprintln!("[探针] 未开启真机围栏测试（会写本机 ACL）：跳过 Windows shell 契约");
        return;
    }
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过 Windows shell 契约");
        return;
    };
    for program in ["pwsh", "powershell"] {
        let Some(found) = crate::kernel::detail::host_probe::find_exe(program) else {
            eprintln!("[探针] 本机没有 {}：跳过它的 PowerShell 契约", program);
            continue;
        };
        // WindowsApps 的别名在受限令牌下 CreateProcess 会直接失败（本机与 CI 都见过）：如实跳过。
        if found.to_string_lossy().contains("WindowsApps") {
            eprintln!(
                "[探针] {} 是 WindowsApps 别名，受限令牌下起不来：跳过",
                program
            );
            continue;
        }
        let dir = crate::testkit::scratch(&format!("proc-shell-{}", program));
        let home = dir.join(".home");
        let tools = real_runner_with_write(exe.clone(), &home).with_powershell(Some(program));
        let mut spec = spec_for(&dir);
        spec.home = dir.clone();
        let out = tools.run_shell(
            &crate::kernel::ports::ShellRun {
                fence: &spec,
                script: "Write-Output '中文'; exit 3",
                timeout: Duration::from_secs(30),
                cancel: None,
                path: None,
                ask: None,
                gate: None,
            },
            &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        );
        assert!(!out.ok, "{}（{}）", out.output, program);
        assert!(out.output.contains("中文"), "{}（{}）", out.output, program);
        // 执行事实排在最前；其后只允许围栏自己交回的事实（降级 / 拒绝 / 正向范围声明）。
        let codes = codes_of(&out);
        assert_eq!(
            codes.first().copied(),
            Some(codes::SHELL_EXIT),
            "{}（{}）",
            out.output,
            program
        );
        assert!(
            codes[1..].iter().all(|code| matches!(
                *code,
                codes::FENCE_SCOPE
                    | codes::FENCE_DEGRADED_FS
                    | codes::FENCE_DEGRADED_NET
                    | codes::FENCE_DEGRADED_TREE
            )),
            "围栏说明只许是结构化事实：{:?}",
            codes
        );
        assert_eq!(
            out.notes[0].args.get("code").map(String::as_str),
            Some("3"),
            "{}（{}）",
            out.output,
            program
        );
        // 未处理 cmdlet 错误也要非 0。用 Write-Error：它只依赖内核自带 Utility；
        // 容器里的 5.1 找不到 Management（Get-Content 会变 CommandNotFound），不适合验这条契约。
        let out = tools.run_shell(
            &crate::kernel::ports::ShellRun {
                fence: &spec,
                script: "Write-Error 'boom'",
                timeout: Duration::from_secs(30),
                cancel: None,
                path: None,
                ask: None,
                gate: None,
            },
            &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        );
        assert!(!out.ok, "未处理错误要失败（{}）：{}", program, out.output);
        assert_eq!(
            out.notes[0].args.get("code").map(String::as_str),
            Some("1"),
            "{}（{}）",
            out.output,
            program
        );
        let leftovers = std::fs::read_dir(&dir)
            .expect("读 shell 目录")
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".solomni-shell-")
            })
            .count();
        assert_eq!(leftovers, 0, "临时 .ps1 要清掉");
        let _ = confine::release_fence(&spec, &home);
        confine::clean(&crate::kernel::layout_fixture::state(&home)).ok();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 目的：Windows 真机上相对路径必须落在私有沙箱 cwd（shell 的 cwd 契约）。
#[cfg(windows)]
#[test]
fn real_windows_shell_writes_relative_files_in_its_private_cwd() {
    #[cfg(windows)]
    let _fence = crate::testkit::fence_acl_guard();
    if !fence_live() {
        eprintln!("[探针] 未开启真机围栏测试（会写本机 ACL）：跳过 Windows shell cwd 契约");
        return;
    }
    let Some(exe) = built_exe() else {
        eprintln!("[探针] 未找到已构建的产品可执行文件，跳过 Windows shell cwd 契约");
        return;
    };
    let dir = crate::testkit::scratch("proc-shell-cwd");
    let home = dir.join(".home");
    let tools = real_runner_with_write(exe, &home);
    let mut spec = spec_for(&dir);
    spec.home = dir.clone();
    let out = tools.run_shell(&crate::kernel::ports::ShellRun {
        fence: &spec,
        // 先如实交出三处「当前在哪」：定位（provider）、脚本根、进程 cwd——失败时据此判定是谁没到位。
        script: "Write-Output (\"loc=\" + (Get-Location).Path + \" | root=\" + $PSScriptRoot + \" | cur=\" + [Environment]::CurrentDirectory); Set-Content -Path shell-ok.txt -Value 'CWD-OK' -Encoding utf8; Write-Output (Get-Location)",
        timeout: Duration::from_secs(30),
        cancel: None,
        path: None,
        ask: None,
        gate: None,
        },
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
    );
    let file = dir.join("shell-ok.txt");
    assert!(
        file.is_file(),
        "shell 的相对路径要落在私有沙箱：{}\n{}",
        file.display(),
        out.output
    );
    assert!(
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .contains("CWD-OK"),
        "文件内容要写进去"
    );
    assert!(
        out.output.contains(&dir.display().to_string()),
        "Get-Location 要是私有沙箱：{}\n{}",
        dir.display(),
        out.output
    );
    let _ = confine::release_fence(&spec, &home);
    confine::clean(&crate::kernel::layout_fixture::state(&home)).ok();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：围栏准备耗时的同线程交棒语义——写后读到、读过即清、每趟入口清空、非 Windows 恒无值。
/// 约束：直接操作本模块的 thread_local（同线程），不真写本机 ACL。
#[test]
fn fence_prep_handoff_is_read_once_and_reset_each_run() {
    reset_fence_prep();
    assert!(take_fence_prep().is_none(), "没走过围栏准备就没有值");

    let seven = FenceTiming {
        total: Duration::from_secs(7),
        steps: Vec::new(),
    };
    FENCE_PREP.with(|slot| slot.set(Some(seven.clone())));
    assert_eq!(take_fence_prep(), Some(seven.clone()));
    assert_eq!(seven.total.as_secs(), 7, "回执口径仍是总秒数");
    assert!(
        take_fence_prep().is_none(),
        "读即清：同一趟的交棒只能被取走一次"
    );

    // 上一趟留下没取走的值，下一趟入口会清掉（线程池复用同一线程时不能串味）。
    FENCE_PREP.with(|slot| {
        slot.set(Some(FenceTiming {
            total: Duration::from_secs(9),
            steps: Vec::new(),
        }))
    });
    reset_fence_prep();
    assert!(take_fence_prep().is_none(), "新一趟入口先清空");

    #[cfg(not(windows))]
    assert!(
        take_fence_prep().is_none(),
        "非 Windows 没有围栏准备，恒为空"
    );
}

/// 守门进程起不来：如实回执「启动失败」，不 panic、不假装跑过。
#[test]
fn missing_launcher_binary_is_reported_honestly() {
    let dir = crate::testkit::scratch("proc-tools-missing-exe");
    let tools = real_runner(PathBuf::from("definitely-not-here-solomni"), &dir, 5);
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        "echo hi",
        "{}",
        &[],
        None,
        None,
        None,
    );
    assert!(!out.ok);
    assert_eq!(codes_of(&out), vec![codes::RUN_SPAWN_FAILED]);
    assert!(
        out.output.is_empty(),
        "启动失败没有进程输出：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：工具进程按 owner 预算拒绝：同一 owner 占满后立即回执并点名，不拉起子进程。
#[test]
fn tool_process_refuses_over_owner_budget_and_names_the_owner() {
    use crate::kernel::detail::io::admit;
    let dir = crate::testkit::scratch("proc-admit-owner");
    let admission = std::sync::Arc::new(admit::Admission::new(admit::Limits {
        processes: 1,
        processes_per_owner: 1,
        ..admit::Limits::default()
    }));
    let wait = admit::Wait::new(Duration::from_millis(200));
    let _held = admission
        .acquire_process(admit::Lane::Interactive, "proc", &wait)
        .expect("首个名额");
    let tools = ProcTools::new(
        PathBuf::from("solomni"),
        dir.clone(),
        crate::kernel::layout_fixture::state(&dir),
        acl_off(),
    )
    .with_admission(std::sync::Arc::clone(&admission));
    let out = tools.run(
        &spec_for(&dir),
        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
        "echo hi",
        "{}",
        &[],
        None,
        None,
        None,
    );
    assert!(!out.ok, "超额应当不执行");
    assert!(
        out.output.contains("proc"),
        "必须点名 owner：{}",
        out.output
    );
    assert!(
        out.output.contains("预算"),
        "必须说清是 owner 预算：{}",
        out.output
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：`run_to_end` 走后台车道：满员时排队等空位，拿到后照常跑完。
#[test]
fn run_to_end_waits_for_a_free_process_slot() {
    use crate::kernel::detail::io::admit;
    let admission = admit::Admission::new(admit::Limits {
        processes: 2,
        processes_per_owner: 0,
        ..admit::Limits::default()
    });
    let wait = admit::Wait::new(Duration::from_secs(2));
    let first = admission
        .acquire_process(admit::Lane::Interactive, "other", &wait)
        .expect("名额一");
    let second = admission
        .acquire_process(admit::Lane::Interactive, "other", &wait)
        .expect("名额二");
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        drop(first);
    });
    #[cfg(windows)]
    let (program, args) = ("cmd", vec!["/C".to_string(), "exit 0".to_string()]);
    #[cfg(not(windows))]
    let (program, args) = ("sh", vec!["-c".to_string(), "exit 0".to_string()]);
    let run = Run {
        program: Path::new(program),
        args: &args,
        env: &[],
        cwd: None,
        timeout: Duration::from_secs(10),
        stdin: None,
        owner: "provision",
    };
    let started = Instant::now();
    let done = run_to_end_with(&admission, &run).expect("空位释放后应当跑完");
    assert!(done.ok(), "命令应当成功：{:?}", done.code);
    assert!(
        started.elapsed() >= Duration::from_millis(120),
        "应当等过被占满的那一段：{:?}",
        started.elapsed()
    );
    release.join().expect("释放线程");
    drop(second);
}

/// 目的：`run_to_end` 的 owner 预算满时立即拒绝并点名，不静默排队到超时。
#[test]
fn run_to_end_refuses_over_owner_budget_and_names_the_owner() {
    use crate::kernel::detail::io::admit;
    let admission = admit::Admission::new(admit::Limits {
        processes: 4,
        processes_per_owner: 1,
        ..admit::Limits::default()
    });
    let wait = admit::Wait::new(Duration::from_millis(200));
    let _held = admission
        .acquire_process(admit::Lane::Interactive, "installer", &wait)
        .expect("首个名额");
    let args: Vec<String> = Vec::new();
    let run = Run {
        program: Path::new("definitely-not-here-solomni"),
        args: &args,
        env: &[],
        cwd: None,
        timeout: Duration::from_secs(10),
        stdin: None,
        owner: "installer",
    };
    let err = run_to_end_with(&admission, &run).expect_err("owner 预算满应当拒绝");
    assert!(err.contains("installer"), "必须点名 owner：{err}");
    assert!(err.contains("预算"), "必须说清是 owner 预算：{err}");
}

/// 目的：Windows 视图盘只属于 shell 调用；模块/文件工具的运行不能拿它（否则 cwd 变 Z:，相对 helper 程序名在容器里解析不到）。
#[cfg(windows)]
#[test]
fn only_shell_runs_get_the_windows_view_drive() {
    let view = crate::kernel::contracts::view::ViewSpec {
        letter: "Z:".to_string(),
        root: PathBuf::from(r"C:\product"),
    };
    crate::kernel::contracts::view::install(Some(view));
    assert!(
        view_for_job(false).is_none(),
        "模块/文件工具（非 shell）不能带视图盘"
    );
    assert!(view_for_job(true).is_some(), "shell 才保留视图盘");
    crate::kernel::contracts::view::clear_if_letter("Z:");
}
