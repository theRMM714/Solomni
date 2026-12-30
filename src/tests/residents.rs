//! 目的：常驻服务单元的行为用例——只经 `units/business/residents/api.rs` 的面。
//! 管：清单与状态、起停、调用回执（含隐秘字段注入与脱敏）、崩溃标记、按租约回收。
//! 不管：真实协议进程（在 `src/units/business/residents/detail/`）；MCP 协议细节（由 T5 旅程 `mcp` 覆盖）。
//! 联动：src/units/business/residents/api.rs；装配见 src/entry/assembly.rs。

use super::prelude::*;
use crate::units::business::catalog::modules::api::{
    FsPerms, OperationDecl, Permissions, ServiceDecl,
};
use crate::units::business::residents::api::{ResidentOps, ServiceState, ServiceView};

/// 目的：一个带两个常驻服务（回显 / 一调就死）与一个未知适配器服务、一个停用服务的模块。
fn demo_modules() -> Vec<Module> {
    let mut m = module_of("demo");
    let svc = |adapter: &str, command: &str, enabled: bool| ServiceDecl {
        adapter: adapter.to_string(),
        command: command.to_string(),
        desc: String::new(),
        enabled,
        options: Default::default(),
        operations: Default::default(),
    };
    m.manifest
        .services
        .insert("echo".to_string(), svc("fake", "tools/echo", true));
    m.manifest
        .services
        .get_mut("echo")
        .expect("echo 服务")
        .operations
        .insert(
            "echo".to_string(),
            OperationDecl {
                desc: "回显一次".to_string(),
                parameters: Some(
                    serde_json::json!({"type":"object","properties":{"x":{"type":"string"}}}),
                ),
            },
        );
    m.manifest
        .services
        .insert("boom".to_string(), svc("dying", "tools/boom", true));
    m.manifest
        .services
        .insert("nope".to_string(), svc("unknown", "tools/nope", true));
    m.manifest
        .services
        .insert("off".to_string(), svc("fake", "tools/off", false));
    m.manifest.config = Some(secret_config("token", "DEMO_TOKEN", "演示令牌"));
    m.private = Some(abs(&["data", "modules", "demo", "userdata"]));
    vec![m]
}

/// 目的：一个只声明一条服务的最小模块（权限面与私有区由用例指定）。
fn service_module(id: &str, permissions: Option<Permissions>) -> Module {
    let mut m = module_of(id);
    m.private = Some(abs(&["data", "modules", id, "userdata"]));
    m.manifest.permissions = permissions;
    m.manifest.services.insert(
        "echo".to_string(),
        ServiceDecl {
            adapter: "fake".to_string(),
            command: "tools/echo".to_string(),
            desc: String::new(),
            enabled: true,
            options: Default::default(),
            operations: Default::default(),
        },
    );
    m
}

/// 目的：装好的一组入站面：常驻服务 + 值面 + 可观察的假适配器。
struct Harness {
    residents: Arc<dyn ResidentOps + Send + Sync>,
    fake: Arc<FakeServiceAdapter>,
    secrets: Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>,
    fence: Arc<RecordingFence>,
}

fn harness() -> Harness {
    harness_of(demo_modules())
}

fn harness_of(mods: Vec<Module>) -> Harness {
    let fake = Arc::new(FakeServiceAdapter::new());
    let modules = test_modules(Arc::new(VecSource(mods)));
    let secrets = crate::entry::assembly::secrets_with(
        Arc::clone(&modules),
        Arc::new(InMemorySecretStore::new()),
    )
    .expect("装隐秘字段入站面");
    let dying: Arc<dyn crate::units::business::residents::ports::ServiceAdapter + Send + Sync> =
        Arc::new(DyingServiceAdapter);
    let fence = Arc::new(RecordingFence::new());
    let residents = crate::entry::assembly::residents(
        vec![
            Arc::clone(&fake)
                as Arc<dyn crate::units::business::residents::ports::ServiceAdapter + Send + Sync>,
            dying,
        ],
        modules,
        Arc::clone(&secrets),
        Arc::clone(&fence) as Arc<dyn crate::kernel::ports::FenceHost + Send + Sync>,
    );
    Harness {
        residents: Arc::new(residents),
        fake,
        secrets,
        fence,
    }
}

fn view(h: &Harness, name: &str) -> ServiceView {
    h.residents
        .services()
        .expect("服务清单")
        .into_iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("清单里没有服务 {}", name))
}

#[test]
pub(crate) fn services_report_state_and_name_unknown_adapters() {
    let h = harness();
    assert_eq!(
        view(&h, "echo").state,
        ServiceState::Stopped,
        "启用但还没起"
    );
    assert!(view(&h, "echo").reason.is_empty());
    assert_eq!(
        view(&h, "off").state,
        ServiceState::Disabled,
        "作者没开默认启用"
    );
    let nope = view(&h, "nope");
    assert_eq!(nope.state, ServiceState::Stopped);
    assert!(
        nope.reason.contains("未知适配器：unknown"),
        "{}",
        nope.reason
    );
    assert!(
        nope.reason.contains("dying"),
        "可用适配器要如实列出：{}",
        nope.reason
    );
}

#[test]
pub(crate) fn start_exposes_operations_and_marks_ready() {
    let h = harness();
    let ops = h.residents.start("demo", "echo", "L1").expect("启动");
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].name, "echo");
    assert!(ops[0].parameters.is_some(), "操作带的参数契约要原样带出");
    let v = view(&h, "echo");
    assert_eq!(v.state, ServiceState::Ready);
    assert_eq!(v.operations.len(), 1);
    assert_eq!(h.fake.calls.lock().expect("锁")[0], "start:echo");
}

#[test]
pub(crate) fn call_injects_declared_secrets_and_redacts_the_receipt() {
    let h = harness();
    h.secrets
        .set(
            &crate::units::business::catalog::secrets::api::SecretOwner::Module("demo".to_string()),
            "token",
            "s3cret",
        )
        .expect("置值");
    h.residents.start("demo", "echo", "L1").expect("启动");
    let receipt = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({"x": 1}))
        .expect("调用");
    assert!(receipt.ok);
    assert!(
        h.fake
            .envs()
            .contains(&("DEMO_TOKEN".to_string(), "s3cret".to_string())),
        "值要进服务进程的环境变量：{:?}",
        h.fake.envs()
    );
    assert!(
        receipt.output.contains("DEMO_TOKEN=***"),
        "回执出口要脱敏：{}",
        receipt.output
    );
    assert!(
        !receipt.output.contains("s3cret"),
        "回执不能带值：{}",
        receipt.output
    );
}

#[test]
pub(crate) fn stop_returns_to_stopped_and_later_calls_are_refused() {
    let h = harness();
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents.stop("demo", "echo").expect("停止");
    assert_eq!(view(&h, "echo").state, ServiceState::Stopped);
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}))
        .expect_err("停掉后调用必须被拒");
    assert!(e.contains("未启动"), "{}", e);
}

#[test]
pub(crate) fn dead_service_is_marked_failed_and_reports_the_reason() {
    let h = harness();
    h.residents.start("demo", "boom", "L2").expect("启动");
    let receipt = h
        .residents
        .call("demo", "boom", "boom", &serde_json::json!({}))
        .expect("调用本身有回执");
    assert!(!receipt.ok, "适配器失败要如实进回执");
    assert_eq!(receipt.output, "服务进程已结束（EOF）");
    assert_eq!(
        view(&h, "boom").state,
        ServiceState::Failed("服务进程已结束".to_string())
    );
    let e = h
        .residents
        .call("demo", "boom", "boom", &serde_json::json!({}))
        .expect_err("已崩溃的服务再调必须被拒");
    assert!(e.contains("进程已结束（上次：服务进程已结束）"), "{}", e);
}

#[test]
pub(crate) fn reap_stops_only_the_matching_lease_and_clears_its_failures() {
    let h = harness();
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents.start("demo", "boom", "L2").expect("启动");
    h.residents
        .call("demo", "boom", "boom", &serde_json::json!({}))
        .expect("调用");
    h.residents.reap("L2").expect("回收 L2");
    assert_eq!(
        view(&h, "boom").state,
        ServiceState::Stopped,
        "失败记录随该租约一起清掉"
    );
    assert_eq!(
        view(&h, "echo").state,
        ServiceState::Ready,
        "别的租约不受影响"
    );
    h.residents.reap("L1").expect("回收 L1");
    assert_eq!(view(&h, "echo").state, ServiceState::Stopped);
}

#[test]
pub(crate) fn start_enabled_starts_only_author_enabled_services() {
    let h = harness();
    let lines = h.residents.start_enabled();
    assert!(
        lines.iter().any(|l| l.contains("已拉起 demo.echo")),
        "{:?}",
        lines
    );
    assert!(
        lines.iter().any(|l| l.contains("已拉起 demo.boom")),
        "{:?}",
        lines
    );
    assert!(
        !lines.iter().any(|l| l.contains("demo.off")),
        "停用的不起：{:?}",
        lines
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("demo.nope") && l.contains("拉起失败")),
        "未知适配器的拉起要如实报失败：{:?}",
        lines
    );
}

/// 目的：服务未就绪时也把静态声明的操作交给工具面；就绪后以适配器发现的操作为准。
#[test]
pub(crate) fn stopped_services_still_carry_static_operations_into_faces() {
    let h = harness();
    let stopped = view(&h, "echo");
    assert_eq!(stopped.state, ServiceState::Stopped);
    assert_eq!(stopped.operations.len(), 1, "静态操作在面里");
    assert_eq!(stopped.operations[0].name, "echo");
    let by = crate::units::business::agentloop::api::service_ops_of(std::slice::from_ref(&stopped));
    assert_eq!(by.get("demo").map(Vec::len), Some(1));

    h.residents.start("demo", "echo", "L1").expect("启动");
    let ready = view(&h, "echo");
    assert_eq!(ready.state, ServiceState::Ready);
    assert_eq!(ready.operations.len(), 1, "就绪后仍有同一个操作");
}

/// 目的：常驻服务缺省 fenced：模块目录只读、私有区可写（带模块数据能力 scope）、默认断网、严格围栏策略。
#[test]
pub(crate) fn fenced_service_derives_module_scoped_fence_and_strict_policy() {
    let h = harness();
    h.residents.start("demo", "echo", "L1").expect("启动");
    let fences = h.fake.fences.lock().expect("锁");
    let fence = fences.last().expect("记录到围栏");
    let private = abs(&["data", "modules", "demo", "userdata"]);
    assert_eq!(fence.lease, "L1", "会话租约进入围栏");
    assert_eq!(fence.tag, "resident/demo/echo");
    assert_eq!(fence.cwd, abs(&["demo"]));
    assert_eq!(fence.home, private);
    assert_eq!(
        fence.net,
        crate::kernel::api::fence::NetPolicy::Off,
        "fenced 服务默认断网"
    );
    assert!(
        fence.grants.iter().any(|g| {
            g.access == crate::kernel::api::fence::Access::Read
                && g.reach == crate::kernel::api::fence::Reach::Tree
                && g.path == abs(&["demo"])
        }),
        "模块目录要作为只读子树授予：{:?}",
        fence.grants
    );
    assert!(
        fence.grants.iter().any(|g| {
            g.access == crate::kernel::api::fence::Access::Write
                && g.path == private
                && g.data_scope.as_deref() == Some("demo")
        }),
        "私有区要可写且带模块数据能力 scope：{:?}",
        fence.grants
    );
    let policies = h.fake.policies.lock().expect("锁");
    let policy = policies.last().expect("记录到策略");
    assert!(policy.require_fs, "文件系统围栏必须装上");
    assert!(policy.require_net, "断网围栏必须装上");
    assert!(policy.require_tree, "进程树要收住");
    assert!(policy.require_env, "环境白名单要生效");
    assert!(!policy.allow_degraded, "围栏装不上不许降级");
    assert!(!policy.unfenced, "不是无围栏执行");
}

/// 目的：显式 permissions.run: full 仍是宿主权限例外：不做 OS 围栏，停止也不释放围栏授权。
#[test]
pub(crate) fn full_service_keeps_explicit_unfenced_policy_without_release() {
    let full = Some(Permissions {
        run: Some("full".to_string()),
        fs: None,
        net: None,
    });
    let h = harness_of(vec![service_module("fullmod", full)]);
    h.residents.start("fullmod", "echo", "L1").expect("启动");
    let policies = h.fake.policies.lock().expect("锁");
    let policy = policies.last().expect("记录到策略");
    assert!(policy.unfenced, "full = 显式无围栏执行");
    drop(policies);
    h.residents.stop("fullmod", "echo").expect("停止");
    assert!(
        h.fence.released.lock().expect("锁").is_empty(),
        "full 档没有围栏授权可撤"
    );
}

/// 目的：进程级 fenced 服务拿一次性唯一实例租约；会话回收不碰它，停止时按实例租约释放本容器授权。
#[test]
pub(crate) fn process_level_fenced_service_uses_instance_lease_and_releases_on_stop() {
    let h = harness_of(vec![service_module("svc", None)]);
    h.residents.start("svc", "echo", "").expect("启动");
    let lease = {
        let fences = h.fake.fences.lock().expect("锁");
        fences.last().expect("记录到围栏").lease.clone()
    };
    assert!(
        lease.starts_with("resident/svc/echo#call-"),
        "进程级实例要有可回收的唯一租约：{}",
        lease
    );
    h.residents.reap("L1").expect("回收别的租约");
    let view = h
        .residents
        .services()
        .expect("服务清单")
        .into_iter()
        .find(|v| v.module == "svc")
        .expect("服务视图");
    assert_eq!(view.state, ServiceState::Ready, "进程级实例不被会话回收");
    assert_eq!(view.run, "fenced");
    h.residents.stop("svc", "echo").expect("停止");
    assert_eq!(
        h.fence.released.lock().expect("锁").as_slice(),
        &["resident/svc/echo".to_string()],
        "停止要释放本实例容器授权"
    );
    assert_eq!(
        h.fence.leases.lock().expect("锁").as_slice(),
        &[lease],
        "释放要带实例的生效租约"
    );
}

/// 目的：fenced 服务的围栏授权在停止、崩溃摘除与按租约回收三条路径上都释放；崩溃仍如实标失败。
#[test]
pub(crate) fn fenced_service_releases_fence_on_stop_crash_and_reap() {
    let h = harness();
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents.stop("demo", "echo").expect("停止");
    assert_eq!(
        h.fence.released.lock().expect("锁").as_slice(),
        &["resident/demo/echo".to_string()]
    );

    let h2 = harness();
    h2.residents.start("demo", "boom", "L2").expect("启动");
    let receipt = h2
        .residents
        .call("demo", "boom", "boom", &serde_json::json!({}))
        .expect("调用有回执");
    assert!(!receipt.ok);
    assert_eq!(
        h2.fence.released.lock().expect("锁").as_slice(),
        &["resident/demo/boom".to_string()],
        "崩溃摘除要释放围栏授权"
    );

    let h3 = harness();
    h3.residents.start("demo", "echo", "L3").expect("启动");
    h3.residents.reap("L3").expect("回收");
    assert_eq!(
        h3.fence.released.lock().expect("锁").as_slice(),
        &["resident/demo/echo".to_string()],
        "按租约回收要释放围栏授权"
    );
    assert_eq!(view(&h3, "echo").state, ServiceState::Stopped);
}

/// 目的：fenced 服务没有会话/工作区/调用方 agent 上下文：声明这些域时启动如实拒绝，不静默忽略也不拉起进程。
#[test]
pub(crate) fn fenced_service_refuses_workspace_and_agent_domains_at_start() {
    let cases = [
        (
            "ws",
            FsPerms {
                read: vec!["workspace".to_string()],
                write: Vec::new(),
            },
        ),
        (
            "agentr",
            FsPerms {
                read: vec!["agent".to_string()],
                write: Vec::new(),
            },
        ),
        (
            "agentw",
            FsPerms {
                read: Vec::new(),
                write: vec!["agent".to_string()],
            },
        ),
    ];
    for (id, fs) in cases {
        let h = harness_of(vec![service_module(
            id,
            Some(Permissions {
                run: None,
                fs: Some(fs),
                net: None,
            }),
        )]);
        let e = h
            .residents
            .start(id, "echo", "L1")
            .expect_err("fenced 服务给不了这些域");
        assert!(e.contains("run: full"), "拒绝要给出路：{}", e);
        assert!(
            e.contains("workspace") || e.contains("agent"),
            "拒绝要指出是哪一项域：{}",
            e
        );
        assert!(
            h.fake.fences.lock().expect("锁").is_empty(),
            "拒绝时不拉起进程"
        );
    }
}

/// 目的：服务视图按清单真实档位报告 fenced / full（界面与信任卡片的数据源）。
#[test]
pub(crate) fn service_view_reports_run_mode_from_manifest() {
    let h = harness_of(vec![
        service_module("fencedmod", None),
        service_module(
            "fullmod",
            Some(Permissions {
                run: Some("full".to_string()),
                fs: None,
                net: None,
            }),
        ),
    ]);
    let views = h.residents.services().expect("服务清单");
    let of = |id: &str| {
        views
            .iter()
            .find(|v| v.module == id)
            .expect("服务视图")
            .run
            .clone()
    };
    assert_eq!(of("fencedmod"), "fenced");
    assert_eq!(of("fullmod"), "full");
}
