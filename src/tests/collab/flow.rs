//! 目的：端到端钉协作五阶段：整理派发、代拟确认、执行与验收、工具模块。
//! 管：五阶段演示、代拟名单、名册回写重建、讨论逐片外送、工具模块执行、核心操作必须 tool_call、正文 JSON 如实报错。
//! 不管：单元级讨论/审查细目（discussion.rs、review.rs）。
//! 联动：src/units/business/collab/、runtime 创建/继续、tests/doubles。

use super::super::builders::*;
use super::super::prelude::*;
#[test]
pub(crate) fn core_collab_demo_runs_full_five_stages() {
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "{\"type\":\"say\",\"text\":\"我先说\"}".to_string(),
            "{\"type\":\"agree\",\"text\":\"同意方案\"}".to_string(),
        ],
    );
    member.insert(
        "b".to_string(),
        vec![
            "{\"type\":\"say\",\"text\":\"我也说一句\"}".to_string(),
            "{\"type\":\"agree\",\"text\":\"同意方案\"}".to_string(),
        ],
    );
    let mut core = core_with(
        vec![module_of("a"), module_of("b")],
        gw(
            member,
            vec![
                // 讨论段收敛后，核心先写一份总结——它就是执行段的需求。
                "结论：由 a 按需求把事做完。".to_string(),
                "{\"type\":\"tool\",\"name\":\"plan\",\"args\":{\"plan\":\"方案：A 做 X\",\"nodes\":[{\"id\":\"n1\",\"title\":\"做 X\",\"objective\":\"把 X 做完\",\"assignee\":\"a\",\"deps\":[]}]}}".to_string(),
                "{\"type\":\"tool\",\"name\":\"verdict\",\"args\":{\"clear\":true,\"why\":\"照他说的开工\"}}".to_string(),
                "{\"type\":\"tool\",\"name\":\"node_verdict\",\"args\":{\"verdicts\":[{\"node\":\"n1-1\",\"ok\":true,\"note\":\"够用\"}]}}".to_string(),
                "{\"type\":\"tool\",\"name\":\"checklist\",\"args\":{\"items\":[{\"item\":\"做 X\",\"status\":\"pass\",\"evidence\":\"已做\"}]}}".to_string(),
            ],
        ),
    );
    let sid = core
        .create_work(collab_work("w", &["a", "b"], false, "做个东西"))
        .unwrap()
        .sid;
    assert!(matches!(
        core.turn.collab_pending(&sid),
        Ok(Some(Pending::ConfirmBegin))
    ));
    let events = answer_card(&mut core, &sid, OPT_BEGIN, "").unwrap();
    // 整理完停在**审查关卡**：点「同意」才继续（P4b 起协作的必经一步）。
    let events = {
        let mut e = events;
        e.extend(answer_card(&mut core, &sid, OPT_PLAN_SAY, "同意开工").unwrap());
        e
    };
    assert!(
        events
            .iter()
            .any(|e| matches!(CollabEvent::of(e), Some(CollabEvent::Plan(_))))
    );
    assert!(events.iter().any(|e| matches!(
        CollabEvent::of(e),
        Some(CollabEvent::Delivery { ok: true, .. })
    )));
    // 同一份 agent 会话跨段复用：讨论段坐讨论席，进执行段后落盘的席必须换成执行席，
    // 且在世会话的工具面也得跟着换——节点回合按会话现坐的席现拼面。
    let child = format!("{}--a", sid);
    let (meta, _) = core
        .history_handle()
        .load(&child)
        .expect("agent 会话的声明已落盘");
    assert_eq!(meta.spec.loop_id, "execute", "执行段子会话的段");
    assert_eq!(meta.spec.role, "executor", "执行段子会话的角色");
    // 只改落盘声明不够：活体会话若仍坐讨论席，节点回合就拿不到写面与发布面，
    // 模型一个字节也写不下去（"每次想调用 write，实际发出的仍是 read"）。
    let live = core
        .turn
        .sessions_iter()
        .find(|(id, _)| id.as_str() == child)
        .map(|(_, s)| s)
        .expect("成员会话仍在世");
    let crate::units::business::turn_state::api::Session::Single(agent) = live else {
        panic!("成员会话应是单 agent 会话");
    };
    let face = &agent.tools.as_ref().expect("成员会话有工具环境").face;
    assert_eq!(face.role, "executor", "在世会话的角色");
    assert!(
        face.allowed.iter().any(|t| t == "work_commit"),
        "执行席该拿到发布面：{:?}",
        face.allowed
    );
    assert!(
        face.allowed.iter().any(|t| t == "submit_report"),
        "执行席该拿到回报工具：{:?}",
        face.allowed
    );
    assert!(face.with_modules, "执行席该能用自己的模块工具");
    // 两面分家的判据：这一席坐在执行席，声明面里却仍带着讨论席的机制动作——
    // 请求体的工具声明数组读声明面，随席变就会让整段历史的前缀重付（见 PR #198 的实测）。
    assert!(
        face.declared.iter().any(|t| t == "say"),
        "声明面要含别席（讨论席）的机制动作：{:?}",
        face.declared
    );
    assert!(
        !face.allowed.iter().any(|t| t == "say"),
        "执行席的放行面不该有讨论动词：{:?}",
        face.allowed
    );
    assert!(
        face.allowed
            .iter()
            .all(|t| face.declared.iter().any(|d| d == t)),
        "放行面必须恒为声明面的子集：allowed={:?} declared={:?}",
        face.allowed,
        face.declared
    );
    // 终结会话已被中心回收（再查询挂起状态应报无此会话）。
    assert!(core.turn.collab_pending(&sid).is_err());
}

#[test]
pub(crate) fn core_collab_delegated_slate_flow() {
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "{\"type\":\"say\",\"text\":\"我先说\"}".to_string(),
            "{\"type\":\"agree\",\"text\":\"同意\"}".to_string(),
        ],
    );
    member.insert(
        "b".to_string(),
        vec![
            "{\"type\":\"say\",\"text\":\"我也说一句\"}".to_string(),
            "{\"type\":\"agree\",\"text\":\"同意\"}".to_string(),
        ],
    );
    let mut core = core_with(vec![module_of("a"), module_of("b")], gw(member, vec![
        // 代拟（组装两个 agent：讨论席至少要两个）→ 整理 → 验收。
        "{\"type\":\"tool\",\"name\":\"slate\",\"args\":{\"picks\":[{\"name\":\"a\",\"modules\":[\"a\"],\"model\":\"m\",\"why\":\"对口\"},{\"name\":\"b\",\"modules\":[\"b\"],\"model\":\"m\",\"why\":\"搭把手\"}]}}".to_string(),
        // 讨论段收敛后，核心先写一份总结——它就是执行段的需求。
        "结论：由 a 按需求把事做完。".to_string(),
        "{\"type\":\"tool\",\"name\":\"plan\",\"args\":{\"plan\":\"方案：A 做 X\",\"nodes\":[{\"id\":\"n1\",\"title\":\"做 X\",\"objective\":\"把 X 做完\",\"assignee\":\"a\",\"deps\":[]}]}}".to_string(),
        "{\"type\":\"tool\",\"name\":\"verdict\",\"args\":{\"clear\":true,\"why\":\"照他说的开工\"}}".to_string(),
        "{\"type\":\"tool\",\"name\":\"node_verdict\",\"args\":{\"verdicts\":[{\"node\":\"n1-1\",\"ok\":true,\"note\":\"够用\"}]}}".to_string(),
        "{\"type\":\"tool\",\"name\":\"checklist\",\"args\":{\"items\":[{\"item\":\"做 X\",\"status\":\"pass\"}]}}".to_string(),
    ]));
    let opened = core
        .create_work(collab_work("w", &[], true, "做个东西"))
        .unwrap();
    let sid = opened.sid;
    let ev = opened.facts;
    assert!(matches!(
        core.turn.collab_pending(&sid),
        Ok(Some(Pending::ConfirmSlate))
    ));
    assert!(ev.iter().any(
        |e| matches!(e, SessionEvent::Transcript(l) if l.iter().any(|x| x.speaker == "代拟"))
    ));
    let _ = answer_card(&mut core, &sid, OPT_SLATE_CONFIRM, "").unwrap();
    assert!(matches!(
        core.turn.collab_pending(&sid),
        Ok(Some(Pending::ConfirmBegin))
    ));
    let events = answer_card(&mut core, &sid, OPT_BEGIN, "").unwrap();
    // 整理完停在**审查关卡**：点「同意」才继续（P4b 起协作的必经一步）。
    let events = {
        let mut e = events;
        e.extend(answer_card(&mut core, &sid, OPT_PLAN_SAY, "同意开工").unwrap());
        e
    };
    assert!(events.iter().any(|e| matches!(
        CollabEvent::of(e),
        Some(CollabEvent::Delivery { ok: true, .. })
    )));
}

#[test]
pub(crate) fn core_collab_slate_rejects_invalid_picks() {
    // 不存在的模块 / 不存在的模型 / 不在登记处的复用项：整条拒收，合法的留下。
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec![
        "{\"type\":\"tool\",\"name\":\"slate\",\"args\":{\"picks\":[{\"name\":\"鬼\",\"modules\":[\"ghost\"],\"model\":\"m\",\"why\":\"模块不存在\"},{\"agent\":\"幽灵\",\"why\":\"不在登记处\"},{\"name\":\"甲\",\"modules\":[\"a\"],\"model\":\"nope\",\"why\":\"模型不存在\"},{\"name\":\"乙\",\"modules\":[\"a\"],\"model\":\"m\",\"why\":\"对口\"}]}}".to_string(),
        "{\"type\":\"say\",\"text\":\"方案\"}".to_string(),
        "{\"type\":\"tool\",\"name\":\"checklist\",\"args\":{\"items\":[{\"item\":\"x\",\"status\":\"pass\"}]}}".to_string(),
    ]));
    let ev = core
        .create_work(collab_work("w", &[], true, "任务"))
        .unwrap()
        .facts;
    for want in ["ghost 不存在", "幽灵 不在登记处", "nope 不存在"] {
        assert!(shown_contains(&ev, want), "应如实拒收：{}", want);
    }
    assert!(ev.iter().any(|e| matches!(e, SessionEvent::Transcript(l) if l.iter().any(|x| x.line.contains("乙〈a〉→ m")))));
}

#[test]
pub(crate) fn collab_delegated_roster_written_back_and_rebuilt_from_meta() {
    // 发言席是 agent：脚本按 agent 名 "调研员" 回放（不再按模块 id）。
    let mut member = BTreeMap::new();
    member.insert(
        "调研员".to_string(),
        vec![
            "{\"type\":\"say\",\"text\":\"我先说\"}".to_string(),
            "{\"type\":\"agree\",\"text\":\"同意\"}".to_string(),
        ],
    );
    member.insert(
        "复核员".to_string(),
        vec![
            "{\"type\":\"say\",\"text\":\"我也说一句\"}".to_string(),
            "{\"type\":\"agree\",\"text\":\"同意\"}".to_string(),
        ],
    );
    let mut core = core_with(vec![module_of("a")], gw(member, vec![
        "{\"type\":\"tool\",\"name\":\"slate\",\"args\":{\"picks\":[{\"name\":\"调研员\",\"modules\":[\"a\"],\"model\":\"m\",\"why\":\"对口\"},{\"name\":\"复核员\",\"modules\":[\"a\"],\"model\":\"m\",\"why\":\"复核\"}]}}".to_string(),
        // 讨论段收敛后，核心先写一份总结——它就是执行段的需求。
        "结论：由 a 按需求把事做完。".to_string(),
        // 负责人必须是**名单里真实存在的参与者**（代拟出来的叫"调研员"）——否则链的自洽门禁会如实挡下。
        "{\"type\":\"tool\",\"name\":\"plan\",\"args\":{\"plan\":\"方案：A 做 X\",\"nodes\":[{\"id\":\"n1\",\"title\":\"做 X\",\"objective\":\"把 X 做完\",\"assignee\":\"调研员\",\"deps\":[]}]}}".to_string(),
        "{\"type\":\"tool\",\"name\":\"verdict\",\"args\":{\"clear\":true,\"why\":\"照他说的开工\"}}".to_string(),
        "{\"type\":\"tool\",\"name\":\"node_verdict\",\"args\":{\"verdicts\":[{\"node\":\"n1-1\",\"ok\":true,\"note\":\"够用\"}]}}".to_string(),
        "{\"type\":\"tool\",\"name\":\"checklist\",\"args\":{\"items\":[{\"item\":\"做 X\",\"status\":\"pass\"}]}}".to_string(),
    ]));
    let sid = core
        .create_work(collab_work("w", &[], true, "做个东西"))
        .unwrap()
        .sid;
    assert!(
        core.lifecycle
            .history_open("w")
            .unwrap()
            .0
            .agents
            .is_empty(),
        "确认名单之前不落档（名单只活在内存里）"
    );
    // CLI 的确认门要把这份表单逐行读出来——名单在**转录的 [代拟] 行**里（界面照那份显示）。
    let (_, events) = core.lifecycle.history_open("w").unwrap();
    let slate: Vec<String> = replay_lines(&events)
        .into_iter()
        .filter(|l| l.starts_with("[代拟] "))
        .collect();
    assert_eq!(slate.len(), 1, "代拟行要落在转录里：{:?}", slate);
    assert!(
        slate[0].contains("调研员〈a〉→ m"),
        "代拟行要写清名字 / 模块 / 模型：{:?}",
        slate[0]
    );

    answer_card(&mut core, &sid, OPT_SLATE_CONFIRM, "").unwrap();
    // 确认后名单写回 meta（重启/回档后的权威来源）。
    let meta = core.lifecycle.history_open("w").unwrap().0;
    assert_eq!(meta.agents.len(), 2);
    assert_eq!(meta.agents[0].name, "调研员");
    assert_eq!(meta.agents[0].modules, vec!["a".to_string()]);
    assert_eq!(meta.agents[0].model.as_deref(), Some("m"));
    assert_eq!(meta.modules, vec!["a".to_string()]);

    // 回档（保留需求行）= 按 meta.agents 重建会话（协作走「按转录重建」这条路），再跑到交付。
    crate::tests::lifecycle::rewind(
        &mut core,
        &sid,
        crate::units::business::lifecycle::api::RewindTarget::Delete(1),
    )
    .unwrap();
    assert!(
        matches!(
            core.turn.collab_pending(&sid),
            Ok(Some(Pending::ConfirmBegin))
        ),
        "重建后仍等确认开始"
    );
    let events = answer_card(&mut core, &sid, OPT_BEGIN, "").unwrap();
    // 整理完停在**审查关卡**：点「同意」才继续（P4b 起协作的必经一步）。
    let events = {
        let mut e = events;
        e.extend(answer_card(&mut core, &sid, OPT_PLAN_SAY, "同意开工").unwrap());
        e
    };
    assert!(
        events.iter().any(|e| matches!(
            CollabEvent::of(e),
            Some(CollabEvent::Delivery { ok: true, .. })
        )),
        "重建出来的名单要能一路跑完：{:?}",
        events
    );
}

#[test]
pub(crate) fn core_collab_tool_modules_run_in_execution() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "  1 | 内容".into(),
        ok: true,
    });
    let mut member = BTreeMap::new();
    // 脚本按**通道**各自一份：首项要同时应付两条路——讨论开场收下它（tool 动词只落一行），节点执行真跑它。
    // 一个 agent 一个会话：讨论与节点执行共用通道，脚本按"整场经历"排——同意 → 整理 → 同意方案 → 执行。
    member.insert(
        "a".to_string(),
        vec![
            TOOL_CALL.to_string(),
            "{\"type\":\"say\",\"text\":\"执行完毕\"}".to_string(),
        ],
    );
    let mut mod_a = module_of("a");
    let mut manifest_tools = BTreeMap::new();
    manifest_tools.insert("scan".to_string(), decl("python tools/scan.py"));
    mod_a.manifest.tools = manifest_tools;
    // 核心脚本：整理（方案）→ 验收（全过）。
    let mut core = core_with_runner(
        vec![mod_a],
        gw(
            member,
            vec![
                "{\"type\":\"tool\",\"name\":\"plan\",\"args\":{\"plan\":\"方案：查证后回报\",\"nodes\":[{\"id\":\"n1\",\"title\":\"做 X\",\"objective\":\"把 X 做完\",\"assignee\":\"a\",\"deps\":[]}]}}".into(),
                "{\"type\":\"tool\",\"name\":\"verdict\",\"args\":{\"clear\":true,\"why\":\"照他说的开工\"}}".into(),
                "{\"type\":\"tool\",\"name\":\"node_verdict\",\"args\":{\"verdicts\":[{\"node\":\"n1-1\",\"ok\":true,\"note\":\"够用\"}]}}".into(),
                "{\"type\":\"tool\",\"name\":\"checklist\",\"args\":{\"items\":[{\"item\":\"查证\",\"status\":\"pass\"}]}}".into(),
            ],
        ),
        Arc::clone(&runner),
    );
    let opened = core.create_work(execute_work("w", &["a"], "任务")).unwrap();
    let sid = opened.sid;
    let mut events = opened.facts;
    events.extend(advance(&mut core, &sid));
    // 整理完停在**审查关卡**：点「同意」才继续（P4b 起协作的必经一步）。
    events.extend(answer_card(&mut core, &sid, OPT_PLAN_SAY, "同意开工").unwrap());
    // 工具在**节点自己的子会话**里跑：那条 tool 转录行落在子会话的转录上（单 agent 行格式）。
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Transcript(ls)
            if ls.iter().any(|l| l.tool.is_some() && l.line.contains("成功")))),
        "节点执行里的工具调用应发 tool 转录行（子会话自己的转录）",
    );
    assert!(
        events.iter().any(|e| matches!(
            CollabEvent::of(e),
            Some(CollabEvent::Delivery { ok: true, .. })
        )),
        "验收应通过"
    );
    assert_eq!(runner.calls.lock().expect("锁").len(), 1);
}
// ---------- 运行包：契约、包库、诊断、执行计划 ----------
/// 目的：核心操作必须走**工具调用**：正文里手写 JSON 不再被接受（正文 JSON 既无 schema 校验也不进工具台账）。
#[test]
pub(crate) fn core_operations_require_a_tool_call_not_body_json() {
    let systools = test_systools();
    let decls = crate::tests::doubles::test_decls();
    // 核心操作由需求方带着工具 id 直接发请求：它们不占参与者位，也不进任何一席的工具面。
    let face = |id: &str| -> Vec<String> {
        crate::units::business::agentloop::api::role_face(decls.loops(), id)
    };
    let core_ops = crate::units::business::agentloop::api::CORE_OP_TOOLS;
    assert!(core_ops.contains(&"plan"), "核心操作的工具清单里该有 plan");
    for role in ["discussant", "executor", "solo", "proxy"] {
        for tool in core_ops {
            assert!(
                !face(role).iter().any(|t| t == tool),
                "{} 不该拿到核心操作 {}",
                role,
                tool
            );
        }
    }
    // 载荷是**数组**参数（嵌套结构），不是标量。
    let schema = systools.tools.get("plan").expect("plan 该在工具总表里");
    assert_eq!(
        schema.params.as_ref().expect("有参数")["nodes"].ty,
        crate::units::pure::registry_model::api::ParamType::Array,
        "任务链节点表是数组载荷"
    );
}

/// 目的：核心操作的**提示词段**与它这一轮的入口工具清单一致：`prompts/ops/planning.yaml` 里点名的
///   每个工具都必须在核心操作这一轮的面里，入口工具也一个都不能在段里缺席——否则提示词在教模型
///   调一个它够不到的工具，或者没告诉它该交哪一条。
///   判据：工具总表的每个 id 都当"可能的工具名"按词边界扫全文（只按面里的 id 扫会放过别的工具名）；
///   命中且不在面里 = 漏。核心操作的面 = 入口工具（`CORE_OP_TOOLS`）+ read / list / grep。
#[test]
pub(crate) fn core_op_prompt_segments_only_name_tools_in_the_core_face() {
    use crate::units::business::agentloop::api::CORE_OP_TOOLS;
    use crate::units::pure::tool_names::api::{GREP, LIST, READ};
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("prompts").join("ops").join("planning.yaml"))
        .expect("读核心操作的提示词段");
    // 与 engine/core_op.rs 的 `core_operation` 同一条判据：入口工具 ∪ 只读核实面。
    let mut face: Vec<&str> = CORE_OP_TOOLS.to_vec();
    for id in [READ, LIST, GREP] {
        if !face.contains(&id) {
            face.push(id);
        }
    }
    let systools = test_systools();
    let leaks: Vec<&str> = systools
        .tools
        .keys()
        .map(String::as_str)
        .filter(|id| mentions_id(&text, id) && !face.contains(id))
        .collect();
    assert!(
        leaks.is_empty(),
        "prompts/ops/planning.yaml 点名了核心操作的面里不存在的工具：{:#?}\
         ——核心操作的面 = 入口工具（CORE_OP_TOOLS）+ read / list / grep，\
         见 src/units/business/agentloop/engine/core_op.rs",
        leaks
    );
    // 反向一致：清单里的入口工具都该在段里出现，模型才知道这一轮能交哪一条。
    let missing: Vec<&str> = CORE_OP_TOOLS
        .iter()
        .copied()
        .filter(|id| !mentions_id(&text, id))
        .collect();
    assert!(
        missing.is_empty(),
        "核心操作的提示词段与入口工具清单对不上，段里没提：{:#?}",
        missing
    );
}

/// 目的：**核心操作也要能先核实**：模型先发只读核实（read），核心执行并把结果回灌，
///   然后再要那一次核心操作调用（plan）。单次调用会让模型一想核实就被判"没有调用 plan"，
///   整步中断。
#[test]
pub(crate) fn core_operation_runs_readonly_verification_before_the_op() {
    let io = Arc::new(InMemorySysIo::new());
    let note = s(&["demo", "work", "note.txt"]);
    io.seed(&["demo", "work", "note.txt"], "现场：一切正常\n");
    let sb = test_sandbox("核心", &[]);
    let exec_svc: Arc<dyn crate::units::business::tools::api::ToolExec + Send + Sync> =
        test_tools_svc_with(Arc::new(SilentRunner), io, Arc::new(NoFenceHost));
    let mut verify = MemberTools {
        face: crate::units::business::agentloop::api::ToolFace {
            mode: crate::units::pure::registry_model::api::ToolMode::Envelope,
            full_allowed: Vec::new(),
            full_declared: Vec::new(),
            loop_id: "execute".to_string(),
            role: "orchestrator".to_string(),
            modules: BTreeMap::new(),
            bench: sb.clone(),
            tools_this_turn: test_prompts()
                .text(crate::units::business::prompt::api::Segment::ToolsThisTurn)
                .to_string(),
            builtin_tools: test_systools().tools,
            unavailable: BTreeMap::new(),
            fence: crate::units::business::tools::api::plan_for_session(
                &sb,
                crate::kernel::api::fence::NetPolicy::from_flag(false),
            ),
            access: crate::units::business::sandbox::api::AccessPlan::host(false),
            module_env: Default::default(),
            runtime_roots: Vec::new(),
            allowed: vec!["read".to_string(), "plan".to_string()],
            // 手工面的声明与放行同一份（这条路径是核心核实环境，不过装配机）。
            declared: vec!["read".to_string(), "plan".to_string()],
            source_ids: vec!["agent".to_string(), "module".to_string()],
            system_tools: Vec::new(),
            abilities: crate::units::pure::registry_model::api::DEFAULT_ABILITIES
                .iter()
                .map(|s| s.to_string())
                .collect(),
            profile: "single".to_string(),
            with_modules: false,
            notes: crate::units::business::tools::api::ToolNotes::default(),
        },
        llm: test_llm_demo(),
        log: Arc::new(crate::kernel::ports::NoopLog),
        tools: Arc::clone(&exec_svc),
        exec: crate::units::business::tools::api::host_sandbox(exec_svc),
        residents: Arc::new(crate::units::business::residents::api::NoResidents),
        // 核实工具面只读：没有共享区提交这回事。
        driver: None,
        context: test_context_view(&sb),
        bench_policy: None,
        workspace_params: serde_json::Value::Null,
        observations: crate::units::business::tools::api::Observations::default(),
        shell_live: None,
        reply_seq: 0,
        line: Default::default(),
        handlers: Vec::new(),
        // 核实环境不换席：模块表与提示词面只备空值。
        modules: Vec::new(),
        prompt: Arc::new(test_prompts()),
        policy: crate::units::business::agentloop::api::default_policy(),
        decls: crate::tests::doubles::test_decls(),
    };
    // 第一轮：先核实（read）；第二轮：交出 plan。
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut chat = super::super::RecordingChat {
        inner: scripted(vec![
            format!(
                "{{\"type\":\"tool\",\"name\":\"read\",\"args\":{{\"path\":\"{}\"}}}}",
                note
            ),
            "{\"type\":\"tool\",\"name\":\"plan\",\"args\":{\"plan\":\"方案\",\"nodes\":[]}}"
                .to_string(),
        ]),
        seen: Arc::clone(&seen),
    };
    let out = crate::units::business::agentloop::api::core_operation(
        &*test_tools_svc(),
        "plan",
        crate::units::pure::registry_model::api::ToolMode::Envelope,
        &mut chat,
        &[crate::units::business::llm::api::Msg::user("出方案")],
        crate::units::business::llm::api::CompleteOpts::plain(false),
        None,
        Some(&mut verify as &mut dyn crate::units::business::agentloop::api::CoreVerify),
        &mut |_e: crate::units::business::transcript::api::SessionEvent| {},
    )
    .expect("核实之后要能交出方案");
    assert_eq!(out["plan"], "方案");
    // 核实那次真的执行并回灌了：第二轮请求的消息里带着它的结果。
    let calls = seen.lock().expect("锁");
    assert!(
        calls.len() >= 2,
        "至少两次模型调用（核实 + 交出）：{}",
        calls.len()
    );
    assert!(
        calls[1].iter().any(|m| m.contains("现场：一切正常")),
        "第二轮请求要带上核实结果：{:?}",
        calls[1]
    );
}

/// 目的：正文里手写 JSON 不再被当成核心操作：**如实报错**，不把原文糊成方案。
#[test]
pub(crate) fn body_json_is_not_a_core_operation() {
    let mut chat = scripted(vec![
        "{\"plan\":\"方案\",\"nodes\":[{\"id\":\"n1\",\"title\":\"做\",\"objective\":\"做\",\"assignee\":\"a\",\"deps\":[]}]}"
            .to_string(),
    ]);
    let out = crate::units::business::agentloop::api::core_operation(
        &*test_tools_svc(),
        "plan",
        crate::units::pure::registry_model::api::ToolMode::Envelope,
        chat.as_mut(),
        &[crate::units::business::llm::api::Msg::user("出方案")],
        crate::units::business::llm::api::CompleteOpts::plain(false),
        None,
        None,
        &mut |_e: crate::units::business::transcript::api::SessionEvent| {},
    );
    let err = out.expect_err("正文 JSON 不是工具调用，该如实报错");
    assert!(err.contains("没有调用 plan"), "{}", err);
}

/// 目的：原生通道替身：不管消息，只回结构化槽位里的调用（正文为空）。
struct StructuredCallChat {
    calls: Vec<crate::units::business::llm::api::ToolCall>,
}

impl crate::units::business::llm::api::Chat for StructuredCallChat {
    fn complete(
        &mut self,
        _m: &[crate::units::business::llm::api::Msg],
        _o: crate::units::business::llm::api::CompleteOpts<'_>,
        _on: &mut dyn FnMut(crate::units::business::llm::api::Chunk) -> bool,
    ) -> crate::units::business::llm::api::Completion {
        let mut done = crate::units::business::llm::api::Completion::text("");
        done.calls = self.calls.clone();
        done
    }
}

/// 目的：原生通道把调用放在**结构化槽位**（不是正文）时，核心操作照样从槽位取载荷，并推这一轮的事实。
#[test]
pub(crate) fn core_operation_takes_a_native_structured_call() {
    let mut chat = StructuredCallChat {
        calls: vec![crate::units::business::llm::api::ToolCall {
            id: "call-1".to_string(),
            name: "plan".to_string(),
            args_json: "{\"plan\":\"方案\",\"nodes\":[]}".to_string(),
        }],
    };
    let rows = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&rows);
    let out = crate::units::business::agentloop::api::core_operation(
        &*test_tools_svc(),
        "plan",
        crate::units::pure::registry_model::api::ToolMode::Standard,
        &mut chat,
        &[crate::units::business::llm::api::Msg::user("出方案")],
        crate::units::business::llm::api::CompleteOpts::plain(false),
        None,
        None,
        &mut |e: crate::units::business::transcript::api::SessionEvent| {
            seen.lock().expect("锁").push(e);
        },
    )
    .expect("原生槽位要能交出方案");
    assert_eq!(out["plan"], "方案");
    let rows = rows.lock().expect("锁");
    assert!(
        rows.iter().any(|e| matches!(
            e,
            crate::units::business::transcript::api::SessionEvent::Transcript(_)
        )),
        "这一轮的事实要推出去"
    );
}

/// 目的：返工必须带上**上次没通过的原因**：否则 agent 只能把同一件事原样再做一遍。
#[test]
pub(crate) fn rework_prompt_carries_the_acceptance_note() {
    // 验收没过时，渲染出的提示词要含上次的原因；首轮（没有结论）不出现返工段。
    let p = test_prompts();
    let note = "报告里缺了坏链检查";
    let rework = format!(
        "\n== 上次没通过的原因 ==\n{}\n这次请针对上面的原因返工。\n",
        note
    );
    let out = p.render(
        Segment::ExecuteUser,
        &[("tasks", "把语料抽出来".to_string()), ("rework", rework)],
    );
    assert!(out.contains(note), "返工提示词要带上次的原因：{out}");
    let first = p.render(
        Segment::ExecuteUser,
        &[("tasks", "x".to_string()), ("rework", String::new())],
    );
    assert!(!first.contains("上次没通过"), "首轮不该出现返工段：{first}");
}
