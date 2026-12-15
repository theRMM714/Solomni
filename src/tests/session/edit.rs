//! 目的：会话编辑：冻结、规则与名单写回。
//! 管：内容先定后冻名、与创建同规则、子会话写回 agent 名单、跨树模块重叠、profile 收窄。
//! 不管：创建与删除。
//! 联动：`tests::builders`；登记处见 docs/registry/。

use super::super::builders::*;
use super::super::prelude::*;
use crate::units::business::session_model::api::{MEETING, SINGLE, ServiceSpec};
use crate::units::business::transcript::api::Content;

#[test]
pub(crate) fn edit_session_writes_meta_appends_config_record_and_rebuilds() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut a = module_of("a");
    a.manifest
        .tools
        .insert("scan".to_string(), decl("python tools/scan.py"));
    let mut core = core_with_pkgs(
        vec![a, module_of("b")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(InMemorySysIo::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    assert!(
        !core.session_config(&sid).unwrap().started,
        "单 agent 会话在用户开口之前还没内容：名字仍改得动"
    );
    // 改：模块 a → b，模型指定 m，执行环境留在 guest 侧。网络随执行环境能力，改档要过策略校验。本机不提供 guest 侧时
    // 一律选不了，所以**先把它做成已存在的 guest 侧会话**——已在 guest 侧上的会话只校验它自己那几项。
    let guest = crate::tests::test_guest("edit-session-base");
    hist.force_sandbox(
        &sid,
        &TargetSpec {
            side: Side::Guest,
            guest: Some(guest.clone()),
            pins: BTreeMap::new(),
        },
    );
    core.edit_session(
        &sid,
        SessionEdit {
            agents: vec![ConfigAgent {
                name: "a".to_string(),
                modules: vec!["b".to_string()],
                model: "m".to_string(),
                chara: String::new(),
            }],
            sandbox: crate::units::business::sandbox::api::SandboxDecl {
                policy: "vm".to_string(),
                params: serde_json::json!({ "guest": guest.clone() }),
                pins: BTreeMap::new(),
                acknowledge: false,
            },
            permission: None,
            shared: Some(crate::units::pure::permission::api::SharedEdit {
                write: Some(crate::units::pure::permission::api::ScopeMode::Paths(vec![
                    "docs".to_string(),
                ])),
                ..Default::default()
            }),
        },
    )
    .unwrap();
    let cfg = core.session_config(&sid).unwrap();
    assert_eq!(cfg.agents[0].modules, vec!["b".to_string()]);
    assert_eq!(cfg.sandbox.policy, "vm");
    assert_eq!(
        cfg.permission.shared.write,
        crate::units::pure::permission::api::ScopeMode::Paths(vec!["docs".to_string()])
    );
    let (meta, events) = hist.load(&sid).unwrap();
    assert_eq!(
        meta.agents[0].modules,
        vec!["b".to_string()],
        "meta.yaml 是名单的唯一真相"
    );
    assert_eq!(meta.facts.side, Side::Guest);
    assert_eq!(
        crate::units::business::workspace::api::edit_of(&meta.workspace.params)
            .expect("共享区参数应能读回")
            .write,
        Some(crate::units::pure::permission::api::ScopeMode::Paths(vec![
            "docs".to_string()
        ])),
        "会话级共享区归属写回 meta"
    );
    assert_eq!(
        meta.facts.guest.as_deref(),
        Some(guest.as_str()),
        "虚拟根随提交写回"
    );
    let config = events
        .facts("config")
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("每次提交编辑追加一条旁路配置记录：{:?}", events));
    assert!(
        config.get("permission").is_some(),
        "配置记录要带权限层：{}",
        config
    );
    assert!(
        config
            .get("permission_effective")
            .and_then(|p| p.get("profile"))
            .is_some(),
        "配置记录要带生效档位：{}",
        config
    );
    // 内存里的会话按旧配置装过：丢掉后下次访问按新配置从转录重建（内容不丢）。
    assert!(!core.session_exists(&sid));
    // 下一次访问按新配置从转录重建（单 agent 会话还没轮到用户：它只提醒，不硬发请求）。
    with_turn_io(|io, cancel, emit| {
        core.turn.continue_flow(
            &sid,
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    assert!(core.session_exists(&sid), "访问会话即按新配置重建");
    // 重建后：身份块照样现渲染（不在对话里），对话里的内容也还在。
    let identity = core.single_identity(&sid).expect("重建后身份块");
    assert!(!identity.is_empty(), "重建后身份块还在");
    let _ = core.single_history(&sid).unwrap();
}

#[test]
pub(crate) fn edit_session_freezes_names_only_after_content() {
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "raw",
        SINGLE,
        vec![agent_meta("a", &["a"], None)],
        TargetSpec::default(),
    );
    let mut core = core_with_pkgs(
        vec![module_of("a"), module_of("b")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(InMemorySysIo::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    // 没内容：名字与模块都能换。
    core.edit_session("raw", edit_of(vec![("新名", &["b"], "")]))
        .unwrap();
    assert_eq!(core.session_config("raw").unwrap().agents[0].name, "新名");
    // 有内容之后：名字冻结，模块与模型照旧可改。
    hist.append(
        "raw",
        &Content::of_events(&[
            serde_json::json!({"type":"transcript","lines":[{"id":0,"line":"[用户] 你好"}]}),
        ]),
    )
    .unwrap();
    let err = core
        .edit_session("raw", edit_of(vec![("再改", &["b"], "")]))
        .unwrap_err();
    assert!(err.contains("冻结"), "{}", err);
    core.edit_session("raw", edit_of(vec![("新名", &["a"], "m")]))
        .unwrap();
    assert_eq!(
        core.session_config("raw").unwrap().agents[0].modules,
        vec!["a".to_string()]
    );
}

#[test]
pub(crate) fn edit_session_enforces_the_same_rules_as_creation() {
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "w",
        SINGLE,
        vec![agent_meta("a", &["a"], None)],
        TargetSpec::default(),
    );
    seed_session(
        &hist,
        "c",
        MEETING,
        vec![agent_meta("a", &["a"], None), agent_meta("b", &["b"], None)],
        TargetSpec::default(),
    );
    let mut core = core_with_pkgs(
        vec![module_of("a"), module_of("b")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(InMemorySysIo::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    let e = core
        .edit_session("w", edit_of(vec![("a", &["没有这个模块"], "")]))
        .unwrap_err();
    assert!(e.contains("无此模块"), "{}", e);
    core.edit_session("c", edit_of(vec![("x", &["a"], ""), ("y", &["a"], "")]))
        .expect("同一模块可被多个 agent 共用");
    let shared = core.session_config("c").unwrap();
    assert!(
        shared
            .agents
            .iter()
            .all(|a| a.modules == vec!["a".to_string()])
    );
    let mut bad_tier = edit_of(vec![("x", &["a"], "")]);
    bad_tier.sandbox = crate::units::business::sandbox::api::SandboxDecl::of("docker");
    assert!(
        core.edit_session("c", bad_tier)
            .unwrap_err()
            .contains("没有这个执行环境策略")
    );
    let mut two_agents = edit_of(vec![("x", &["a"], ""), ("y", &["b"], "")]);
    two_agents.sandbox = crate::units::business::sandbox::api::SandboxDecl::host();
    assert!(
        core.edit_session("w", two_agents)
            .unwrap_err()
            .contains("只接受一个 agent")
    );

    // 虚拟机档选型不成立（同一能力多版本未定版）：编辑与「开始」同一把尺子，如实拒绝。
    let hist2 = Arc::new(InMemoryHistory::new());
    // 已经在虚拟机档上的会话（"留在 vm 档"这一路：只校验它自己那几项，不拿"本机能不能提供 vm 档"拦它）。
    // 虚拟根给一个真实在场的那一格：留在 vm 档时仍然要校验它自描述得对不对。
    let vm_guest = crate::tests::test_guest("edit-rules-vm");
    seed_session(
        &hist2,
        "c",
        MEETING,
        vec![agent_meta("x", &["a"], None)],
        TargetSpec {
            side: Side::Guest,
            guest: Some(vm_guest.clone()),
            ..TargetSpec::default()
        },
    );
    let mut core2 = core_with_pkgs(
        vec![module_with_runtimes("a", &["python"])],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist2),
        Arc::new(InMemorySysIo::new()),
        Arc::new(InMemoryPackages::with(&[
            "id: python\nversion: 3.12.4\nprefix: opt/rt/py312",
            "id: python\nversion: 3.11.9\nprefix: opt/rt/py311",
        ])),
    );
    // 伪造 meta 的装配：工作区没走过创建，得先补一条记录（策略是会话引用的那条）。
    reopen_workspace(
        &core2,
        "c",
        crate::units::business::workbench::api::VERSIONED_POLICY,
    );
    let mut vm_edit = edit_of(vec![("x", &["a"], "")]);
    vm_edit.sandbox = crate::units::business::sandbox::api::SandboxDecl {
        policy: "vm".to_string(),
        params: serde_json::json!({ "guest": vm_guest.clone() }),
        pins: BTreeMap::new(),
        acknowledge: false,
    };
    let e = core2.edit_session("c", vm_edit.clone()).unwrap_err();
    assert!(e.contains("多个版本"), "{}", e);
    // 定版之后可以提交（缺包不拦：那只是该模块工具不可用）。
    vm_edit.sandbox.pins = BTreeMap::from([("python".to_string(), "3.12.4".to_string())]);
    core2.edit_session("c", vm_edit).unwrap();
    assert_eq!(
        core2
            .session_config("c")
            .unwrap()
            .sandbox
            .pins
            .get("python")
            .map(String::as_str),
        Some("3.12.4")
    );
}

#[test]
pub(crate) fn deleting_a_session_releases_its_fence_lease() {
    use crate::tests::doubles::{InMemorySysIo, RecordingFence};
    let hist = Arc::new(InMemoryHistory::new());
    let fence = Arc::new(RecordingFence::new());
    seed_session(
        &hist,
        "w",
        SINGLE,
        vec![agent_meta("甲", &["a"], None)],
        TargetSpec::default(),
    );
    let gateway: Arc<dyn ChatGateway + Send + Sync> =
        Arc::new(gw(BTreeMap::new(), vec!["[]".into()]));
    let llm = test_llm(
        Arc::clone(&gateway),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
    );
    let work = test_workspace(Arc::new(InMemoryWorkspace::new()));
    let mut core = Core::new(
        crate::tests::root_dir(),
        registry_service(InMemorySettings::new(), Arc::clone(&llm)),
        test_history_of(Arc::clone(&hist)),
        work.layout.clone(),
        work.versions.clone(),
        test_vm(),
        test_policies(),
        test_bench_policies_with(work.versions.clone()),
        test_context(),
        test_packages(Arc::new(InMemoryPackages::empty())),
        test_provision(),
        test_modules(Arc::new(VecSource(vec![module_of("a")]))),
        Arc::new(crate::units::business::maintenance::builds::api::NoBuilds),
        llm,
        test_tools_svc_with(
            Arc::new(SilentRunner),
            Arc::new(InMemorySysIo::new()),
            Arc::clone(&fence) as Arc<dyn crate::kernel::ports::FenceHost + Send + Sync>,
        ),
        test_prompt(),
        test_tools_svc(),
        Arc::new(crate::kernel::ports::NoopLog),
        crate::tests::doubles::test_host_probe(),
        Arc::new(crate::units::business::residents::api::NoResidents),
        Arc::new(crate::units::business::catalog::secrets::api::NoSecrets),
        crate::tests::doubles::test_decls(),
    );
    assert!(
        core.lifecycle.history_delete(&mut core.turn, "w").unwrap(),
        "会话目录该被删掉"
    );
    // 撤权在删完目录后于后台执行：等它落地再断言，别把异步当成没做。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline
        && !fence
            .lease_releases
            .lock()
            .expect("锁")
            .iter()
            .any(|l| l == "w")
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        fence
            .lease_releases
            .lock()
            .expect("锁")
            .iter()
            .any(|l| l == "w"),
        "删除会话要按会话租约撤销围栏授权（调用结束不释放，生命周期归会话）"
    );
}

/// 目的：切网络档位只换出站许可与令牌，不动租约、SID 和已授落点——不撤围栏。
/// 约束：丢掉常驻会话是刻意的（下次调用按新档取令牌），但 release_by_lease 必须是 0 次。
#[test]
pub(crate) fn switching_the_network_profile_keeps_the_fence_lease() {
    use crate::tests::doubles::{InMemorySysIo, RecordingFence};
    use crate::units::pure::permission::api::ProfileId;
    let hist = Arc::new(InMemoryHistory::new());
    let fence = Arc::new(RecordingFence::new());
    let gateway: Arc<dyn ChatGateway + Send + Sync> =
        Arc::new(gw(BTreeMap::new(), vec!["[]".into()]));
    let llm = test_llm(
        Arc::clone(&gateway),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
    );
    let work = test_workspace(Arc::new(InMemoryWorkspace::new()));
    let toolexec: Arc<dyn crate::units::business::tools::api::ToolExec + Send + Sync> =
        test_tools_svc_with(
            Arc::new(SilentRunner),
            Arc::new(InMemorySysIo::new()),
            Arc::clone(&fence) as Arc<dyn crate::kernel::ports::FenceHost + Send + Sync>,
        );
    let mut core = Core::new(
        crate::tests::root_dir(),
        registry_service(InMemorySettings::new(), Arc::clone(&llm)),
        test_history_of(Arc::clone(&hist)),
        work.layout.clone(),
        work.versions.clone(),
        test_vm(),
        test_policies_with(Arc::clone(&toolexec)),
        test_bench_policies_with(work.versions.clone()),
        test_context(),
        test_packages(Arc::new(InMemoryPackages::empty())),
        test_provision(),
        test_modules(Arc::new(VecSource(vec![module_of("a")]))),
        Arc::new(crate::units::business::maintenance::builds::api::NoBuilds),
        llm,
        toolexec,
        test_prompt(),
        test_tools_svc(),
        Arc::new(crate::kernel::ports::NoopLog),
        crate::tests::doubles::test_host_probe(),
        Arc::new(crate::units::business::residents::api::NoResidents),
        Arc::new(crate::units::business::catalog::secrets::api::NoSecrets),
        crate::tests::doubles::test_decls(),
    );
    let mut spec = execute_work("w", &["a"], "需求");
    spec.permission = Some(ProfileId::Online);
    let sid = core.create_work(spec).unwrap().sid;
    core.set_permission_profile(&sid, ProfileId::Offline)
        .expect("切网络档位");
    assert_eq!(
        core.session_config(&sid).unwrap().permission.profile,
        ProfileId::Offline
    );
    assert!(
        fence.lease_releases.lock().expect("锁").is_empty(),
        "网络档位只改出站许可：撤租约会把整棵树的 ACL 重写一遍"
    );
}

/// 目的：运行中开关机器级授权即时生效：开→授权为真并置 ready，关→授权为假并丢掉在世会话。
/// 约束：关授权不撤已授 ACL（release 次数 0），也不要求整体重启。
#[cfg(windows)]
#[test]
pub(crate) fn toggling_machine_authorization_takes_effect_without_restart() {
    use crate::tests::doubles::{InMemorySysIo, RecordingFence};
    let fence = Arc::new(RecordingFence::new());
    let hist = Arc::new(InMemoryHistory::new());
    let gateway: Arc<dyn ChatGateway + Send + Sync> =
        Arc::new(gw(BTreeMap::new(), vec!["[]".into()]));
    let llm = test_llm(
        Arc::clone(&gateway),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
    );
    let work = test_workspace(Arc::new(InMemoryWorkspace::new()));
    let toolexec: Arc<dyn crate::units::business::tools::api::ToolExec + Send + Sync> =
        test_tools_svc_with(
            Arc::new(SilentRunner),
            Arc::new(InMemorySysIo::new()),
            Arc::clone(&fence) as Arc<dyn crate::kernel::ports::FenceHost + Send + Sync>,
        );
    let authority = Arc::new(crate::kernel::api::fence::FenceAuthority::new(false, false));
    let mut core = Core::new(
        crate::tests::root_dir(),
        registry_service(InMemorySettings::new(), Arc::clone(&llm)),
        test_history_of(Arc::clone(&hist)),
        work.layout.clone(),
        work.versions.clone(),
        test_vm(),
        test_policies_with(Arc::clone(&toolexec)),
        test_bench_policies_with(work.versions.clone()),
        test_context(),
        test_packages(Arc::new(InMemoryPackages::empty())),
        test_provision(),
        test_modules(Arc::new(VecSource(vec![module_of("a")]))),
        Arc::new(crate::units::business::maintenance::builds::api::NoBuilds),
        llm,
        toolexec,
        test_prompt(),
        test_tools_svc(),
        Arc::new(crate::kernel::ports::NoopLog),
        crate::tests::doubles::test_host_probe(),
        Arc::new(crate::units::business::residents::api::NoResidents),
        Arc::new(crate::units::business::catalog::secrets::api::NoSecrets),
        crate::tests::doubles::test_decls(),
    )
    .with_fence_authority(Arc::clone(&authority), None);
    let sid = core
        .create_work(execute_work("w", &["a"], "需求"))
        .unwrap()
        .sid;

    let mut app = core.registry().app_settings();
    app.sandbox.machine.windows.write_acl = true;
    core.set_app_settings(app).expect("打开机器授权");
    assert!(authority.authorized(), "开授权要立即生效");
    assert_eq!(authority.phase_label(), "ready", "无预授端口时直接就绪");
    assert!(core.session_config(&sid).is_ok(), "开授权不丢在世会话");

    // 有会话正在生成时不许切授权：旧任务不能在半旧的授权事实下继续跑。
    core.turn.mark_running(sid.clone());
    let mut app = core.registry().app_settings();
    app.sandbox.machine.windows.write_acl = false;
    let err = core.set_app_settings(app).expect_err("生成中要拒绝");
    assert!(err.contains("正在生成"), "错误要说清原因：{err}");
    assert!(authority.authorized(), "拒绝时授权不能半途改掉");
    assert!(core.session_config(&sid).is_ok(), "拒绝时不能丢会话");
    core.turn.unmark_running(&sid);

    let mut app = core.registry().app_settings();
    app.sandbox.machine.windows.write_acl = false;
    core.set_app_settings(app).expect("关闭机器授权");
    assert!(!authority.authorized(), "关授权要立即生效");
    assert_eq!(authority.phase_label(), "off");
    assert!(
        !core.turn.sessions_iter().any(|(s, _)| s.as_str() == sid),
        "关授权要丢掉在世会话"
    );
    assert!(
        fence.lease_releases.lock().expect("锁").is_empty(),
        "关授权只丢会话，不撤已授 ACL"
    );
}

#[test]
pub(crate) fn session_meta_exec_section_roundtrips_and_defaults_to_host() {
    let (sandbox, facts) = sandbox_of(&TargetSpec {
        side: Side::Guest,
        guest: Some(crate::tests::test_guest("rt-guest")),
        pins: BTreeMap::from([("python".to_string(), "3.12.4".to_string())]),
    });
    let meta = SessionMeta {
        context_docs: vec!["AGENTS.md".to_string()],
        usage_totals: Default::default(),
        context_freshness: false,
        freshness_keep_percent: 80,
        name: "w".to_string(),
        spec: ServiceSpec::plain(SINGLE, "单机", "solo"),
        delegate: false,
        modules: vec!["a".to_string()],
        task: None,
        ts: 1,
        agents: Vec::new(),
        sandbox,
        facts,
        permission: Default::default(),
        access: crate::units::business::sandbox::api::AccessPlan::vm(false),
        parent: None,
        node: None,
        delegation: None,
        thinking: None,
        run: RunState::Active,
        worktree: true,
        workspace: versioned_workspace(),
    };
    let text = yaml_serde::to_string(&meta).expect("序列化");
    let back: SessionMeta = yaml_serde::from_str(&text).expect("反序列化");
    assert_eq!(back.facts.side, Side::Guest);
    assert_eq!(back.facts.guest.as_deref(), Some("rt-guest"));
    assert_eq!(
        back.sandbox.pins.get("python").map(String::as_str),
        Some("3.12.4")
    );
    assert_eq!(back.run, RunState::Active, "缺省运行态 = 正常运行");
    assert_eq!(
        back.context_docs,
        vec!["AGENTS.md".to_string()],
        "约定文档名单是落盘事实：写进去要原样读回来"
    );
    // 运行态是**持久事实**：停止 / 关闭写进 meta 后重启照样成立。
    let stopped = SessionMeta {
        context_docs: Vec::new(),
        usage_totals: Default::default(),
        context_freshness: false,
        freshness_keep_percent: 80,
        thinking: None,
        run: RunState::Stopped,
        worktree: true,
        workspace: versioned_workspace(),
        ..meta.clone()
    };
    let stopped_text = yaml_serde::to_string(&stopped).expect("序列化");
    let back: SessionMeta = yaml_serde::from_str(&stopped_text).expect("反序列化");
    assert_eq!(back.run, RunState::Stopped);
    // 空名单不落盘（省略）；读回来仍是空 = 这条会话不注入任何约定文档。
    assert!(
        !stopped_text.contains("context_docs"),
        "空名单不写进 meta：{}",
        stopped_text
    );
    assert!(back.context_docs.is_empty(), "省略 = 不注入");
    // 执行环境是创建时的必选项：缺 sandbox 的 meta 必须拒绝，不能静默落成某个默认档。
    let why = yaml_serde::from_str::<SessionMeta>(
        "name: w\nspec:\n  kind: single\nmodules: [a]\nts: 1\n",
    )
    .expect_err("缺 sandbox 的 meta 必须拒绝");
    assert!(why.to_string().contains("missing field `sandbox`"), "{why}");
}
/// 目的：向导与会话配置把「没有参数」发成空对象，本机策略不能因此拒绝（params: {} 与 null 同义）。
/// 约束：真给了参数仍要拦——本机档不认任何参数。
#[test]
pub(crate) fn host_policy_takes_an_empty_params_object_as_no_params() {
    use crate::units::business::sandbox::api::SandboxDecl;
    let policies = test_policies();
    let empty = SandboxDecl {
        policy: "host".to_string(),
        params: serde_json::json!({}),
        pins: BTreeMap::new(),
        acknowledge: false,
    };
    policies.check(&empty).expect("空对象等于没有参数");
    let filled = SandboxDecl {
        policy: "host".to_string(),
        params: serde_json::json!({ "guest": "debian-13" }),
        pins: BTreeMap::new(),
        acknowledge: false,
    };
    assert!(policies.check(&filled).unwrap_err().contains("没有参数"));
}

/// 目的：改配不能跨围栏档：先要显式确认风险，确认了也过不去——版本化的共享区在无沙箱下没人守。
/// 约束：工作台创建后不变，而「无沙箱 ⇔ 不版本控制」是成对的，所以无沙箱只能在建会话时选。
#[test]
pub(crate) fn edit_to_unfenced_requires_acknowledgement_and_a_plain_bench() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_pkgs(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(InMemorySysIo::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    // 缺省工作台是带围栏的 versioned：它靠围栏把共享区挡在可达范围之外。
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let mut edit = edit_of(vec![("a", &["a"], "")]);
    edit.sandbox = crate::units::business::sandbox::api::SandboxDecl {
        policy: "none".to_string(),
        params: serde_json::Value::Null,
        pins: BTreeMap::new(),
        acknowledge: false,
    };
    let why = core.edit_session(&sid, edit.clone()).unwrap_err();
    assert!(why.contains("无沙箱需要显式确认风险"), "{}", why);
    edit.sandbox.acknowledge = true;
    let why = core.edit_session(&sid, edit).unwrap_err();
    assert!(why.contains("没有文件围栏"), "{}", why);
    assert!(
        core.session_config(&sid).unwrap().sandbox.policy != "none",
        "改配不能把带围栏的会话换成无沙箱"
    );
}
