//! 目的：钉工具循环无调用上限、信封/原生通道边界、批次预算与模块工具说明。
//! 管：拒绝未声明/书外工具、无调用上限、信封通道原生调用失败行、预算耗尽不执行、模块工具参数与服务参数。
//! 不管：工具面发放（face.rs）。
//! 联动：src/units/business/tools/、session 事实。

use super::super::builders::*;
use super::super::prelude::*;
use crate::units::business::agentloop::api::{Planned, run_batch};
use crate::units::business::session_model::api::SINGLE;

#[test]
pub(crate) fn tool_loop_rejects_undeclared_tool() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: String::new(),
        ok: true,
    });
    let mut m = member_with_tools(
        "m0",
        vec![
            "{\"type\":\"tool\",\"name\":\"nope\",\"args\":{}}".into(),
            "{\"type\":\"say\",\"text\":\"完成\"}".into(),
        ],
        Arc::clone(&runner),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    assert!(
        runner.calls.lock().expect("锁").is_empty(),
        "未声明的工具绝不落进程"
    );
    assert_eq!(exec.reports.get("m0").map(|s| s.as_str()), Some("完成"));
    let trace = exec.traces.get("m0").expect("工具调用应入册");
    assert!(
        trace.iter().any(|v| v.output.contains("没有工具 nope")),
        "{:?}",
        trace.iter().map(|v| &v.output).collect::<Vec<_>>()
    );
}

/// 目的：系统工具册里、但不在本回合工具面的工具（如 compact）必须按越权拒绝，不能落进模块工具兜底。
#[test]
pub(crate) fn tool_loop_refuses_book_only_tools_not_in_the_face() {
    let mut m = member_with_tools(
        "m0",
        vec![
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{}}".into(),
            "{\"type\":\"say\",\"text\":\"完成\"}".into(),
        ],
        Arc::new(SilentRunner),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    let trace = exec.traces.get("m0").expect("工具调用应入册");
    assert!(
        trace.iter().any(|v| v.output.contains("没有工具 compact")),
        "册里但不在工具面的工具该按越权拒绝：{:?}",
        trace.iter().map(|v| &v.output).collect::<Vec<_>>()
    );
    assert!(
        !trace.iter().any(|v| v.output.contains("缺少必填参数")),
        "越权拒绝不该先走参数校验：{:?}",
        trace.iter().map(|v| &v.output).collect::<Vec<_>>()
    );
}

#[test]
pub(crate) fn tool_loop_has_no_call_cap() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "r".into(),
        ok: true,
    });
    const N: usize = 10; // 远大于任何合理上限：证明没有调用次数上限
    let mut script: Vec<String> = (0..N).map(|_| TOOL_CALL.to_string()).collect();
    script.push("{\"type\":\"say\",\"text\":\"最终回报\"}".into());
    let mut m = member_with_tools("m0", script, Arc::clone(&runner));
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "任务", &prompts);
    assert_eq!(
        runner.calls.lock().expect("锁").len(),
        N,
        "几次调用就几次（没有封顶）"
    );
    assert_eq!(
        exec.reports.get("m0").map(|s| s.as_str()),
        Some("最终回报"),
        "模型给出 say 才收尾"
    );
}

/// 目的：信封通道里供应商返回原生 tool_calls 时**不执行**，但要落一条失败工具行 + 日志，
///   不能静默丢成“正文停在冒号”（真实会话里用户看到的就是这个）。
#[test]
pub(crate) fn envelope_mode_native_calls_become_a_failed_tool_line() {
    let io = Arc::new(MemoryFiles::new());
    let gateway = NativeCallGateway {
        name: "tool_search".to_string(),
        args_json: serde_json::json!({ "query": "shell" }).to_string(),
        raw: "先确认一下：".to_string(),
    };
    let mut core = core_with_io_gateway(vec![module_of("a")], gateway, Arc::clone(&io));
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "继续",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let views: Vec<_> = events
        .iter()
        .flat_map(|e| match e {
            SessionEvent::Transcript(ls) => {
                ls.iter().filter_map(|l| l.tool.clone()).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(views.len(), 1, "{:?}", views);
    assert_eq!(views[0].name, "tool_search");
    assert!(!views[0].ok, "通道错位不能算成功");
    assert!(
        views[0].output.contains("原生工具调用"),
        "必须把通道错位说清楚：{}",
        views[0].output
    );
    assert!(
        !views[0].output.contains("你好"),
        "没有执行就不该有读取结果：{}",
        views[0].output
    );
    let h = core.single_history(&sid).unwrap();
    assert!(
        h.iter()
            .any(|m| m.role == "user" && m.content.contains("原生工具调用")),
        "失败工具行也要回注上下文，模型才知道换信封重发"
    );
}

/// 目的：剩余上下文连最小回执都放不下时，run_batch 必须在执行前整批失败——shell 绝不产生副作用。
#[test]
pub(crate) fn exhausted_budget_skips_the_whole_batch() {
    let runner = Arc::new(RecordingRunner {
        calls: Mutex::new(Vec::new()),
        out: "不该跑".into(),
        ok: true,
    });
    let mut wt = member_with_tools("m0", Vec::new(), Arc::clone(&runner));
    let mut tools = wt.tools.take().expect("工具面");
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = vec![
        Planned::new(
            Some("m0".to_string()),
            "scan".to_string(),
            "{\"pattern\":\"x\"}".to_string(),
        ),
        Planned::new(
            None,
            "shell".to_string(),
            "{\"command\":\"echo hi\"}".to_string(),
        ),
    ];
    let budget = crate::units::business::tools::api::ResultBudget::for_batch(20_000, 19_800, 2);
    assert!(budget.exhausted(), "构造前提：预算已枯竭");
    let done = run_batch(&mut tools, &plan, None, &cancel, budget);
    assert_eq!(done.len(), 2, "每个调用都要有回执");
    for (_, outcome, _) in &done {
        assert!(!outcome.ok);
        assert!(
            outcome.output.contains("上下文剩余不足") && outcome.output.contains("没有执行"),
            "{}",
            outcome.output
        );
    }
    assert!(
        runner.calls.lock().expect("锁").is_empty(),
        "预检失败不得落进程"
    );
}

#[test]
pub(crate) fn module_and_service_params_share_one_header() {
    let mut m = module_of("m0");
    m.manifest.tools.insert(
        "scan".to_string(),
        decl_with(
            "python tools/scan.py",
            "keyword: {type: string, required: true}\n",
        ),
    );
    let service_sections = vec!["- m0.svc.echo\nx（integer，必填）".to_string()];
    let notes = crate::units::business::tools::api::tool_notes(
        &test_prompts(),
        std::slice::from_ref(&m),
        &service_sections,
    );
    let block = &notes.module_tool_params;
    assert_eq!(
        block.matches("【模块工具参数】").count(),
        1,
        "静态模块参数与服务参数只能共用一个标题：{}",
        block
    );
    assert!(block.contains("m0.scan"), "{}", block);
    assert!(block.contains("m0.svc.echo"), "{}", block);
    assert!(
        !block.contains("都没声明参数"),
        "有参数时不能出现空态文案：{}",
        block
    );

    // 只有服务参数时同样只出现一个标题，也不能退回"没声明参数"的空态。
    let only_service =
        crate::units::business::tools::api::tool_notes(&test_prompts(), &[], &service_sections);
    assert_eq!(
        only_service
            .module_tool_params
            .matches("【模块工具参数】")
            .count(),
        1,
        "{}",
        only_service.module_tool_params
    );
    assert!(
        !only_service.module_tool_params.contains("都没声明参数"),
        "{}",
        only_service.module_tool_params
    );
}

#[test]
pub(crate) fn service_ops_are_scoped_to_the_agent_module_face() {
    use crate::units::business::agentloop::api::{ServiceOp, service_ops_for_modules};
    let op = |tool: &str| ServiceOp {
        tool: tool.to_string(),
        service: "svc".to_string(),
        op: tool.to_string(),
        description: String::new(),
        parameters: None,
    };
    let started = BTreeMap::from([
        ("m0".to_string(), vec![op("svc.echo")]),
        ("other".to_string(), vec![op("svc.echo")]),
    ]);
    let filtered = service_ops_for_modules(started, &[module_of("m0")]);
    assert_eq!(
        filtered.keys().cloned().collect::<Vec<_>>(),
        vec!["m0".to_string()],
        "未分配模块的服务不能进提示词"
    );
    assert_eq!(filtered["m0"].len(), 1);
}
