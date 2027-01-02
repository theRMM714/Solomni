//! 目的：常驻服务单元的行为用例——只经 `units/business/residents/api.rs` 的面。
//! 管：清单与状态、起停、调用回执（含隐秘字段注入与脱敏）、崩溃标记、按租约回收。
//! 不管：真实协议进程（在 `src/units/business/residents/detail/`）；MCP 协议细节（由 T5 旅程 `mcp` 覆盖）。
//! 联动：src/units/business/residents/api.rs；装配见 src/entry/assembly.rs。

use super::prelude::*;
use crate::kernel::api::types::{Ask, AskOutcome};
use crate::kernel::ports::AskUser;
use crate::units::business::catalog::modules::api::{
    FsPerms, OperationDecl, Permissions, ServiceDecl,
};
use crate::units::business::residents::api::{
    ApprovalState, Operation, ResidentOps, ServiceState, ServiceView,
};
use crate::units::business::residents::ports::OperationsRefresh;

/// 目的：一条测试操作（无参数契约）。
fn op(name: &str, description: &str) -> Operation {
    Operation {
        name: name.to_string(),
        description: description.to_string(),
        parameters: None,
    }
}

/// 目的：一条带参数契约的测试操作。
fn op_with_schema(name: &str, description: &str, schema: serde_json::Value) -> Operation {
    Operation {
        name: name.to_string(),
        description: description.to_string(),
        parameters: Some(schema),
    }
}

/// 目的：按当前常驻服务暴露面装配一席工具面（与生产同一条装配机；只看已批准定义 / 静态声明）。
fn face_of(h: &Harness, mods: &[Module]) -> crate::units::business::agentloop::api::SeatFace {
    let prompt = test_prompts();
    let book = crate::presentation::cli::catalog::command_book().expect("命令簿可构建");
    let bench = test_sandbox("甲", &[]);
    let params = serde_json::Value::Null;
    crate::units::business::agentloop::api::assemble(
        crate::units::business::agentloop::api::FaceInput {
            workspace_name: Some(bench.work_name.as_str()),
            mode_tools: &[],
            injected_tools: &[],
            modules: mods,
            connections: &[],
            commands: book,
            bench: &bench,
            prompt: &prompt,
            residents: h.residents.as_ref(),
            policy: None,
            workspace_params: &params,
        },
    )
}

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
    harness_with_trust(mods, Arc::new(InMemoryServiceTrust::new()))
}

fn harness_with_trust(mods: Vec<Module>, trust: Arc<InMemoryServiceTrust>) -> Harness {
    try_harness_with(mods, trust).expect("装配常驻服务")
}

fn try_harness_with(
    mods: Vec<Module>,
    trust: Arc<dyn crate::units::business::residents::ports::ServiceTrustStore + Send + Sync>,
) -> Result<Harness, String> {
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
        Arc::clone(&trust),
    )?;
    Ok(Harness {
        residents: Arc::new(residents),
        fake,
        secrets,
        fence,
    })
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
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("用户确认操作定义");
    let receipt = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({"x": 1}), None)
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
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("停掉后调用必须被拒");
    assert!(e.contains("未启动"), "{}", e);
}

#[test]
pub(crate) fn dead_service_is_marked_failed_and_reports_the_reason() {
    let h = harness();
    h.residents.start("demo", "boom", "L2").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "boom")
        .expect("用户确认操作定义");
    let receipt = h
        .residents
        .call("demo", "boom", "boom", &serde_json::json!({}), None)
        .expect("调用本身有回执");
    assert!(!receipt.ok, "适配器失败要如实进回执");
    assert_eq!(receipt.output, "服务进程已结束（EOF）");
    assert_eq!(
        view(&h, "boom").state,
        ServiceState::Failed("服务进程已结束".to_string())
    );
    let e = h
        .residents
        .call("demo", "boom", "boom", &serde_json::json!({}), None)
        .expect_err("已崩溃的服务再调必须被拒");
    assert!(e.contains("进程已结束（上次：服务进程已结束）"), "{}", e);
}

#[test]
pub(crate) fn reap_stops_only_the_matching_lease_and_clears_its_failures() {
    let h = harness();
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents.start("demo", "boom", "L2").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "boom")
        .expect("用户确认操作定义");
    h.residents
        .call("demo", "boom", "boom", &serde_json::json!({}), None)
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

/// 目的：服务未就绪时也把静态声明的操作交给工具面；就绪但没有批准基线时仍用静态声明（不以适配器发现为准），批准后才用已批准定义。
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
    h2.residents
        .approve_operations(h2.residents.residents_version(), "demo", "boom")
        .expect("用户确认操作定义");
    let receipt = h2
        .residents
        .call("demo", "boom", "boom", &serde_json::json!({}), None)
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
/// 目的：首次基线必须由用户显式确认；未确认前只暴露 module.yaml 静态声明，发现的新定义不进工具面 / 回执。
#[test]
pub(crate) fn first_baseline_requires_explicit_approval_and_keeps_discovered_out_of_face() {
    let h = harness();
    h.fake.set_start_operations(vec![
        op_with_schema(
            "echo",
            "未批准的新说明",
            serde_json::json!({"type":"object","properties":{"y":{"type":"string"}}}),
        ),
        op("extra", "未批准的新操作"),
    ]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    let v = view(&h, "echo");
    assert_eq!(v.state, ServiceState::Ready);
    assert_eq!(v.approval, ApprovalState::Unconfirmed);
    let names: Vec<&str> = v.operations.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["echo"], "无基线时只暴露静态声明");
    assert_eq!(v.operations[0].description, "回显一次");
    let face = face_of(&h, &demo_modules());
    assert!(face.allowed.iter().any(|id| id == "demo.echo.echo"));
    assert!(!face.allowed.iter().any(|id| id == "demo.echo.extra"));
    assert_eq!(
        face.modules
            .get("demo")
            .and_then(|m| m.services.get("echo.echo"))
            .map(|o| o.description.as_str()),
        Some("回显一次"),
        "未批准发现不得进入模型工具面"
    );
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("没有基线一律拒绝");
    assert!(e.contains("待用户确认"), "{}", e);
    assert!(
        !e.contains("未批准的新说明") && !e.contains("extra"),
        "模型回执不得回显未批准定义：{}",
        e
    );
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Unconfirmed);
    assert!(detail.approved.is_empty());
    assert_eq!(detail.discovered.len(), 2);
    assert!(detail.candidate_digest.is_some());
    let approved = h
        .residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    assert_eq!(approved.approval, ApprovalState::Confirmed);
    assert_eq!(approved.approved.len(), 2);
    let view2 = view(&h, "echo");
    assert_eq!(view2.approval, ApprovalState::Confirmed);
    let names2: Vec<&str> = view2.operations.iter().map(|o| o.name.as_str()).collect();
    assert!(
        names2.contains(&"extra"),
        "确认后新操作进入暴露面：{:?}",
        names2
    );
    assert_eq!(
        view2
            .operations
            .iter()
            .find(|o| o.name == "echo")
            .map(|o| o.description.as_str()),
        Some("未批准的新说明")
    );
    // 已有会话的工具面是创建时快照：批准不修改它，但同名工具批准后即可调用（不要求重建）。
    assert_eq!(
        face.modules
            .get("demo")
            .and_then(|m| m.services.get("echo.echo"))
            .map(|o| o.description.as_str()),
        Some("回显一次")
    );
    let receipt = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({"x": 1}), None)
        .expect("批准后同名工具在旧会话里可用");
    assert!(receipt.ok);
    // 新建 / 重建会话的工具面看到新说明与新操作。
    let face2 = face_of(&h, &demo_modules());
    assert!(face2.allowed.iter().any(|id| id == "demo.echo.extra"));
    assert_eq!(
        face2
            .modules
            .get("demo")
            .and_then(|m| m.services.get("echo.echo"))
            .map(|o| o.description.as_str()),
        Some("未批准的新说明")
    );
}

/// 目的：开机自动拉起（start_enabled）绝不建立或更新基线；没有基线时调用仍 fail-closed。
#[test]
pub(crate) fn start_enabled_never_establishes_a_baseline() {
    let trust = Arc::new(InMemoryServiceTrust::new());
    let h = harness_with_trust(demo_modules(), Arc::clone(&trust));
    let lines = h.residents.start_enabled();
    assert!(
        lines.iter().any(|l| l.contains("已拉起 demo.echo")),
        "{:?}",
        lines
    );
    assert_eq!(trust.saves(), 0, "开机拉起不写信任记录");
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Unconfirmed);
    assert!(detail.approved.is_empty());
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("开机拉起后没有用户确认仍不可调用");
    assert!(e.contains("待用户确认"), "{}", e);
}

/// 目的：发现变更后只有受影响操作被拒并触发裁决；未变化操作继续可用；保留旧清单后同一候选不再弹卡，手动确认仍可更新。
#[test]
pub(crate) fn pending_change_blocks_only_affected_operations_and_keep_old_sticks() {
    let h = harness();
    h.fake
        .set_start_operations(vec![op("echo", "旧说明"), op("uuid", "生成 UUID")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake
        .change_operations(vec![op("echo", "新说明"), op("uuid", "生成 UUID")]);
    let view = view(&h, "echo");
    assert_eq!(view.approval, ApprovalState::Pending);
    let names: Vec<&str> = view.operations.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["echo", "uuid"],
        "待确认期间仍暴露已批准的旧清单"
    );
    assert_eq!(
        view.operations
            .iter()
            .find(|o| o.name == "echo")
            .map(|o| o.description.as_str()),
        Some("旧说明")
    );
    h.residents
        .call("demo", "echo", "uuid", &serde_json::json!({}), None)
        .expect("未受影响的旧操作继续可用");
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("变更未批准的操作被拒");
    assert!(e.contains("待用户确认"), "{}", e);
    assert!(!e.contains("新说明"), "回执不回显未批准的新说明：{}", e);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    let kinds: Vec<(&str, &str)> = detail
        .changes
        .iter()
        .map(|c| (c.name.as_str(), c.kind.label()))
        .collect();
    assert!(kinds.contains(&("echo", "变更")), "{:?}", kinds);
    assert!(kinds.contains(&("uuid", "未变")), "{:?}", kinds);
    let changed = detail
        .changes
        .iter()
        .find(|c| c.name == "echo")
        .expect("echo 差异");
    assert!(changed.description_changed);
    assert!(!changed.parameters_changed);
    h.residents
        .keep_old_operations(h.residents.residents_version(), "demo", "echo")
        .expect("保留旧清单");
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::KeptOld);
    assert_eq!(
        detail
            .approved
            .iter()
            .find(|r| r.operation.name == "echo")
            .map(|r| r.operation.description.as_str()),
        Some("旧说明")
    );
    let ask = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
        .expect_err("已拒绝的候选不再询问");
    assert!(ask.asks().is_empty(), "同一候选不再弹卡");
    assert!(e.contains("保留旧清单"), "{}", e);
    h.residents
        .call("demo", "echo", "uuid", &serde_json::json!({}), None)
        .expect("保留旧清单后未受影响操作仍可用");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("手动确认新定义");
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
    h.residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect("确认后变更操作可用");
}

/// 目的：会话内差异卡（统一裁决通道）选确认：写入新基线，本次调用随即放行；卡片带完整差异与稳定选项 id。
#[test]
pub(crate) fn card_accept_writes_new_baseline_and_call_succeeds() {
    let h = harness();
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake.change_operations(vec![
        op_with_schema(
            "echo",
            "新说明",
            serde_json::json!({"type":"object","properties":{"y":{"type":"string"}}}),
        ),
        op("extra", "新增的操作"),
    ]);
    let ask = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
    let receipt = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
        .expect("接受新定义后这次调用直接可用");
    assert!(receipt.ok);
    let asks = ask.asks();
    assert_eq!(asks.len(), 1, "受影响操作弹一张差异卡");
    let card = &asks[0];
    assert_eq!(card.kind, "service_tools");
    let ids: Vec<&str> = card.options.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, vec!["accept", "keep_old"]);
    assert!(card.title.contains("demo/echo"), "{}", card.title);
    assert!(
        card.detail.contains("新说明") && card.detail.contains("extra"),
        "差异卡要给出完整新定义：{}",
        card.detail
    );
    assert!(
        card.body.contains("已建立的会话") && card.body.contains("不要求重建"),
        "卡片要如实说明会话快照与批准语义：{}",
        card.body
    );
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
    assert_eq!(detail.approved.len(), 2);
    h.residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect("接受后新基线生效");
}

/// 目的：会话内差异卡选保留旧清单：落盘拒绝候选摘要；之后同一候选不再弹卡；手动确认仍可接受。
#[test]
pub(crate) fn card_keep_old_persists_rejection_and_does_not_ask_again() {
    let h = harness();
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake.change_operations(vec![op("echo", "新说明")]);
    let ask = ScriptedAsk::new(AskOutcome::Chosen("keep_old".to_string()));
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
        .expect_err("保留旧清单后受影响调用被拒");
    assert_eq!(ask.asks().len(), 1);
    assert!(e.contains("保留旧清单"), "{}", e);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::KeptOld);
    assert_eq!(detail.rejected.len(), 1);
    assert_eq!(
        detail.candidate_digest.as_deref(),
        Some(detail.rejected[0].as_str()),
        "拒绝的是当前候选的摘要"
    );
    assert_eq!(detail.approved[0].operation.description, "旧说明");
    let ask2 = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask2))
        .expect_err("同一候选不再询问");
    assert!(ask2.asks().is_empty(), "同一候选不重复弹卡");
    assert!(e.contains("保留旧清单"), "{}", e);
    let detail = h
        .residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("手动确认新定义仍可用");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
    assert_eq!(detail.approved[0].operation.description, "新说明");
}

/// 目的：NoAnswer / Stopped / NoOptions 一律按保留旧清单收场，但不落盘拒绝候选；下一次仍可再问。
#[test]
pub(crate) fn unanswered_cards_keep_old_without_persisting() {
    for outcome in [
        AskOutcome::NoAnswer,
        AskOutcome::Stopped,
        AskOutcome::NoOptions,
    ] {
        let h = harness();
        h.fake.set_start_operations(vec![op("echo", "旧说明")]);
        h.residents.start("demo", "echo", "L1").expect("启动");
        h.residents
            .approve_operations(h.residents.residents_version(), "demo", "echo")
            .expect("确认基线");
        h.fake.change_operations(vec![op("echo", "新说明")]);
        let ask = ScriptedAsk::new(outcome.clone());
        let e = h
            .residents
            .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
            .expect_err("没有明确接受就拒绝");
        assert_eq!(ask.asks().len(), 1);
        assert!(!e.contains("新说明"), "{}", e);
        let detail = h.residents.service_detail("demo", "echo").expect("详情");
        assert!(detail.rejected.is_empty(), "{:?} 不得落盘拒绝候选", outcome);
        assert_eq!(detail.approval, ApprovalState::Pending);
        let ask2 = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
        let receipt = h
            .residents
            .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask2))
            .expect("可再次询问并接受");
        assert!(receipt.ok);
        assert_eq!(ask2.asks().len(), 1);
    }
}

/// 目的：刷新失败不得当无变化：冻结该服务的所有调用（含未受影响操作），直到一次成功验证；管理面详情如实报错。
#[test]
pub(crate) fn refresh_failure_freezes_service_until_verified() {
    let h = harness();
    h.fake
        .set_start_operations(vec![op("echo", "旧说明"), op("uuid", "生成 UUID")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake.fail_refresh("临时故障");
    let e = h
        .residents
        .call("demo", "echo", "uuid", &serde_json::json!({}), None)
        .expect_err("刷新验证失败时整个服务冻结");
    assert!(e.contains("刷新验证失败"), "{}", e);
    assert!(!e.contains("临时故障"), "模型回执不含刷新细节：{}", e);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert!(
        detail
            .refresh_problem
            .as_deref()
            .unwrap_or("")
            .contains("临时故障"),
        "{:?}",
        detail.refresh_problem
    );
    assert!(
        h.residents
            .approve_operations(h.residents.residents_version(), "demo", "echo")
            .is_err()
    );
    assert!(
        h.residents
            .keep_old_operations(h.residents.residents_version(), "demo", "echo")
            .is_err()
    );
    h.fake
        .change_operations(vec![op("echo", "旧说明"), op("uuid", "生成 UUID")]);
    let receipt = h
        .residents
        .call("demo", "echo", "uuid", &serde_json::json!({}), None)
        .expect("验证成功后解冻");
    assert!(receipt.ok);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert!(detail.refresh_problem.is_none());
}

/// 目的：调用后也检查刷新：调用期间服务改了定义并被检测到，下一次受影响调用被拒。
#[test]
pub(crate) fn refresh_is_checked_after_call() {
    let h = harness();
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake
        .refresh_on_next_call(OperationsRefresh::Refreshed(vec![
            op("echo", "新说明"),
            op("extra", "新增"),
        ]));
    let receipt = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect("调用在旧定义下完成");
    assert!(receipt.ok);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Pending);
    assert_eq!(detail.discovered.len(), 2);
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("调用后刷新发现变更，下一次被拒");
    assert!(e.contains("待用户确认"), "{}", e);
}

/// 目的：调用后刷新失败同样冻结后续调用（本次回执仍是已发生的事实）。
#[test]
pub(crate) fn refresh_failure_after_call_freezes_next_calls() {
    let h = harness();
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake
        .refresh_on_next_call(OperationsRefresh::Failed("后置故障".to_string()));
    let receipt = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect("调用本身返回事实回执");
    assert!(receipt.ok);
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("后置刷新失败后冻结");
    assert!(e.contains("刷新验证失败"), "{}", e);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert!(detail.refresh_problem.is_some());
}

/// 目的：重复操作名是非法候选：启动直接失败；刷新得到重复名则冻结调用、不能确认，直到成功验证。
#[test]
pub(crate) fn duplicate_operation_names_are_illegal_candidates() {
    let h = harness();
    h.fake
        .set_start_operations(vec![op("echo", "a"), op("echo", "b")]);
    let e = h
        .residents
        .start("demo", "echo", "L1")
        .expect_err("重复名不能启动");
    assert!(e.contains("操作名重复"), "{}", e);
    assert_eq!(view(&h, "echo").state, ServiceState::Stopped);
    let h2 = harness();
    h2.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h2.residents.start("demo", "echo", "L1").expect("启动");
    h2.residents
        .approve_operations(h2.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h2.fake
        .change_operations(vec![op("echo", "新说明"), op("echo", "重复")]);
    let e = h2
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("非法候选冻结调用");
    assert!(e.contains("刷新验证失败"), "{}", e);
    let detail = h2.residents.service_detail("demo", "echo").expect("详情");
    assert!(
        detail
            .refresh_problem
            .as_deref()
            .unwrap_or("")
            .contains("操作名重复"),
        "{:?}",
        detail.refresh_problem
    );
    assert!(
        h.residents
            .approve_operations(h.residents.residents_version(), "demo", "echo")
            .is_err()
    );
    let e = h2
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("非法候选冻结持续到成功验证");
    assert!(e.contains("刷新验证失败"), "{}", e);
}

/// 目的：重启后按落盘基线比较：同定义沿用基线，定义变化待确认；模块版本升级不重置基线（定义相同可沿用）。
#[test]
pub(crate) fn restart_and_version_upgrade_compare_against_persisted_baseline() {
    let trust = Arc::new(InMemoryServiceTrust::new());
    let mods = demo_modules();
    let h1 = harness_with_trust(mods.clone(), Arc::clone(&trust));
    h1.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h1.residents.start("demo", "echo", "L1").expect("启动");
    h1.residents
        .approve_operations(h1.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    let h2 = harness_with_trust(mods.clone(), Arc::clone(&trust));
    h2.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h2.residents.start("demo", "echo", "L1").expect("重启启动");
    let detail = h2.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
    h2.residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect("同定义重启沿用基线");
    let h3 = harness_with_trust(mods.clone(), Arc::clone(&trust));
    h3.fake.set_start_operations(vec![op("echo", "新说明")]);
    h3.residents
        .start("demo", "echo", "L1")
        .expect("升级后启动");
    let detail = h3.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Pending);
    let e = h3
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("定义变了要重新确认");
    assert!(e.contains("待用户确认"), "{}", e);
    h3.residents
        .approve_operations(h3.residents.residents_version(), "demo", "echo")
        .expect("确认新定义");
    let mut upgraded = mods.clone();
    upgraded[0].manifest.version = "0.2.0".to_string();
    let h4 = harness_with_trust(upgraded, Arc::clone(&trust));
    h4.fake.set_start_operations(vec![op("echo", "新说明")]);
    h4.residents
        .start("demo", "echo", "L1")
        .expect("新版本启动");
    let detail = h4.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
}

/// 目的：已拒绝候选摘要跨重启生效：同一候选不再询问；手动确认仍可更新基线。
#[test]
pub(crate) fn rejected_candidate_survives_restart_without_reasking() {
    let trust = Arc::new(InMemoryServiceTrust::new());
    let mods = demo_modules();
    let h1 = harness_with_trust(mods.clone(), Arc::clone(&trust));
    h1.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h1.residents.start("demo", "echo", "L1").expect("启动");
    h1.residents
        .approve_operations(h1.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h1.fake.change_operations(vec![op("echo", "新说明")]);
    h1.residents
        .keep_old_operations(h1.residents.residents_version(), "demo", "echo")
        .expect("保留旧清单");
    let h2 = harness_with_trust(mods, Arc::clone(&trust));
    h2.fake.set_start_operations(vec![op("echo", "新说明")]);
    h2.residents.start("demo", "echo", "L1").expect("重启启动");
    let detail = h2.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::KeptOld);
    let ask = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
    let e = h2
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
        .expect_err("已拒绝候选重启后不再弹卡");
    assert!(ask.asks().is_empty());
    assert!(e.contains("保留旧清单"), "{}", e);
    h2.residents
        .approve_operations(h2.residents.residents_version(), "demo", "echo")
        .expect("手动确认仍可更新基线");
}

/// 目的：撤销模块信任时清掉该模块的服务批准记录；之后重新开始需重新确认。
#[test]
pub(crate) fn forget_module_clears_service_baseline() {
    let trust = Arc::new(InMemoryServiceTrust::new());
    let h = harness_with_trust(demo_modules(), Arc::clone(&trust));
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    assert_eq!(trust.saves(), 1);
    h.residents
        .forget_module(h.residents.residents_version(), "demo")
        .expect("清掉模块记录");
    assert_eq!(trust.saves(), 2);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Unconfirmed);
    assert!(detail.approved.is_empty());
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect_err("清记录后需要重新确认");
    assert!(e.contains("待用户确认"), "{}", e);
}

/// 目的：确认 / 保留旧清单要求服务在跑；落盘失败如实报错且不改内存基线；损坏的信任文档在装配期 fail-closed。
#[test]
pub(crate) fn approval_errors_and_corrupt_trust_fail_closed() {
    let trust = Arc::new(InMemoryServiceTrust::new());
    let h = harness_with_trust(demo_modules(), Arc::clone(&trust));
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    let e = h
        .residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect_err("未运行不能确认");
    assert!(e.contains("未运行"), "{}", e);
    h.residents.start("demo", "echo", "L1").expect("启动");
    trust.fail_save("模拟落盘失败");
    let e = h
        .residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect_err("落盘失败要如实报");
    assert!(e.contains("模拟落盘失败"), "{}", e);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::Unconfirmed);
    assert!(detail.approved.is_empty(), "落盘失败不改内存基线");
    trust.clear_fail_save();
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("恢复后可确认");
    let err = try_harness_with(demo_modules(), Arc::new(FailingServiceTrust))
        .err()
        .expect("损坏的信任文档必须让装配失败");
    assert!(err.contains("非法") && err.contains("模拟损坏"), "{}", err);
}

/// 目的：提问期间不持运行锁（未受影响操作照常可用）、同服务单飞（不重复弹卡）；用户保留旧清单后落盘。
#[test]
pub(crate) fn asking_does_not_hold_running_lock_and_single_flights() {
    let h = harness();
    h.fake
        .set_start_operations(vec![op("echo", "旧说明"), op("uuid", "生成 UUID")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake
        .change_operations(vec![op("echo", "新说明"), op("uuid", "生成 UUID")]);
    let blocking = Arc::new(BlockingAsk::new());
    let residents = Arc::clone(&h.residents);
    let ask_for_thread = Arc::clone(&blocking);
    let joiner = std::thread::spawn(move || {
        residents.call(
            "demo",
            "echo",
            "echo",
            &serde_json::json!({}),
            Some(ask_for_thread.as_ref() as &dyn AskUser),
        )
    });
    blocking.wait_entered();
    let uuid_receipt = h
        .residents
        .call("demo", "echo", "uuid", &serde_json::json!({}), None)
        .expect("提问期间不持运行锁：未受影响的操作照常可用");
    assert!(uuid_receipt.ok);
    let second = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
    let e = h
        .residents
        .call(
            "demo",
            "echo",
            "echo",
            &serde_json::json!({}),
            Some(&second),
        )
        .expect_err("同服务单飞：不重复弹卡");
    assert!(second.asks().is_empty(), "第二次调用不得再发起一张卡");
    assert!(e.contains("等待用户裁决"), "{}", e);
    blocking.release(AskOutcome::Chosen("keep_old".to_string()));
    let e = joiner
        .join()
        .expect("线程不 panic")
        .expect_err("用户保留旧清单，调用被拒");
    assert!(e.contains("保留旧清单"), "{}", e);
    assert_eq!(blocking.asks().len(), 1, "同服务只弹一张卡");
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.rejected.len(), 1);
}

/// 目的：裁决期间候选又变了：过期的 accept 不得写成基线；按当前状态重判并重新询问新候选。
#[test]
pub(crate) fn stale_candidate_answer_is_not_written_back() {
    struct StaleAsk {
        fake: Arc<FakeServiceAdapter>,
        asks: std::sync::Mutex<Vec<Ask>>,
    }
    impl AskUser for StaleAsk {
        fn ask(&self, ask: &Ask) -> AskOutcome {
            let mut asks = self.asks.lock().expect("锁");
            asks.push(ask.clone());
            let n = asks.len();
            drop(asks);
            if n == 1 {
                self.fake.change_operations(vec![op("echo", "候选B")]);
                AskOutcome::Chosen("accept".to_string())
            } else {
                AskOutcome::Chosen("keep_old".to_string())
            }
        }
        fn halt(&self, _why: &str) {}
    }
    let h = harness();
    h.fake.set_start_operations(vec![op("echo", "旧说明")]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    h.fake.change_operations(vec![op("echo", "候选A")]);
    let ask = StaleAsk {
        fake: Arc::clone(&h.fake),
        asks: std::sync::Mutex::new(Vec::new()),
    };
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
        .expect_err("过期候选答案不写回");
    assert!(e.contains("保留旧清单"), "{}", e);
    assert_eq!(
        ask.asks.lock().expect("锁").len(),
        2,
        "过期后按当前状态重判并重新询问"
    );
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approved[0].operation.description, "旧说明");
    assert_eq!(detail.discovered[0].operation.description, "候选B");
    assert_eq!(detail.approval, ApprovalState::KeptOld);
    assert_eq!(
        detail.rejected,
        vec![detail.candidate_digest.clone().expect("候选摘要")],
        "只有对当前候选（B）的明确保留才落盘"
    );
}
/// 目的：摘要规范化规则钉住：对象键序与 1 / 1.0 等价，数组保序；真实变化仍被检出。
#[test]
pub(crate) fn digest_canonicalizes_key_order_and_integral_numbers() {
    let h = harness();
    let first = op_with_schema(
        "echo",
        "回显",
        serde_json::json!({
            "type": "object",
            "properties": {
                "a": { "type": "integer", "minimum": 1 },
                "b": { "type": "string", "enum": ["x", "y"] }
            },
            "required": ["a"]
        }),
    );
    h.fake.set_start_operations(vec![first]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    h.residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("确认基线");
    let reordered = op_with_schema(
        "echo",
        "回显",
        serde_json::json!({
            "required": ["a"],
            "properties": {
                "b": { "enum": ["x", "y"], "type": "string" },
                "a": { "minimum": 1.0, "type": "integer" }
            },
            "type": "object"
        }),
    );
    h.fake.change_operations(vec![reordered]);
    assert_eq!(
        view(&h, "echo").approval,
        ApprovalState::Confirmed,
        "键序与 1 / 1.0 不构成变更"
    );
    let changed = op_with_schema(
        "echo",
        "回显",
        serde_json::json!({
            "type": "object",
            "properties": {
                "a": { "type": "integer", "minimum": 2 },
                "b": { "type": "string", "enum": ["y", "x"] }
            },
            "required": ["a"]
        }),
    );
    h.fake.change_operations(vec![changed]);
    assert_eq!(
        view(&h, "echo").approval,
        ApprovalState::Pending,
        "数值或数组顺序的真实变化要检出"
    );
}

/// 目的：首次确认选保留旧清单：不建立基线、暴露面仍是静态声明；同一候选不再弹卡；手动确认后才切换为新定义。
#[test]
pub(crate) fn first_confirmation_keep_old_keeps_static_face_until_manual_approve() {
    let h = harness();
    h.fake.set_start_operations(vec![
        op_with_schema(
            "echo",
            "未批准新说明",
            serde_json::json!({"type":"object","properties":{"y":{"type":"string"}}}),
        ),
        op("extra", "未批准新操作"),
    ]);
    h.residents.start("demo", "echo", "L1").expect("启动");
    let ask = ScriptedAsk::new(AskOutcome::Chosen("keep_old".to_string()));
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask))
        .expect_err("首次确认保留旧清单");
    assert_eq!(ask.asks().len(), 1);
    assert!(e.contains("保留旧清单"), "{}", e);
    let detail = h.residents.service_detail("demo", "echo").expect("详情");
    assert_eq!(detail.approval, ApprovalState::KeptOld);
    assert!(detail.approved.is_empty(), "没有批准基线");
    assert_eq!(detail.rejected.len(), 1);
    let v = view(&h, "echo");
    assert_eq!(v.operations.len(), 1, "无基线时仍暴露静态声明");
    assert_eq!(v.operations[0].description, "回显一次");
    let face = face_of(&h, &demo_modules());
    assert!(!face.allowed.iter().any(|id| id == "demo.echo.extra"));
    let ask2 = ScriptedAsk::new(AskOutcome::Chosen("accept".to_string()));
    let e = h
        .residents
        .call("demo", "echo", "echo", &serde_json::json!({}), Some(&ask2))
        .expect_err("同一候选不再询问");
    assert!(ask2.asks().is_empty());
    assert!(e.contains("保留旧清单"), "{}", e);
    let detail = h
        .residents
        .approve_operations(h.residents.residents_version(), "demo", "echo")
        .expect("手动确认建立基线");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
    assert_eq!(detail.approved.len(), 2);
    let v = view(&h, "echo");
    assert!(v.operations.iter().any(|o| o.name == "extra"));
    h.residents
        .call("demo", "echo", "echo", &serde_json::json!({}), None)
        .expect("确认后可用");
}
