//! 目的：钉工具面同名冲突、越权拒绝与事件顺序。
//! 管：同名工具跨模块不再冲突、各自根运行、无模块外部工具拒绝、工具事件先于下轮、提及工具不误判、工具循环跑已声明工具、VM 层模块工具进 guest。
//! 不管：工具面发放细目（face.rs）与内置工具参数（run_loop.rs）。
//! 联动：src/units/business/tools/、session 工具面。

use super::super::builders::*;
use super::super::prelude::*;
use crate::units::business::session_model::api::SINGLE;
#[test]
pub(crate) fn same_named_tools_across_modules_are_no_longer_a_conflict() {
    let mut a = module_of("a");
    a.manifest
        .tools
        .insert("dump".to_string(), decl("python a/dump.py"));
    let mut b = module_of("b");
    b.manifest
        .tools
        .insert("dump".to_string(), decl("python b/dump.py"));
    let mut core = core_with(vec![a, b], gw(BTreeMap::new(), vec!["[]".into()]));
    // 跨模块同名工具不再冲突：信封里的 module 消歧（行为见 same_named_tools_in_two_modules_run_in_their_own_root）。
    let one_agent = SessionSpec {
        context_docs: None,
        worktree: true,
        name: "w".to_string(),
        kind: SINGLE.to_string(),
        agents: vec![AgentMeta {
            name: "组合".to_string(),
            transient: true,
            modules: vec!["a".to_string(), "b".to_string()],
            model: None,
            chara: String::new(),
        }],
        task: None,
        delegate: false,
        permission: None,
        sandbox: decl_of(crate::units::pure::exec_model::api::Side::Host, None),
        workspace: None,
        root: None,
    };
    assert!(
        core.create_work(one_agent).is_ok(),
        "同名工具同属一个 agent 也应能建"
    );
}

/// 目的：两个模块可以声明**同名**工具（信封里的 module 消歧）；每次调用跑在各自模块的目录里。
#[test]
pub(crate) fn same_named_tools_in_two_modules_run_in_their_own_root() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "ok".into(),
        ok: true,
    });
    let mut member = BTreeMap::new();
    member.insert(
        "组合".to_string(),
        vec![
            "{\"type\":\"tool\",\"module\":\"a\",\"name\":\"read_txt\",\"args\":{}}".to_string(),
            "{\"type\":\"tool\",\"module\":\"b\",\"name\":\"read_txt\",\"args\":{}}".to_string(),
            "{\"type\":\"say\",\"text\":\"两份都读完了\"}".to_string(),
        ],
    );
    let mut a = module_of("a");
    a.root = abs(&["mods", "a"]);
    a.manifest
        .tools
        .insert("read_txt".to_string(), decl("python tools/read_txt.py"));
    let mut b = module_of("b");
    b.root = abs(&["mods", "b"]);
    b.manifest
        .tools
        .insert("read_txt".to_string(), decl("python tools/read_txt.py"));
    let mut core = core_with_runner(
        vec![a, b],
        gw(member, vec!["[]".into()]),
        Arc::clone(&runner),
    );
    // 跨模块同名不再算冲突：照样能建工作。
    let sid = core
        .create_work(work("w", SINGLE, &["a", "b"]))
        .unwrap()
        .sid;
    // 模块工具清单**不在系统提示里**（随回合注入）：分组形态由
    // module_tool_params_are_declared_in_the_manifest_and_enforced_by_core 盯。
    let identity = core.single_identity(&sid).expect("身份块");
    assert!(
        !identity.contains("read_txt"),
        "系统提示里不许出现工具清单：{}",
        identity
    );
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "干活",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    // 信封写了 module → tool 行呈现成 模块.工具（用户一眼看出调的是谁的）。
    let tool_lines = tool_line_texts(&events);
    assert_eq!(
        tool_lines.len(),
        2,
        "两次调用 = 两条 tool 行：{:?}",
        tool_lines
    );
    assert!(tool_lines[0].contains("a.read_txt"), "{:?}", tool_lines);
    assert!(tool_lines[1].contains("b.read_txt"), "{:?}", tool_lines);
    assert!(
        tool_lines.iter().all(|l| l.contains("成功")),
        "{:?}",
        tool_lines
    );
    let calls = runner.calls.lock().expect("锁").clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].1, "python tools/read_txt.py");
    assert_eq!(
        calls[0].0,
        abs(&["mods", "a"]),
        "module=a 的 read_txt 跑在 a 的目录"
    );
    assert_eq!(calls[1].1, "python tools/read_txt.py");
    assert_eq!(
        calls[1].0,
        abs(&["mods", "b"]),
        "module=b 的同名工具跑在 b 的目录（不共用 a 的 cwd）"
    );
}

/// 目的：多模块 agent 下省略 module：核心不猜，如实报错并把可用的「模块.工具」列全。
#[test]
pub(crate) fn external_tool_without_module_is_refused_when_agent_has_many_modules() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "ok".into(),
        ok: true,
    });
    let mut member = BTreeMap::new();
    member.insert(
        "组合".to_string(),
        vec![
            "{\"type\":\"tool\",\"name\":\"read_txt\",\"args\":{}}".to_string(),
            "{\"type\":\"say\",\"text\":\"知道了\"}".to_string(),
        ],
    );
    let mut a = module_of("a");
    a.manifest
        .tools
        .insert("read_txt".to_string(), decl("python tools/read_txt.py"));
    let mut b = module_of("b");
    b.manifest
        .tools
        .insert("read_txt".to_string(), decl("python tools/read_txt.py"));
    let mut core = core_with_runner(
        vec![a, b],
        gw(member, vec!["[]".into()]),
        Arc::clone(&runner),
    );
    let sid = core
        .create_work(work("w", SINGLE, &["a", "b"]))
        .unwrap()
        .sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "干活",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    assert!(
        runner.calls.lock().expect("锁").is_empty(),
        "不猜模块，绝不落进程"
    );
    let h = core.single_history(&sid).unwrap();
    let feedback = h
        .iter()
        .find(|m| m.role == "user" && m.content.contains("[工具结果] read_txt"))
        .map(|m| m.content.clone())
        .unwrap_or_default();
    assert!(feedback.contains("在多个模块里同名"), "{}", feedback);
    // 失败也要落一条 tool 行（用户看得到这次调用没成）。
    let lines = tool_line_texts(&events);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("read_txt") && l.contains("失败")),
        "失败的调用同样要发 tool 行：{:?}",
        lines
    );
    assert!(
        feedback.contains("a.read_txt") && feedback.contains("b.read_txt"),
        "要把可用的 模块.工具 列全：{}",
        feedback
    );
    assert!(
        feedback.contains("shell") && feedback.contains("multi_node"),
        "系统工具也要列出：{}",
        feedback
    );
}

#[test]
pub(crate) fn tool_call_event_is_emitted_before_the_next_round() {
    // 短暂事件：工具跑完立刻发 tool_call（不落盘），供活动会话实时刷新。
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            TOOL_CALL.into(),
            "{\"type\":\"say\",\"text\":\"完成\"}".into(),
        ],
    );
    let mut mod_a = module_of("a");
    mod_a
        .manifest
        .tools
        .insert("scan".to_string(), decl("python tools/scan.py"));
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "ok".into(),
        ok: true,
    });
    let mut core = core_with_runner(vec![mod_a], gw(member, vec!["[]".into()]), runner);
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let mut seen: Vec<&str> = Vec::new();
    let mut status_fields_checked = false;
    {
        let mut emit = |e: SessionEvent| {
            if matches!(&e, SessionEvent::ToolCall(_)) {
                let j = e.to_json();
                assert_eq!(j["type"], "tool_call", "{j}");
                assert!(
                    j.get("severity").and_then(|v| v.as_str()).is_some(),
                    "实时 tool_call 必须带 severity，流式卡片才能和定稿同色：{j}"
                );
                assert!(
                    j.get("notes").is_some_and(|v| v.is_array()),
                    "实时 tool_call 必须带 notes：{j}"
                );
                status_fields_checked = true;
            }
            seen.push(match e {
                SessionEvent::ToolCall(_) => "tool_call",
                SessionEvent::Transcript(_) => "transcript",
                SessionEvent::Notice(_) => "notice",
                SessionEvent::Delta { .. } => "delta",
                _ => "other",
            });
        };
        let io = crate::units::business::agentloop::api::TurnIo {
            llm: Default::default(),
            ask: None,
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        core.turn
            .single_say(
                &sid,
                "跑一下",
                &io,
                &cancel,
                &mut emit,
                core.registry.as_ref(),
                core.probe.as_ref(),
            )
            .unwrap();
    }
    assert!(
        seen.contains(&"tool_call"),
        "工具调用要发短暂 tool_call 事件：{:?}",
        seen
    );
    assert!(status_fields_checked, "至少检查到一条 tool_call 的状态字段");
}

#[test]
pub(crate) fn tool_type_mention_in_plain_speech_is_not_misjudged() {
    // ① 合法 say 信封的正文里引用 {"type":"tool"}：正常发言，不是工具调用。
    let say = serde_json::json!({"type": "say", "text": "调用格式是 {\"type\":\"tool\"} 这样"})
        .to_string();
    let mut member = BTreeMap::new();
    member.insert("a".to_string(), vec![say]);
    let mut core = core_with(vec![module_of("a")], gw(member, vec!["[]".into()]));
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "怎么写",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    assert!(
        tool_views(&events).is_empty(),
        "不该有工具行：{:?}",
        transcript_rows(&events)
    );
    assert_eq!(
        transcript_rows(&events).iter().filter(|r| !r.2).count(),
        2,
        "用户行 + 一条发言"
    );

    // ② 普通正文（不以 { 开头）里提到它：仍按发言收录（降级），不误判。
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["写法示例：{\"type\":\"tool\"} 就是这样".to_string()],
    );
    let mut core = core_with(vec![module_of("a")], gw(member, vec!["[]".into()]));
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "再讲一次",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    assert!(
        tool_views(&events).is_empty(),
        "不以 JSON 为主体 → 不误判：{:?}",
        transcript_rows(&events)
    );
    assert!(
        transcript_rows(&events)
            .iter()
            .any(|r| r.1.contains("写法示例")),
        "{:?}",
        transcript_rows(&events)
    );
    // ③ 正文里引用一个**平衡**的完整对象：同样不误判（未闭合才判坏信封）。
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["格式是 {\"type\":\"tool\"}".to_string()],
    );
    let mut core = core_with(vec![module_of("a")], gw(member, vec!["[]".into()]));
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "再示范一次",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    assert!(
        tool_views(&events).is_empty(),
        "平衡对象不算坏信封：{:?}",
        transcript_rows(&events)
    );
    assert!(
        transcript_rows(&events)
            .iter()
            .any(|r| r.1.contains("格式是")),
        "{:?}",
        transcript_rows(&events)
    );
}

#[test]
pub(crate) fn tool_loop_runs_declared_tool() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "  3 | 命中行".into(),
        ok: true,
    });
    let mut m = member_with_tools(
        "m0",
        vec![
            TOOL_CALL.into(),
            "{\"type\":\"say\",\"text\":\"完成\"}".into(),
        ],
        Arc::clone(&runner),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    assert_eq!(exec.reports.get("m0").map(|s| s.as_str()), Some("完成"));
    let calls = runner.calls.lock().expect("锁");
    assert_eq!(calls.len(), 1, "声明过的工具应恰好执行一次");
    assert_eq!(
        calls[0].0,
        abs(&["mods", "root"]),
        "工具进程工作目录 = 模块工作区（真实路径）"
    );
    assert_eq!(calls[0].1, "python tools/scan.py", "命令来自模块清单");
    assert!(calls[0].2.contains("keyword"), "参数以 JSON 原样送达");
    let trace = exec.traces.get("m0").expect("工具调用应入册");
    assert_eq!(trace.len(), 1);
    assert_eq!(trace[0].name, "scan");
    assert_eq!(trace[0].module, "m0", "信封省略 module 时按唯一模块兜底");
    assert!(
        trace[0].ok && trace[0].args.contains("keyword"),
        "{:?}",
        trace[0]
    );
    assert!(
        exec.raws
            .get("m0")
            .is_some_and(|raws| raws.iter().any(|r| r.contains("\"type\":\"tool\""))),
        "原始输出要留档（重建上下文用；每条回复一份）"
    );
}

#[test]
pub(crate) fn module_tools_go_into_the_guest_on_vm_tier() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "不该走本机".into(),
        ok: true,
    });
    let mut m = member_with_tools(
        "m0",
        vec![
            TOOL_CALL.into(),
            "{\"type\":\"say\",\"text\":\"完成\"}".into(),
        ],
        Arc::clone(&runner),
    );
    let vm = Arc::new(crate::tests::doubles::RecordingVm::default());
    {
        let policies = crate::units::business::sandbox::api::SandboxPolicies::new(vec![
            crate::units::business::vm::api::vm_policy(
                crate::tests::root_dir(),
                Arc::new(crate::kernel::detail::HostProbeAdapter),
                vm.clone(),
                Arc::new(crate::units::business::vm::api::VmTools::default),
                None,
            ),
        ]);
        let decl = crate::units::business::sandbox::api::SandboxDecl {
            policy: crate::units::business::sandbox::api::VM_POLICY.to_string(),
            pins: Default::default(),
            params: serde_json::json!({"guest": "w"}),
            acknowledge: false,
        };
        let facts = crate::units::business::sandbox::api::SandboxFacts::host();
        let exec = policies
            .open(&crate::units::business::sandbox::api::OpenRequest {
                session: "s",
                lease: "w",
                decl: &decl,
                facts: &facts,
                runtime_path: None,
            })
            .expect("客机执行面能开起来");
        let tools = m.tools.as_mut().expect("这一席有工具环境");
        tools.exec = exec;
    }
    let prompts = test_prompts();
    let _ = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    assert!(
        runner.calls.lock().expect("锁").is_empty(),
        "虚拟机档不该在本机跑"
    );
    assert_eq!(vm.runs.lock().expect("锁").len(), 1, "模块命令要送进 guest");
}

#[test]
pub(crate) fn vm_filetools_use_the_fenced_guest_mini() {
    use crate::units::business::sandbox::api::{
        AccessPlan, ExecKind, ExecRequest, SandboxPolicies,
    };
    let vm = Arc::new(crate::tests::doubles::RecordingVm::default());
    let policies = SandboxPolicies::new(vec![crate::units::business::vm::api::vm_policy(
        crate::tests::root_dir(),
        Arc::new(crate::kernel::detail::HostProbeAdapter),
        vm.clone(),
        Arc::new(crate::units::business::vm::api::VmTools::default),
        None,
    )]);
    let decl = crate::units::business::sandbox::api::SandboxDecl {
        policy: crate::units::business::sandbox::api::VM_POLICY.to_string(),
        pins: Default::default(),
        params: serde_json::json!({"guest": "w"}),
        acknowledge: false,
    };
    let facts = crate::units::business::sandbox::api::SandboxFacts::host();
    let exec = policies
        .open(&crate::units::business::sandbox::api::OpenRequest {
            session: "s",
            lease: "w",
            decl: &decl,
            facts: &facts,
            runtime_path: None,
        })
        .expect("客机执行面能开起来");
    let cwd = std::path::PathBuf::from("guest-workspace");
    let access = AccessPlan::host(false);
    let fence = crate::kernel::api::fence::FencePlan {
        tag: "a".to_string(),
        lease: "w".to_string(),
        home: cwd.clone(),
        cwd: cwd.clone(),
        net: (false).into(),
        grants: Vec::new(),
    };
    let req = ExecRequest {
        kind: ExecKind::FileTools {
            id: "filetools_read",
            args_json: r#"{"path":"a.txt"}"#,
        },
        cwd: &cwd,
        access: &access,
        fence,
        timeout: std::time::Duration::from_secs(5),
        ask: None,
        cancel: None,
        budget: crate::units::pure::exec_model::api::ResultBudget::full(),
    };
    assert!(
        exec.precheck(&req).is_none(),
        "VM FileTools 应有受围 guest 入口"
    );
    let got = exec.run(&req);
    assert!(got.outcome.ok);
    let runs = vm.runs.lock().expect("锁");
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0],
        "fenced:solomni --filetools-tool-stdin filetools_read"
    );
}

/// 目的：本机围栏策略的机器能力跟运行中的授权事实走，不读启动时冻结的裸字段。
/// 约束：Windows 上授权关闭时文件系统 / 网络两项都必须报不满足；授权打开并预授完成后立即变为满足。
#[cfg(windows)]
#[test]
pub(crate) fn host_policy_machine_tracks_the_live_machine_authority() {
    use crate::kernel::api::fence::{FenceAuthority, FenceMode};
    let authority = Arc::new(FenceAuthority::new(false, false));
    let mode =
        Arc::new(FenceMode::new(true, true, true, true).with_authority(Arc::clone(&authority)));
    let tools: Arc<dyn crate::units::business::sandbox::api::Executor + Send + Sync> =
        crate::tests::doubles::test_executor();
    let policy = crate::units::business::sandbox::api::host_policy(tools, mode);

    let requirement = |id: &str| {
        policy
            .machine()
            .requirements
            .into_iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("机器能力里必须有 {id}"))
    };
    assert!(!requirement("fs").met, "未授权时文件系统围栏必须报不可用");
    assert!(!requirement("net").met, "未授权时网络围栏必须报不可用");

    authority.begin_prepare();
    authority.mark_ready();
    assert!(requirement("fs").met, "授权就绪后文件系统围栏必须变为可用");
    assert!(requirement("net").met, "授权就绪后网络围栏必须变为可用");
}

/// 目的：「本机围栏」策略声明的端口级回环能力跟本机事实同答案——落不下去就不声明（守门进程用同一处判据）。
#[test]
pub(crate) fn host_capabilities_track_the_live_relay_answer() {
    use crate::kernel::api::fence::local_relay_available;
    use crate::units::business::sandbox::api::{PolicyCapability, has};
    let capabilities = crate::units::business::sandbox::api::host_capabilities();
    for must in [
        PolicyCapability::Fenced,
        PolicyCapability::FsScope,
        PolicyCapability::FsDeny,
        PolicyCapability::NetOff,
        PolicyCapability::NetPublic,
        PolicyCapability::ProcessTree,
        PolicyCapability::EnvWhitelist,
    ] {
        assert!(
            has(&capabilities, must),
            "本机围栏恒有的能力不能漏：{must:?}"
        );
    }
    assert_eq!(
        has(&capabilities, PolicyCapability::NetLocalPorts),
        local_relay_available(),
        "能力面声明 net_local_ports 必须与守门进程「能不能落中继」同答案"
    );
}
