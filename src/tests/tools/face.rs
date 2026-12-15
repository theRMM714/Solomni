//! 目的：钉本回合工具面、原生通道与并发（含写入屏障）的契约。
//! 管：模式变更无需重建会话、声明面跨席逐字节恒定、放行面收窄与跨席拒绝、工具说明块与原生声明按声明面成形、原生多结构化调用、拒绝手写信封、并行读保序、写调用屏障、模块工具声明式并发、租约排他与并行读。
//! 不管：内置工具参数契约（run_loop.rs）。
//! 联动：src/units/business/tools/、llm 信封。

use super::super::builders::*;
use super::super::prelude::*;
use crate::units::business::session_model::api::SINGLE;
/// 目的：**改形态不必重建会话**：会话里存的是**参数**（`SessionParams`），身份块每次调用现渲染。
///   判据：同一个会话（没被重建）在建好之后，把登记处里的形态探测成 native——
///   下一回合的请求已经换了一套调用约定，而对话（此前说过的话）一条没丢。
#[test]
pub(crate) fn tool_mode_change_needs_no_session_rebuild() {
    let hist = Arc::new(InMemoryHistory::new());
    let io = Arc::new(InMemorySysIo::new());
    let mut core = native_core(
        NativeGateway {
            scripts: Mutex::new(vec![vec![NativeStep::Text(
                "{\"type\":\"say\",\"text\":\"答一\"}".to_string(),
            )]]),
            seen: Default::default(),
        },
        Arc::clone(&hist),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let before = core.single_identity(&sid).expect("身份块");
    assert!(
        before.contains("只输出一个 JSON 工具调用"),
        "建会话时是信封形态：{}",
        before
    );
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "问一",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let said = core.single_history(&sid).unwrap();
    assert!(
        said.iter().any(|m| m.content.contains("问一")),
        "用户那句话在对话里：{:?}",
        said
    );

    // 登记处把模型判成原生（产品里就是「测工具调用」那一下）：形态不钉在会话里。
    core.registry_mut().probe_model_tools("m").expect("探测");
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "问二",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let after = core.single_identity(&sid).expect("身份块");
    assert!(
        after.contains("原生工具调用"),
        "形态改了，身份块跟着改（不必重建会话）：{}",
        after
    );
    let dialogue = core.single_history(&sid).unwrap();
    assert!(
        dialogue.iter().any(|m| m.content.contains("问一")),
        "换形态不该丢对话：{:?}",
        dialogue
    );
    assert!(
        dialogue.iter().all(|m| !m.content.contains("【工作环境】")),
        "对话里不许出现身份块：{:?}",
        dialogue
    );
}

/// 目的：**总表不进提示词**：模型只看到"这一回合能用的工具"那一块；没拿到的不出现——
///   提示词块与原生声明槽读**声明面**，执行校验读放行面：这一席调不动的照样声明，
///   由授权层拒并在回执里说明（收窄声明会作废整段历史的前缀，见 PR #198 的实测）。
#[test]
pub(crate) fn the_declaration_face_survives_a_narrower_seat() {
    let io = Arc::new(InMemorySysIo::new());
    let declared = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut m = native_member("a", io, vec![], Arc::clone(&declared), Arc::clone(&seen));
    let prompts = test_prompts();
    let _ = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    {
        let log = seen.lock().expect("锁");
        let systems: Vec<&str> = log[0]
            .iter()
            .filter(|x| x.role == "system")
            .map(|x| x.content.as_str())
            .collect();
        assert!(
            systems
                .iter()
                .all(|s| !s.contains("【工具说明】") || !s.contains("- path（string")),
            "原生模式不再把工具参数重复成文字块：{:?}",
            systems
        );
        assert!(
            systems.iter().all(|s| !s.contains("offset（integer")),
            "系统消息里不许出现工具清单：{:?}",
            systems
        );
    }
    // 每条声明渲染成线上那一份内容（名字 + 说明 + 参数 Schema）再整串比对：
    // 名字序列相同但说明或 Schema 变了、或换了顺序，前缀同样从那个位置起不命中。
    let wire = |log: &DeclLog, i: usize| {
        let held = log.lock().expect("锁");
        held[i]
            .iter()
            .map(|(n, d, p)| format!("{n}|{d}|{p}"))
            .collect::<Vec<String>>()
            .join("\n")
    };
    let first = wire(&declared, 0);
    m.tools.as_mut().expect("工具环境").face.allowed = vec!["read".to_string()];
    let _ = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let second = wire(&declared, 1);
    assert_eq!(
        second, first,
        "放行面收窄到 [read] 之后，请求体的工具声明必须逐字节不变"
    );
    assert!(
        first.contains("write|") && first.matches('|').count() >= 6,
        "声明面里带着这一席调不动的工具（这才证明读的不是放行面）：{}",
        first
    );

    // 请求体**头部的系统段**（L0 身份块 + 恒定工具块）同样跨席逐字节不变；随席变的只有尾部那块席的事实。
    let head = |i: usize| -> Vec<String> {
        let log = seen.lock().expect("锁");
        log[i]
            .iter()
            .take_while(|m| {
                m.role == crate::units::business::llm::api::Role::System
                    && !m.content.starts_with("== 这一席（段")
            })
            .map(|m| m.content.clone())
            .collect()
    };
    assert_eq!(
        head(1),
        head(0),
        "头部系统段随席变化了——那一格在整段对话之前，变一次就让已发出的对话全部重付"
    );
    let tail = {
        let log = seen.lock().expect("锁");
        log[1].clone()
    };
    let at = tail
        .iter()
        .rposition(|m| m.content.starts_with("== 这一席（段"))
        .expect("席的事实没进请求体");
    assert!(
        at + 2 >= tail.len(),
        "席的事实要落在历史尾部，不占头部：位置 {} · 共 {} 条",
        at,
        tail.len()
    );
}

/// 目的：**拒绝回执里的「可用」只列这一回合的面**：审计现场拿到的是
///   「未知工具：ask 可用：read、write、edit、patch、delete、list、grep、submit_report、shell」——
///   那一串是整本总表，不是它手里的工具；模型照着那串去调，就只能在「没有这个工具」和
///   「以为能用」之间空转。
#[test]
pub(crate) fn a_refusal_lists_only_this_turns_face() {
    use crate::units::business::llm::api::ToolCall;
    let io = Arc::new(InMemorySysIo::new());
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![ToolCall {
                id: "c1".to_string(),
                name: "ask".to_string(),
                args_json: "{\"text\":\"在吗\"}".to_string(),
            }]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"好\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    // 这一回合发的是讨论席的面（审计现场拿到的那一份）：发放名单就是唯一判据。
    let face = vec![
        "say".to_string(),
        "agree".to_string(),
        "leave".to_string(),
        "ask".to_string(),
        "read".to_string(),
        "list".to_string(),
        "grep".to_string(),
    ];
    // 审计现场没有模块工具（回执里的「未知工具」走的就是这条路）：只留系统面。
    let tools = m.tools.as_mut().expect("工具环境");
    tools.face.allowed = face;
    tools.face.modules.clear();
    tools.face.with_modules = false;
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let trace = exec.traces.get("a").expect("应记一条失败的工具行");
    assert_eq!(trace.len(), 1);
    assert!(!trace[0].ok, "没发出去的工具不执行");
    assert!(
        trace[0].output.contains("未知工具：ask"),
        "如实说清没有这个工具：{}",
        trace[0].output
    );
    assert!(
        trace[0]
            .output
            .ends_with("可用：say、agree、leave、ask、read、list、grep"),
        "回执只列这一回合真有的工具：{}",
        trace[0].output
    );
    for absent in ["write", "shell", "submit_report", "work_commit", "patch"] {
        assert!(
            !trace[0].output.contains(absent),
            "总表里的 {} 不在这一回合的面上，不该出现在回执里：{}",
            absent,
            trace[0].output
        );
    }
}

#[test]
pub(crate) fn native_mode_declares_tools_and_runs_multiple_structured_calls() {
    use crate::units::business::llm::api::ToolCall;
    let io = Arc::new(InMemorySysIo::new());
    io.seed(&["demo", "work", "note.txt"], "第一行\n第二行\n");
    let note = s(&["demo", "work", "note.txt"]);
    let declared = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            // 一次回复里两个互不依赖的调用（原生协议本来就是数组）
            NativeStep::Calls(vec![
                ToolCall {
                    id: "c1".to_string(),
                    name: "read".to_string(),
                    args_json: format!("{{\"path\":\"{}\"}}", note),
                },
                ToolCall {
                    id: "c2".to_string(),
                    name: "grep".to_string(),
                    args_json: format!("{{\"path\":\"{}\",\"pattern\":\"第二\"}}", note),
                },
            ]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"读完了\"}".to_string()),
        ],
        Arc::clone(&declared),
        Arc::clone(&seen),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    assert_eq!(
        exec.reports.get("a").map(|s| s.as_str()),
        Some("读完了"),
        "两个调用跑完后回到文本轮"
    );

    // ① 声明真的发出去了：内置五个工具一个不少；patch 的参数契约是 body（不是信封里的 args）
    let decls = declared.lock().expect("锁");
    let first = &decls[0];
    let names: Vec<&str> = first.iter().map(|(n, _, _)| n.as_str()).collect();
    for want in ["read", "write", "edit", "patch", "grep"] {
        assert!(names.contains(&want), "没声明 {}：{:?}", want, names);
    }
    let patch = first
        .iter()
        .find(|(n, _, _)| n == "patch")
        .expect("patch 的声明")
        .2
        .clone();
    assert_eq!(
        patch["required"],
        serde_json::json!(["body"]),
        "patch 在原生通道上用 body 承载补丁正文"
    );
    assert_eq!(patch["additionalProperties"], serde_json::json!(false));
    // read 的声明来自 prompts/ 的声明（含 path 必填）
    let read = first
        .iter()
        .find(|(n, _, _)| n == "read")
        .expect("read 的声明")
        .2
        .clone();
    assert_eq!(read["required"], serde_json::json!(["path"]));

    // ② 两个调用各成一条工具行，结果按原顺序回填
    let trace = exec.traces.get("a").expect("工具调用应入册");
    assert_eq!(
        trace.len(),
        2,
        "一次两个调用 = 两条工具行：{:?}",
        trace.iter().map(|v| &v.name).collect::<Vec<_>>()
    );
    assert!(
        trace[0].ok && trace[0].name == "read" && trace[0].output.contains("第一行"),
        "{:?}",
        trace[0]
    );
    assert!(
        trace[1].ok && trace[1].name == "grep" && trace[1].output.contains(":2:第二行"),
        "{:?}",
        trace[1]
    );

    // ③ 第二轮请求里：**一条**助手消息带两个原生调用，后面跟两条 role=tool 的结果（协议形状）
    let msgs = seen.lock().expect("锁");
    let second = &msgs[1];
    let with_calls: Vec<&Msg> = second.iter().filter(|m| !m.calls.is_empty()).collect();
    assert_eq!(
        with_calls.len(),
        1,
        "一次回复只推一条助手消息（多个调用都挂在它上面）：{:?}",
        second
            .iter()
            .map(|m| (m.role, m.calls.len()))
            .collect::<Vec<_>>()
    );
    let calls = &with_calls[0].calls;
    assert_eq!(calls.len(), 2, "两个调用都挂在这条助手消息上");
    assert_eq!(calls[0].id, "c1");
    assert_eq!(calls[0].name, "read");
    assert_eq!(calls[0].args_json, format!("{{\"path\":\"{}\"}}", note));
    assert_eq!(calls[1].id, "c2");
    assert_eq!(calls[1].name, "grep");
    let results: Vec<&Msg> = second.iter().filter(|m| m.role == "tool").collect();
    assert_eq!(
        results.len(),
        2,
        "每条调用一条 role=tool 的结果：{:?}",
        second
    );
    // 「调用 → 结果」必须**紧邻且逐 id 配对**，中间不许插任何消息（含系统行）：严格端点一律 400，
    // 宽松的那台（dsv4.11017）虽然照收，但模型会看到一段自相矛盾的历史。席的事实走尾部正是为了这条。
    let msgs: Vec<&Msg> = second.iter().collect();
    for (i, m) in msgs.iter().enumerate() {
        if m.calls.is_empty() {
            continue;
        }
        for (k, call) in m.calls.iter().enumerate() {
            let next = msgs
                .get(i + 1 + k)
                .unwrap_or_else(|| panic!("调用 {} 的结果没紧跟在后面", call.id));
            assert_eq!(
                next.role, "tool",
                "{} 与它的结果之间插进了别的消息",
                call.id
            );
            assert_eq!(next.answering, call.id, "结果要对得上它回应的那次调用");
        }
    }
    assert_eq!(
        results[0].answering, "c1",
        "结果靠 tool_call_id 回应它的调用"
    );
    assert_eq!(results[1].answering, "c2");
    assert!(
        results[0].content.contains("[工具结果] read") && results[0].content.contains("第一行"),
        "{:?}",
        results[0]
    );
    assert!(results[1].content.contains(":2:第二行"), "{:?}", results[1]);
}

#[test]
pub(crate) fn native_mode_refuses_a_hand_written_envelope() {
    let io = Arc::new(InMemorySysIo::new());
    let target = s(&["demo", "work", "out.md"]);
    let envelope = format!(
        "正文先写着。{{\"type\":\"tool\",\"name\":\"write\",\"args\":{{\"path\":\"{}\",\"content\":\"x\"}}}}",
        target
    );
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Text(envelope),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"知道了\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let trace = exec.traces.get("a").expect("应记一条失败的工具行");
    assert_eq!(trace.len(), 1);
    assert!(!trace[0].ok, "原生模式下信封不执行");
    assert_eq!(
        trace[0].output,
        "这条通道用**原生工具调用**：正文里的 JSON 信封不会被当成调用执行。需要工具时请直接发起工具调用（一次可以发起多个）。",
        "要如实说清本通道用原生调用"
    );
    assert_eq!(io.get(&["demo", "work", "out.md"]), None, "绝不落盘");
}

/// 目的：声明可并发的读取**真的并发**，且结果一律按**原始调用顺序**回填。
///   第一个文件故意慢：它会**后完成**，但结果仍必须排在前面（上下文里不许乱序）。
#[test]
pub(crate) fn declared_parallel_reads_overlap_and_results_keep_the_call_order() {
    use crate::units::business::llm::api::ToolCall;
    let io = Arc::new(InMemorySysIo::new().slow(40));
    io.seed(&["demo", "a", "a.txt"], "A1\nA2\n");
    io.seed(&["demo", "work", "b.txt"], "B1\nB2\n");
    // 先发的读 a.txt 慢 120ms（后完成），后发的读 b.txt 快——顺序只能靠"按原始下标回填"保住。
    io.slow_file(&["demo", "a", "a.txt"], 120);
    let a = s(&["demo", "a", "a.txt"]);
    let b = s(&["demo", "work", "b.txt"]);
    let call = |id: &str, path: &str| ToolCall {
        id: id.to_string(),
        name: "read".to_string(),
        args_json: format!("{{\"path\":\"{}\"}}", path),
    };
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![call("c1", &a), call("c2", &b)]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"读完了\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let peak = io.peak_concurrent_reads();
    assert!(
        peak >= 2,
        "册子声明 parallel 的读取要真的并发（峰值 {}）",
        peak
    );
    let trace = exec.traces.get("a").expect("两条工具行");
    assert_eq!(trace.len(), 2);
    assert!(
        trace[0].output.contains("A1") && trace[1].output.contains("B1"),
        "结果按原始调用顺序回填（慢的那个也排在前面）：{:?}",
        trace
            .iter()
            .map(|v| v.output.chars().take(20).collect::<String>())
            .collect::<Vec<_>>()
    );
}

/// 目的：写入类独占执行：它是并发批次之间的**屏障**，并且能看到并发批次**合并后**的账本。
#[test]
pub(crate) fn a_writing_call_is_a_barrier() {
    use crate::units::business::llm::api::ToolCall;
    let io = Arc::new(InMemorySysIo::new().slow(30));
    io.seed(&["demo", "a", "a.txt"], "原文\n");
    let a = s(&["demo", "a", "a.txt"]);
    let b = s(&["demo", "a", "b.txt"]);
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![
                ToolCall {
                    id: "c1".to_string(),
                    name: "read".to_string(),
                    args_json: format!("{{\"path\":\"{}\"}}", a),
                },
                ToolCall {
                    id: "c2".to_string(),
                    name: "write".to_string(),
                    args_json: format!("{{\"path\":\"{}\",\"content\":\"新内容\\n\"}}", b),
                },
            ]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"改好了\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let trace = exec.traces.get("a").expect("两条工具行");
    assert_eq!(trace.len(), 2);
    assert!(trace[1].ok, "写入类排在并发批次之后：{}", trace[1].output);
    assert_eq!(io.get(&["demo", "a", "a.txt"]).as_deref(), Some("原文\n"));
    assert_eq!(io.get(&["demo", "a", "b.txt"]).as_deref(), Some("新内容\n"));
    assert_eq!(
        io.peak_concurrent_reads(),
        1,
        "写入类是屏障：它绝不与只读批次重叠"
    );
}

/// 目的：模块工具的可并发性是**模块作者在 module.yaml 里的声明**：声明了才并发，没声明一律串行。
#[test]
pub(crate) fn module_tools_are_concurrent_only_when_declared() {
    use crate::units::business::llm::api::ToolCall;
    /// 原生形态 + 模块 m0 声明外部工具 scan（线上名 m0_scan）；parallel 决定它是否可并发。
    fn scan_member(runner: Arc<dyn ProcessRunner>, parallel: bool) -> WithTools {
        let steps = vec![
            NativeStep::Calls(vec![
                ToolCall {
                    id: "c1".to_string(),
                    name: "m0_scan".to_string(),
                    args_json: "{\"keyword\":\"甲\"}".to_string(),
                },
                ToolCall {
                    id: "c2".to_string(),
                    name: "m0_scan".to_string(),
                    args_json: "{\"keyword\":\"乙\"}".to_string(),
                },
            ]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"查完了\"}".to_string()),
        ];
        let mut m = native_member(
            "a",
            Arc::new(InMemorySysIo::new()),
            steps,
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(Vec::new())),
        );
        let t = m.tools.as_mut().expect("工具环境");
        let mt = t.face.modules.get_mut("m0").expect("模块");
        mt.commands
            .insert("scan".to_string(), "python tools/scan.py".to_string());
        if parallel {
            mt.parallel.insert("scan".to_string());
        }
        // 手工补一件模块工具要同时进两面（声明面判在场、放行面判放行）。
        t.face.allowed.push("m0.scan".to_string());
        t.face.declared.push("m0.scan".to_string());
        let svc: Arc<dyn crate::units::business::tools::api::ToolExec + Send + Sync> =
            test_tools_svc_with(
                runner,
                Arc::new(InMemorySysIo::new()),
                Arc::new(NoFenceHost),
            );
        t.tools = Arc::clone(&svc);
        t.exec = crate::units::business::tools::api::host_sandbox(svc);
        m
    }
    let prompts = test_prompts();
    // ① 声明 parallel：两个调用真的并发
    let runner = Arc::new(ParallelRunner::new(40));
    let mut m = scan_member(Arc::clone(&runner) as Arc<dyn ProcessRunner>, true);
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let peak = runner.peak_concurrent();
    assert!(
        peak >= 2,
        "声明 parallel 的模块工具要真的并发（峰值 {}）",
        peak
    );
    assert_eq!(exec.traces.get("a").map(|t| t.len()), Some(2));
    // ② 没声明：同样两个调用逐个跑
    let runner = Arc::new(ParallelRunner::new(5));
    let mut m = scan_member(Arc::clone(&runner) as Arc<dyn ProcessRunner>, false);
    let _ = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    assert_eq!(
        runner.peak_concurrent(),
        1,
        "未声明可并发 = 独占串行（峰值 {}）",
        runner.peak_concurrent()
    );
}

/// 目的：同一模块被多个 agent 共用时的进程租约——未声明 parallel 的调用在模块内跨 agent 串行
///    （保护模块自己的 userdata），声明了 parallel 的只读调用仍可并发。
#[test]
pub(crate) fn module_lease_serializes_exclusive_calls_but_allows_parallel_readers() {
    use crate::kernel::api::fence::FencePlan;
    fn exercise(runner: Arc<ParallelRunner>, parallel: bool) {
        let svc = test_tools_svc_with(
            Arc::clone(&runner) as Arc<dyn ProcessRunner>,
            Arc::new(InMemorySysIo::new()),
            Arc::new(NoFenceHost),
        );
        let fence = FencePlan {
            tag: "a".to_string(),
            lease: "w".to_string(),
            cwd: PathBuf::new(),
            net: false.into(),
            home: PathBuf::new(),
            grants: crate::kernel::contracts::fence::grants_of(Vec::new(), Vec::new(), Vec::new()),
        };
        let env: Vec<(String, String)> = Vec::new();
        std::thread::scope(|s| {
            for _ in 0..2 {
                let svc = &svc;
                let fence = &fence;
                let env = &env;
                s.spawn(move || {
                    let _ = svc.run_module(
                        "m",
                        fence,
                        &crate::kernel::contracts::fence::FenceRunPolicy::default(),
                        "python tools/x.py",
                        "{}",
                        env,
                        None,
                        parallel,
                        None,
                        crate::units::business::tools::api::ResultBudget::full(),
                    );
                });
            }
        });
    }
    let runner = Arc::new(ParallelRunner::new(60));
    exercise(Arc::clone(&runner), false);
    assert_eq!(
        runner.peak_concurrent(),
        1,
        "未声明 parallel 的同模块调用必须跨 agent 串行（峰值 {}）",
        runner.peak_concurrent()
    );
    let runner = Arc::new(ParallelRunner::new(60));
    exercise(Arc::clone(&runner), true);
    assert!(
        runner.peak_concurrent() >= 2,
        "声明 parallel 的只读调用仍可并发（峰值 {}）",
        runner.peak_concurrent()
    );
}

#[test]
pub(crate) fn changing_the_declared_mode_takes_effect_on_the_next_generation() {
    use crate::units::business::llm::api::ProbeOutcome;
    // 一开始登记处说"不支持原生"：会话按手写信封装配（系统提示也就教信封）
    let outcome = Arc::new(Mutex::new(ProbeOutcome::Unsupported {
        detail: "先不支持".to_string(),
    }));
    let mut core = core_with_gateway(
        vec![module_of("a")],
        ProbeGateway {
            outcome: Arc::clone(&outcome),
        },
    );
    core.registry_mut()
        .provider_upsert("p", "http://x", "k")
        .expect("登记供应商");
    core.registry_mut()
        .model_upsert(model_draft("m", "M", "api-m", "p", "", 0))
        .expect("登记模型");
    let sid = core
        .create_work(WorkSpec {
            context_docs: None,
            freshness: None,
            worktree: true,
            name: "w".to_string(),
            kind: SINGLE.to_string(),
            agents: vec![AgentMeta {
                name: "a".to_string(),
                transient: true,
                modules: vec!["a".to_string()],
                model: Some("m".to_string()),
                chara: String::new(),

                abilities: None,
            }],
            task: None,
            delegate: false,
            permission: None,
            sandbox: decl_of(crate::units::pure::exec_model::api::Side::Host, None),
            workspace: None,
            root: None,
        })
        .expect("建会话")
        .sid;
    let notes = |ev: &Vec<SessionEvent>| -> Vec<String> {
        ev.iter()
            .filter_map(|e| match e {
                SessionEvent::Notice(n) => Some(n.clone()),
                _ => None,
            })
            .collect()
    };
    // ① 没动登记处：不该有任何形态通知
    let e1 = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "你好",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("发言");
    assert!(
        !notes(&e1).iter().any(|n| n.contains("形态已按登记处")),
        "没改登记处就不该重新查：{:?}",
        notes(&e1)
    );
    // ② 用户改了登记处（探测确认支持）→ 下一次生成前重新解析、就地刷新、如实通知
    *outcome.lock().expect("锁") = ProbeOutcome::Supported {
        detail: "支持".to_string(),
    };
    core.registry_mut().probe_model_tools("m").expect("探测");
    let e2 = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "再问",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("发言");
    assert!(
        notes(&e2).iter().any(|n| n.contains("原生工具调用")),
        "形态变了要如实通知：{:?}",
        notes(&e2)
    );
    // ③ 形态没再变：不重复通知（没动就不管）
    let e3 = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "又问",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("发言");
    assert!(
        !notes(&e3).iter().any(|n| n.contains("形态已按登记处")),
        "形态没变不该重复通知：{:?}",
        notes(&e3)
    );
}
/// 目的：共享区版本化的六个工具：有工作区且有 `shared-write` 能力组才发（谁不许调由权限端口判）；
///   声明在工具总表里（机制段的悬空引用由装配期 `SystemTools::problems()` 与 `src/tests/detail/` 锁死）。
#[test]
pub(crate) fn work_versioning_tools_are_granted_to_the_working_roles_only() {
    use crate::units::business::tools::api::Tools;
    let tools = test_tools_svc();
    let book = tools.book();
    let ids = [
        "work_add",
        "work_commit",
        "work_push",
        "work_ignore",
        "work_pull",
        "work_sync",
        "work_restore",
    ];
    for id in ids {
        assert!(book.contains_key(id), "{} 必须在工具总表里", id);
    }
    for id in ["work_status", "work_log", "work_show", "work_diff"] {
        assert!(book.contains_key(id), "{} 必须在工具总表里", id);
    }
    // 发放规则在**策略**里：work_clone 与只读版本组任何版本化席恒发；写版本组只在有 `shared-write` 能力组时交；
    // 来源只把策略给的名单原样交出来（谁不许调由权限端口判）。
    use crate::units::business::session_model::api::{SHARED_WRITE, ToolSource, TurnCtx};
    use crate::units::business::workbench::api::PlanRequest;
    let work = crate::tests::doubles::test_workspace(Arc::new(
        crate::tests::doubles::InMemoryWorkspace::new(),
    ));
    let policy =
        crate::units::business::versions::api::versioned_policy(Arc::clone(&work.versions));
    let bench = crate::tests::doubles::test_sandbox("甲", &[]);
    let params = serde_json::Value::Null;
    let abilities = vec![SHARED_WRITE.to_string()];
    let plan = policy
        .plan(&PlanRequest {
            bench: Some(&bench),
            abilities: &abilities,
            params: &params,
        })
        .expect("版本化策略要给名单");
    assert_eq!(
        plan.tools.len(),
        12,
        "版本化策略交 work_clone + 只读版本组四 + 写版本组七"
    );
    let sources: Vec<Arc<dyn ToolSource>> = vec![Arc::new(
        crate::units::business::agentloop::api::WorkspaceSource::new(&plan.tools),
    )];
    let with_area = TurnCtx {
        loop_id: None,
        agent_id: "甲",
        abilities: &abilities,
        profile: "collab",
        workspace: Some("w"),
    };
    let (face, used) = crate::units::business::agentloop::api::face_of(&with_area, &sources);
    assert_eq!(used, vec!["workspace".to_string()], "记下是谁交的 id");
    for id in ids {
        assert!(face.contains(&id.to_string()), "有工作区该有 {}", id);
    }
    // 有没有工作区由装配期判（没有就根本不问策略），来源只回答「这一份名单在不在」。
    let none = policy
        .plan(&PlanRequest {
            bench: Some(&bench),
            abilities: &[],
            params: &params,
        })
        .expect("版本化策略对没有共享写能力的席只给 work_clone 与只读版本组");
    assert_eq!(
        none.tools,
        vec![
            "work_clone".to_string(),
            "work_status".to_string(),
            "work_log".to_string(),
            "work_show".to_string(),
            "work_diff".to_string(),
        ],
        "没有共享区写入能力只发 work_clone 与只读版本组，不发写版本组：{:?}",
        none.tools
    );
    // **写版本组才会改共享工作区 / 会话分支**：只读版本组不改任何状态。
    assert!(crate::units::business::versions::api::is_work_tool(
        "work_commit"
    ));
    assert!(
        !book["work_add"].parallel && !book["work_commit"].parallel && !book["work_push"].parallel
    );
}

/// 目的：**工具说明块与原生声明只列这一回合的面**：两条通道的清单都由同一份 `face.allowed` 派生，
///   绝不把总表里别的工具递给模型——工具说明之间会互相点名，点名面外的 id 就是在教模型去撞墙。
///   覆盖两席 × 两通道：单 agent（standard/solo，面里有写工具与共享区动作）与讨论参与者
///   （discuss/discussant，段的 deny 在装配期把 fs-write / shared-write 减掉，面里没有写工具）。
///   判据：① 说明块/声明里**按词**出现的工具 id 都在这份面里；② 面里的每个 id 都被列出来（不漏发）。
#[test]
pub(crate) fn tool_blocks_and_decls_list_only_this_turns_face() {
    use crate::units::business::agentloop::api::{FaceInput, assemble};
    use crate::units::business::agentloop::engine::decls::tool_decls;
    use crate::units::business::residents::api::NoResidents;
    use crate::units::business::session_model::api::{
        SOURCE_AGENT, SOURCE_LOOP, SOURCE_MODULE, SOURCE_WORKSPACE,
    };
    use crate::units::pure::registry_model::api::{DEFAULT_ABILITIES, ToolMode};

    struct Seat {
        label: &'static str,
        loop_id: &'static str,
        role: &'static str,
        profile: &'static str,
        abilities: Vec<String>,
        sources: Vec<String>,
        /// 这一席**该有**的 id（先钉住面本身，下面的通道断言才不是在一个假面上成立）。
        expect: &'static [&'static str],
        /// 这一席**不该有**的 id。
        forbid: &'static [&'static str],
    }
    let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    let seats = vec![
        Seat {
            label: "单 agent（standard/solo）",
            loop_id: "standard",
            role: "solo",
            profile: "single",
            abilities: ids(&DEFAULT_ABILITIES),
            sources: ids(&[SOURCE_AGENT, SOURCE_MODULE, SOURCE_WORKSPACE]),
            expect: &["read", "patch", "shell", "work_commit"],
            forbid: &["say", "submit_report"],
        },
        Seat {
            label: "讨论参与者（discuss/discussant）",
            loop_id: "discuss",
            role: "discussant",
            profile: "collab",
            // 不给 exec：shell 的说明会点名 work_*，那验的就是另一件事了；
            // 写能力照给——discuss 段的 deny 在装配期把它减掉，正是这一席要证的面。
            abilities: ids(&["fs-read", "fs-write", "shared-write"]),
            sources: ids(&[SOURCE_AGENT, SOURCE_MODULE, SOURCE_WORKSPACE, SOURCE_LOOP]),
            expect: &["read", "say", "agree", "leave", "ask"],
            forbid: &["write", "edit", "patch", "delete", "shell", "work_commit"],
        },
    ];

    let shapes = test_decls();
    let prompt = test_prompts();
    let book = test_systools().tools;
    let work = crate::tests::doubles::test_workspace(Arc::new(
        crate::tests::doubles::InMemoryWorkspace::new(),
    ));
    let policy =
        crate::units::business::versions::api::versioned_policy(Arc::clone(&work.versions));
    let params = serde_json::Value::Null;

    for seat in seats {
        let agent = "甲";
        let sb = test_sandbox(agent, &[]);
        let face = assemble(FaceInput {
            loop_id: seat.loop_id,
            role: seat.role,
            agent,
            workspace_name: Some(sb.work_name.as_str()),
            abilities: &seat.abilities,
            open_commands: None,
            profile: seat.profile,
            source_ids: &seat.sources,
            system_tools: &[],
            loops: Some(shapes.loops()),
            modules: &[],
            bench: &sb,
            prompt: &prompt,
            residents: &NoResidents,
            policy: Some(Arc::clone(&policy)),
            workspace_params: &params,
        });
        for id in seat.expect {
            assert!(
                face.allowed.iter().any(|t| t == id),
                "{} 的面该有 {}：{:?}",
                seat.label,
                id,
                face.allowed
            );
        }
        for id in seat.forbid {
            assert!(
                !face.allowed.iter().any(|t| t == id),
                "{} 的面不该有 {}：{:?}",
                seat.label,
                id,
                face.allowed
            );
        }
        // 两条通道共用同一份面，只有模式不同：面由装配机产出，通道只决定它怎么被说给模型。
        for (mode, channel) in [(ToolMode::Standard, "原生"), (ToolMode::Envelope, "信封")] {
            let mut tools = native_member(
                agent,
                Arc::new(InMemorySysIo::new()),
                Vec::new(),
                Default::default(),
                Default::default(),
            )
            .tools
            .expect("成员带工具环境");
            let face_mut = &mut tools.face;
            face_mut.mode = mode;
            face_mut.loop_id = seat.loop_id.to_string();
            face_mut.role = seat.role.to_string();
            face_mut.allowed = face.allowed.clone();
            // 两面都要给：在场性读声明面，这一席准不准读放行面（夹具手工装配，不留默认值）。
            face_mut.declared = face.declared.clone();
            face_mut.modules = face.modules.clone();
            face_mut.with_modules = face.with_modules;
            face_mut.notes = face.notes.clone();
            face_mut.source_ids = seat.sources.clone();
            face_mut.abilities = seat.abilities.clone();
            face_mut.profile = seat.profile.to_string();
            let out_of_face = |text: &str| -> Vec<String> {
                book.keys()
                    .filter(|id| mentions_id(text, id))
                    .filter(|id| !face.declared.contains(*id))
                    .cloned()
                    .collect()
            };
            if mode == ToolMode::Standard {
                let decls = tool_decls(&tools.face);
                assert!(
                    !decls.list.is_empty(),
                    "{} / {} 通道的声明不能为空：{:?}",
                    seat.label,
                    channel,
                    face.allowed
                );
                let text = decls
                    .list
                    .iter()
                    .map(|d| format!("{}\n{}\n{}", d.name, d.description, d.parameters))
                    .collect::<Vec<String>>()
                    .join("\n");
                let leaks = out_of_face(&text);
                assert!(
                    leaks.is_empty(),
                    "{} / {} 通道的声明点名了面外的工具：{:#?}\n面：{:?}",
                    seat.label,
                    channel,
                    leaks,
                    face.allowed
                );
                // 不漏发：面里的每个 id 都该有一条同名声明（这两席都没挂模块，不存在模块限定名）。
                let names: BTreeSet<&str> = decls.list.iter().map(|d| d.name.as_str()).collect();
                for id in &face.declared {
                    assert!(
                        names.contains(id.as_str()),
                        "{} / {} 通道少声明了面里的 {}：{:?}",
                        seat.label,
                        channel,
                        id,
                        names
                    );
                }
            } else {
                let block = tools.turn_block(&tools.face.declared, tools.face.with_modules);
                assert!(
                    !block.is_empty(),
                    "{} / {} 通道的说明块不能为空",
                    seat.label,
                    channel
                );
                // 机制说明是**席的事实**，落在历史之后的回合事实块里；`messages[1]` 只剩恒定内容——
                // 那一格在整段对话之前，随席变一次就让已发出的对话全部重付（见 `MemberTools::seat_note`）。
                let mechanism = tools.prompt.mechanism(seat.role);
                let note = tools.seat_note();
                if !mechanism.trim().is_empty() {
                    assert!(
                        note.contains(mechanism.trim()),
                        "{}：回合事实块没带这一席的机制说明：\n{}",
                        seat.label,
                        note
                    );
                    assert!(
                        !block.contains(mechanism.trim()),
                        "{} / {} 通道的恒定块里混进了随席变的机制说明：\n{}",
                        seat.label,
                        channel,
                        block
                    );
                }
                assert!(
                    note.contains("这一回合能调：") && note.contains(seat.role),
                    "{}：回合事实块要点名这一席与实际能调的面：\n{}",
                    seat.label,
                    note
                );
                assert!(
                    !face.allowed.iter().any(|id| !note.contains(id.as_str())),
                    "{}：回合事实块漏列了这一席能调的工具：{:?}",
                    seat.label,
                    face.allowed
                );
                let leaks = out_of_face(&block);
                assert!(
                    leaks.is_empty(),
                    "{} / {} 通道的说明块点名了面外的工具：{:#?}\n面：{:?}\n说明块：\n{}",
                    seat.label,
                    channel,
                    leaks,
                    face.allowed,
                    block
                );
                // 逐条列出的形态是"单独成行、整行就是这个 id"（`tools_block` 按 `{id}\n说明` 拼）：
                // 按行取比按词扫更严——说明之间会互相点名，按词命中可能是别的工具的说明在提它。
                let mut listed: Vec<&str> = block
                    .lines()
                    .map(str::trim)
                    .filter(|line| face.declared.iter().any(|id| id == line))
                    .collect();
                let mut wanted: Vec<&str> = face.declared.iter().map(String::as_str).collect();
                listed.sort_unstable();
                wanted.sort_unstable();
                assert_eq!(
                    listed, wanted,
                    "{} / {} 通道的说明块列出的工具与这一回合的面不一致：\n{}",
                    seat.label, channel, block
                );
            }
        }
    }
}

/// 目的：**提示词全矩阵**——会话类型 × 沙箱档 × 共享区档 × 模块 × 通道的每一个组合里，
///   模型看到的文本都只点名这一席真能调的工具：身份块（L0）一个工具 id 都不出现，
///   回合事实块 / 原生声明（L1）提到的 id 都在这一席的面里，共享区模式的说法跟着档位走。
///   为什么按矩阵而不是按单点：这类泄露只在**某些组合**里出现——"none 档还看得见 work_*"
///   要 plain 档才成立，"讨论席看得见写工具"要段抑制才成立，"模块说明点名别的模块"要挂模块才成立。
///   判据：① 身份块不含任何工具 id；② 回合文本（说明块或声明）按词提到的 id ⊆ 面；
///   ③ plain 档的面里没有工作台动作，versioned + 有共享区来源的席的面里有；④ 环境块按共享区档说事实。
#[test]
pub(crate) fn prompt_matrix_never_names_a_tool_outside_the_face() {
    use crate::units::business::agentloop::api::{FaceInput, SessionParams, assemble, tool_table};
    use crate::units::business::agentloop::engine::decls::tool_decls;
    use crate::units::business::catalog::modules::api::ModuleManifest;
    use crate::units::business::residents::api::NoResidents;
    use crate::units::business::sandbox::api::GuestOs;
    use crate::units::business::session_model::api::{
        MEETING, PROXY, SOURCE_MODULE, SOURCE_WORKSPACE,
    };
    use crate::units::pure::registry_model::api::{DEFAULT_ABILITIES, ToolMode};

    struct Seat {
        label: String,
        kind: String,
        loop_id: String,
        role: String,
        sources: Vec<String>,
        system_tools: Vec<String>,
        /// 这个类型是不是"整块交给核心代理"（身份用参与者提示词段，不用 agent 身份）。
        seat_system: bool,
    }
    let decls = test_decls();
    let loops = decls.loops();
    // 座次由**真声明**派生：产品表改了，矩阵自动跟着变（不在这里另写一份类型表）。
    let mut seats: Vec<Seat> = Vec::new();
    for kind in [SINGLE, MEETING, PROXY] {
        let spec = decls.spec_of(kind).expect("产品自带的会话类型");
        let phases: Vec<(String, String)> = if spec.flows.is_empty() {
            vec![(spec.loop_id.clone(), spec.role.clone())]
        } else {
            spec.flows
                .iter()
                .map(|flow| {
                    let l = loops.of(flow).expect("类型引用的流程段在册");
                    let role = l.cast.first().expect("流程段有参与者位").role.clone();
                    (flow.clone(), role)
                })
                .collect()
        };
        for (loop_id, role) in phases {
            seats.push(Seat {
                label: format!("{}/{}", loop_id, role),
                kind: kind.to_string(),
                loop_id,
                role,
                sources: spec.sources.clone(),
                system_tools: spec.system_tools.clone(),
                seat_system: spec.auto,
            });
        }
    }
    assert!(
        seats.len() >= 4,
        "矩阵至少要覆盖单机 / 讨论 / 执行 / 代理：{:?}",
        seats.len()
    );

    let product = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // 模块取**产品自带的那一个**（真清单：能力摘要 + 工具用法 + 参数契约），不另造假的说明文本。
    let manifest_text =
        std::fs::read_to_string(product.join("modules").join("render").join("module.yaml"))
            .expect("产品自带的模块清单");
    let render = Module {
        manifest: yaml_serde::from_str::<ModuleManifest>(&manifest_text).expect("模块清单要能解析"),
        root: abs(&["modules", "render"]),
        private: None,
        bundled: true,
    };
    let modules_some = vec![render];
    let modules_none: Vec<Module> = Vec::new();

    let prompt = test_prompts();
    let book = test_systools().tools;
    let work = test_workspace(Arc::new(InMemoryWorkspace::new()));
    let versioned =
        crate::units::business::versions::api::versioned_policy(Arc::clone(&work.versions));
    let plain = crate::units::business::versions::api::shared_policy(Arc::clone(&work.versions));
    let abilities: Vec<String> = DEFAULT_ABILITIES.iter().map(|s| s.to_string()).collect();
    let params = serde_json::Value::Null;
    let mut cells = 0usize;

    for seat in &seats {
        let has_module_source = seat.sources.iter().any(|s| s == SOURCE_MODULE);
        for vm in [false, true] {
            for shared in ["versioned", "plain"] {
                for with_module in [false, true] {
                    if with_module && !has_module_source {
                        continue;
                    }
                    let modules = if with_module {
                        modules_some.clone()
                    } else {
                        modules_none.clone()
                    };
                    for mode in [ToolMode::Standard, ToolMode::Envelope] {
                        cells += 1;
                        let agent = "甲";
                        let dirs: Vec<&str> = if with_module {
                            vec!["render"]
                        } else {
                            Vec::new()
                        };
                        let mut sb = test_sandbox(agent, &dirs);
                        sb.shared_writable = shared == "plain";
                        let denied_shared_write = loops
                            .of(&seat.loop_id)
                            .map(|l| {
                                l.deny.iter().any(|d| {
                                    d == crate::units::business::session_model::api::SHARED_WRITE
                                })
                            })
                            .unwrap_or(false);
                        let policy = if shared == "plain" {
                            Arc::clone(&plain)
                        } else {
                            Arc::clone(&versioned)
                        };
                        let face = assemble(FaceInput {
                            loop_id: &seat.loop_id,
                            role: &seat.role,
                            agent,
                            workspace_name: Some(sb.work_name.as_str()),
                            abilities: &abilities,
                            open_commands: None,
                            profile: &seat.kind,
                            source_ids: &seat.sources,
                            system_tools: &seat.system_tools,
                            loops: Some(loops),
                            modules: &modules,
                            bench: &sb,
                            prompt: &prompt,
                            residents: &NoResidents,
                            policy: Some(policy),
                            workspace_params: &params,
                        });
                        let cell = format!(
                            "{} / {} / {} / {} / {}",
                            seat.label,
                            if vm { "guest" } else { "本机" },
                            shared,
                            if with_module {
                                "挂模块"
                            } else {
                                "无模块"
                            },
                            if mode == ToolMode::Standard {
                                "原生"
                            } else {
                                "信封"
                            }
                        );
                        assert!(!face.allowed.is_empty(), "{}：面不该是空的", cell);
                        // ③ 共享区动作只随版本化档发：plain 档（含 --no-sandbox）一个都不该有。
                        let work_ids: Vec<&String> = face
                            .allowed
                            .iter()
                            .filter(|id| crate::units::business::versions::api::is_work_tool(id))
                            .collect();
                        let write_ids: Vec<&String> = work_ids
                            .iter()
                            .filter(|id| {
                                !crate::units::business::workbench::api::VERSION_READ_TOOLS
                                    .contains(&id.as_str())
                            })
                            .copied()
                            .collect();
                        if shared == "plain" {
                            assert!(
                                work_ids.is_empty(),
                                "{}：plain 档的面里还有版本工具 {:?}",
                                cell,
                                work_ids
                            );
                        } else if seat.sources.iter().any(|s| s == SOURCE_WORKSPACE) {
                            if denied_shared_write {
                                // 段把共享区写入抑制掉：写版本组一个都不该在；只读版本组照发（讨论也要看状态 / 历史）。
                                assert!(
                                    write_ids.is_empty(),
                                    "{}：这一段抑制了共享区写入，面里不该有写版本组 {:?}",
                                    cell,
                                    write_ids
                                );
                                assert!(
                                    !work_ids.is_empty(),
                                    "{}：只读版本组该照发 {:?}",
                                    cell,
                                    face.allowed
                                );
                            } else {
                                assert!(
                                    !write_ids.is_empty(),
                                    "{}：版本化档 + 有共享区来源的席该拿到写版本组：{:?}",
                                    cell,
                                    face.allowed
                                );
                            }
                        }

                        // 身份块：L0 只写整场会话不变的事实，一个工具 id 都不该出现。
                        let mut p = SessionParams::from_workspace(
                            agent,
                            &sb,
                            &modules,
                            &seat.loop_id,
                            &seat.role,
                        );
                        p.shared_writable = sb.shared_writable;
                        p.tools_this_turn = face.declared.clone();
                        if vm {
                            p.guest = Some(GuestOs::Linux);
                        }
                        if seat.seat_system {
                            p.seat_system = Some(Segment::ProxySystem);
                        }
                        let identity = p.identity(&prompt, mode);
                        // ④ 环境块按**事实**说共享区：直写档不能说成只读主副本。
                        if shared == "plain" {
                            assert!(
                                identity.contains("唯一树"),
                                "{}：直写档的环境块没说清共享区可写：{}",
                                cell,
                                identity
                            );
                        } else {
                            assert!(
                                identity.contains("主副本"),
                                "{}：只读档的环境块没说清共享区只读：{}",
                                cell,
                                identity
                            );
                        }
                        let mut known: Vec<String> = book.keys().cloned().collect();
                        for m in &modules {
                            for tool in m.manifest.tools.keys() {
                                known.push(format!("{}.{}", m.manifest.id, tool));
                            }
                        }
                        let named = |text: &str, only_outside: bool| -> Vec<String> {
                            known
                                .iter()
                                .filter(|id| mentions_id(text, id))
                                .filter(|id| !only_outside || !face.declared.contains(id))
                                .cloned()
                                .collect()
                        };
                        let in_identity = named(&identity, false);
                        assert!(
                            in_identity.is_empty(),
                            "{}：身份块（L0）点了工具名，这些会漏给拿不到它的那一席：{:#?}\n{}",
                            cell,
                            in_identity,
                            identity
                        );

                        // 回合事实块 / 原生声明：这一回合的文本，提到的 id 必须都在面里。
                        let mut tools = native_member(
                            agent,
                            Arc::new(InMemorySysIo::new()),
                            Vec::new(),
                            Default::default(),
                            Default::default(),
                        )
                        .tools
                        .expect("成员带工具环境");
                        {
                            let f = &mut tools.face;
                            f.mode = mode;
                            f.loop_id = seat.loop_id.clone();
                            f.role = seat.role.clone();
                            f.allowed = face.allowed.clone();
                            f.declared = face.declared.clone();
                            f.modules = tool_table(&modules);
                            f.with_modules = face.with_modules;
                            f.notes = test_notes(&sb, &modules);
                            f.bench = sb.clone();
                            f.builtin_tools = book.clone();
                            f.source_ids = seat.sources.clone();
                            f.system_tools = seat.system_tools.clone();
                            f.abilities = abilities.clone();
                            f.profile = seat.kind.clone();
                            f.tools_this_turn = prompt
                                .text(crate::units::business::prompt::api::Segment::ToolsThisTurn)
                                .to_string();
                        }
                        // 两条通道的 L1 都要真的渲染：原生通道过去的矩阵只渲声明槽，
                        // patch 传输说明与模块参数从未进过任何断言（调用写法与通道不匹配也测不出来）。
                        let block = tools.turn_block(&tools.face.declared, tools.face.with_modules);
                        let text = if mode == ToolMode::Standard {
                            let decls = tool_decls(&tools.face);
                            assert!(!decls.list.is_empty(), "{}：原生声明不能为空", cell);
                            let mut text = decls
                                .list
                                .iter()
                                .map(|d| format!("{}\n{}\n{}", d.name, d.description, d.parameters))
                                .collect::<Vec<String>>()
                                .join("\n");
                            let has_patch = tools
                                .face
                                .declared
                                .iter()
                                .any(|id| id == crate::units::pure::tool_names::api::PATCH);
                            if !block.is_empty() {
                                if has_patch {
                                    assert!(
                                        block.contains("body 参数"),
                                        "{}：原生通道拿到 patch 却没教它把正文写进 body：\n{}",
                                        cell,
                                        block
                                    );
                                    assert!(
                                        !block.contains("信封之后"),
                                        "{}：原生通道的 patch 传输说明用了信封写法：\n{}",
                                        cell,
                                        block
                                    );
                                }
                                text.push('\n');
                                text.push_str(&block);
                            } else {
                                assert!(!has_patch, "{}：原生通道有 patch 却没有回合说明块", cell);
                            }
                            text
                        } else {
                            assert!(!block.is_empty(), "{}：信封通道的说明块不能为空", cell);
                            if tools
                                .face
                                .declared
                                .iter()
                                .any(|id| id == crate::units::pure::tool_names::api::PATCH)
                            {
                                assert!(
                                    block.contains("信封之后"),
                                    "{}：信封通道的 patch 传输说明没教它把正文跟在信封之后：\n{}",
                                    cell,
                                    block
                                );
                                assert!(
                                    !block.contains("body 参数"),
                                    "{}：信封通道的 patch 传输说明混进了原生的 body 写法：\n{}",
                                    cell,
                                    block
                                );
                            }
                            block
                        };
                        let leaks = named(&text, true);
                        assert!(
                            leaks.is_empty(),
                            "{}：这一回合的文本点名了面外的工具：{:#?}\n面：{:?}\n文本：\n{}",
                            cell,
                            leaks,
                            face.allowed,
                            text
                        );
                    }
                }
            }
        }
    }
    assert!(cells >= 40, "矩阵格数太少，维度没跑全：{}", cells);
}

/// 目的：显式开放模式覆盖来源声明：精确 id、前缀 `*` 与全量 `*` 都按目录命中，声明面与放行面一致。
#[test]
fn open_commands_override_sources_and_match_patterns() {
    use crate::units::business::agentloop::api::{FaceInput, assemble};
    use crate::units::business::residents::api::NoResidents;
    let prompt = crate::tests::doubles::test_prompt();
    let sb = test_sandbox("甲", &[]);
    let params = serde_json::Value::Null;
    let open = vec![
        "read".to_string(),
        "set_settings".to_string(),
        "work_*".to_string(),
    ];
    let face = assemble(FaceInput {
        loop_id: "standard",
        role: "solo",
        agent: "甲",
        workspace_name: None,
        abilities: &[],
        open_commands: Some(&open),
        profile: "single",
        source_ids: &[],
        system_tools: &[],
        loops: None,
        modules: &[],
        bench: &sb,
        prompt: &*prompt,
        residents: &NoResidents,
        policy: None,
        workspace_params: &params,
    });
    for id in ["read", "set_settings", "work_commit", "work_status"] {
        assert!(
            face.allowed.iter().any(|x| x == id),
            "开放配置应命中 {}：{:?}",
            id,
            face.allowed
        );
    }
    for id in ["write", "shell", "upsert_provider"] {
        assert!(
            !face.allowed.iter().any(|x| x == id),
            "未开放的 {} 不应出现：{:?}",
            id,
            face.allowed
        );
    }
    assert_eq!(face.allowed, face.declared);
    let none: Vec<String> = Vec::new();
    let empty = assemble(FaceInput {
        loop_id: "standard",
        role: "solo",
        agent: "甲",
        workspace_name: None,
        abilities: &[],
        open_commands: Some(&none),
        profile: "single",
        source_ids: &[],
        system_tools: &[],
        loops: None,
        modules: &[],
        bench: &sb,
        prompt: &*prompt,
        residents: &NoResidents,
        policy: None,
        workspace_params: &params,
    });
    assert!(empty.allowed.is_empty(), "空开放列表 = 全部关闭");
}
