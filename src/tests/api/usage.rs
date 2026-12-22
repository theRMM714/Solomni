//! 目的：上下文用量逐次上报与累计——每次模型调用返回即发 Usage、同回复多工具调用只记一次、生成中的累计视图、估算与中断/失败语义、行归属与 fork 重建。
//! 管：多轮不同 usage 的时序、工具执行前上报、一回复多工具调用、估算、停止/失败不重报旧值、生成中 usage_totals、约定文档行号、fork 前缀的 last_usage 与重建。
//! 不管：压缩阈值（compaction.rs）、会话视图其它字段（session.rs）、前端事件吸收（web 冒烟）。
//! 联动：src/units/business/agentloop/engine/{round,driver}.rs、turn/turn/service/{turn,store}.rs、session_ops/service/views.rs。

use super::super::doubles::{
    core_with_history_gateway, core_with_io_gateway, core_with_workspace, gw,
};
use super::super::prelude::*;
use super::super::single_work;
use crate::presentation::faces::Faces;
use crate::units::business::llm::api::TokenUsage;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult, Handle};
use crate::units::business::session_model::api::SINGLE;
use crate::units::business::transcript::api::{Content, LineView};
use crate::units::business::turn::turn::api::{Events, Output};
use std::collections::VecDeque;
use std::sync::Condvar;
use std::time::Instant;

/// 目的：测试用的可控闸：工作线程走到某一步时通知 / 等测试放行（观察生成中的用量视图）。
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    fn new() -> Arc<Gate> {
        Arc::new(Gate::default())
    }

    fn open(&self) {
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        *g = true;
        self.cv.notify_all();
    }

    fn wait(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        while !*g {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (guard, _) = self
                .cv
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner());
            g = guard;
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Ok,
    Fail,
    Cancelled,
}

/// 目的：脚本里的一次模型调用：回哪段原文、报什么 usage、是完整 / 失败 / 被停，以及要在这一调用上等哪道闸。
#[derive(Clone)]
struct Step {
    raw: String,
    usage: Option<TokenUsage>,
    flow: Flow,
    entered: Option<Arc<Gate>>,
    gate: Option<Arc<Gate>>,
}

impl Step {
    fn ok(raw: impl Into<String>, usage: Option<TokenUsage>) -> Step {
        Step {
            raw: raw.into(),
            usage,
            flow: Flow::Ok,
            entered: None,
            gate: None,
        }
    }

    fn fail() -> Step {
        Step {
            raw: String::new(),
            usage: None,
            flow: Flow::Fail,
            entered: None,
            gate: None,
        }
    }

    fn cancelled(raw: impl Into<String>) -> Step {
        Step {
            raw: raw.into(),
            usage: None,
            flow: Flow::Cancelled,
            entered: None,
            gate: None,
        }
    }

    /// 进入这次 complete 时通知外面的测试（确认已经走到第 N 次调用）。
    fn when_entered(mut self, gate: Arc<Gate>) -> Step {
        self.entered = Some(gate);
        self
    }

    /// 进入这次 complete 后停在这道闸上，直到测试放行（模拟长生成 / 工具执行的观察窗口）。
    fn blocked_by(mut self, gate: Arc<Gate>) -> Step {
        self.gate = Some(gate);
        self
    }
}

/// 目的：按脚本逐次回放、带逐次 usage 的测试网关；每次 complete 开头记下事件台里已有的 Usage 条数。
#[derive(Clone)]
struct StepGateway {
    steps: Arc<Mutex<VecDeque<Step>>>,
    bus: Arc<Mutex<Option<Arc<dyn Events>>>>,
    usages_at_call_start: Arc<Mutex<Vec<usize>>>,
}

impl StepGateway {
    fn new(steps: Vec<Step>) -> StepGateway {
        StepGateway {
            steps: Arc::new(Mutex::new(steps.into())),
            bus: Arc::new(Mutex::new(None)),
            usages_at_call_start: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn attach(&self, bus: Arc<dyn Events>) {
        *self.bus.lock().unwrap_or_else(|e| e.into_inner()) = Some(bus);
    }

    fn usages_at_call_start(&self) -> Vec<usize> {
        self.usages_at_call_start
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

struct StepChat {
    gw: StepGateway,
}

impl Chat for StepChat {
    fn complete(
        &mut self,
        _messages: &[Msg],
        _opts: CompleteOpts<'_>,
        _on: &mut dyn FnMut(Chunk) -> bool,
    ) -> Completion {
        let seen = match self
            .gw
            .bus
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            Some(bus) => {
                let (lines, _, _) = bus.snapshot(None, 0);
                lines
                    .iter()
                    .flat_map(|l| l.events.iter())
                    .filter(|e| matches!(e, SessionEvent::Usage { .. }))
                    .count()
            }
            None => 0,
        };
        self.gw
            .usages_at_call_start
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(seen);
        let step = self
            .gw
            .steps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .unwrap_or_else(|| Step::ok("{\"type\":\"say\",\"text\":\"（脚本用尽）\"}", None));
        if let Some(g) = &step.entered {
            g.open();
        }
        if let Some(g) = &step.gate {
            assert!(g.wait(Duration::from_secs(20)), "测试闸等待超时");
        }
        match step.flow {
            Flow::Ok => Completion {
                raw: step.raw,
                reasoning: String::new(),
                finish: String::new(),
                calls: Vec::new(),
                error: None,
                cancelled: false,
                usage: step.usage,
            },
            Flow::Fail => Completion::failure("模型调用失败：用法测试注入"),
            Flow::Cancelled => Completion {
                raw: step.raw,
                reasoning: String::new(),
                finish: String::new(),
                calls: Vec::new(),
                error: None,
                cancelled: true,
                usage: step.usage,
            },
        }
    }
}

impl ChatGateway for StepGateway {
    fn probe_tools(
        &self,
        _c: &Channel,
    ) -> Result<crate::units::business::llm::api::ProbeOutcome, String> {
        Err("脚本替身没有真实供应商，测不了工具调用支持".to_string())
    }

    fn member_channel(&self, _c: &Channel, _id: &str) -> BoxedChat {
        Box::new(StepChat { gw: self.clone() })
    }

    fn core_channel(&self, _c: &Channel) -> BoxedChat {
        Box::new(StepChat { gw: self.clone() })
    }
}

/// 目的：把脚本网关 + 内存文件系统装成可观察事件台的核心手柄。
fn spawn_step(gateway: StepGateway, io: Arc<InMemorySysIo>) -> (Handle, Faces) {
    let handle = Handle::spawn(core_with_io_gateway(
        vec![module_of("a")],
        gateway.clone(),
        io,
    ))
    .expect("起核心线程");
    gateway.attach(handle.events());
    let faces = Faces::from_handle(&handle);
    (handle, faces)
}

fn events_since(handle: &Handle, sid: &str, since: u64) -> Vec<SessionEvent> {
    let (lines, _, _) = handle.events().snapshot(Some(sid), since);
    lines.into_iter().flat_map(|l| l.events).collect()
}

fn usage_facts(events: &[SessionEvent]) -> Vec<(u64, u64, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Usage { usage, line } => Some((usage.total_tokens, *line, usage.exact)),
            _ => None,
        })
        .collect()
}

fn lines_of(events: &[SessionEvent]) -> Vec<LineView> {
    events
        .iter()
        .flat_map(|e| match e {
            SessionEvent::Transcript(ls) => ls.clone(),
            _ => Vec::new(),
        })
        .collect()
}

fn views_of(faces: &Faces) -> Vec<crate::units::business::session_ops::api::SessionView> {
    faces
        .session_ops
        .session_views(&faces.history.list().expect("列表"))
        .expect("视图")
}

fn read_tool_call(path: &str) -> String {
    serde_json::json!({"type": "tool", "name": "read", "args": {"path": path}}).to_string()
}

fn say_call(text: &str) -> String {
    serde_json::json!({"type": "say", "text": text}).to_string()
}

/// 目的：多轮工具循环里每次模型调用返回就上报；第一轮 Usage 早于工具执行，且第二次 complete 开始时已在事件台。
#[test]
fn usage_is_reported_per_call_at_stream_end_before_tools_run() {
    let io = Arc::new(InMemorySysIo::new());
    let note = s(&["default", "trees", "w", "a", "note.txt"]);
    io.seed(&["default", "trees", "w", "a", "note.txt"], "内容一行\n");
    // 让 read 睡 3 秒：第一轮 Usage 若在工具执行前发出，应在这段窗口里单独出现。
    io.slow_file(&["default", "trees", "w", "a", "note.txt"], 3000);
    let u1 = TokenUsage::new(100, 10, Some(110));
    let u2 = TokenUsage::new(220, 20, Some(240));
    let gateway = StepGateway::new(vec![
        Step::ok(read_tool_call(&note), Some(u1)),
        Step::ok(say_call("读完"), Some(u2)),
    ]);
    let (handle, faces) = spawn_step(gateway.clone(), Arc::clone(&io));
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;
    let (_, base, _) = handle.events().snapshot(Some(&sid), 0);
    let worker = {
        let turn = Arc::clone(&faces.turn);
        let sid = sid.clone();
        std::thread::spawn(move || turn.say(&sid, "读一下", Output::Stream))
    };

    // 工具还在睡时轮询事件台：第一轮 Usage 出现了，而工具行 / tool_call 都还没出现。
    let mut first: Option<Vec<SessionEvent>> = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let seen = events_since(&handle, &sid, base);
        if seen.iter().any(|e| matches!(e, SessionEvent::Usage { .. })) {
            first = Some(seen);
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let seen = first.expect("工具执行期间第一轮 Usage 就该出现（不是等整回合结束）");
    assert!(
        seen.iter()
            .any(|e| matches!(e, SessionEvent::Usage { usage, .. } if usage.total_tokens == 110)),
        "窗口里看到的是第一轮 110 的 Usage：{seen:?}"
    );
    assert!(
        !seen.iter().any(|e| matches!(
            e,
            SessionEvent::Transcript(ls) if ls.iter().any(|l| l.tool.is_some())
        )),
        "工具行（工具执行完才落）还不该出现：{seen:?}"
    );
    assert!(
        !seen.iter().any(|e| matches!(e, SessionEvent::ToolCall(_))),
        "工具调用回调也在工具跑完之后：{seen:?}"
    );

    worker.join().expect("生成线程").expect("记一笔");
    let all = events_since(&handle, &sid, base);
    let usages = usage_facts(&all);
    assert_eq!(usages.len(), 2, "两轮各报一次：{usages:?}");
    assert_eq!(usages[0].0, 110);
    assert_eq!(usages[1].0, 240);
    assert!(usages.iter().all(|u| u.2), "供应商报的是精确用量");

    let lines = lines_of(&all);
    let tool_line = lines
        .iter()
        .find(|l| l.tool.is_some())
        .expect("第一轮工具行");
    let final_line = lines.iter().find(|l| l.kind == "msg").expect("答复行");
    assert_eq!(usages[0].1, tool_line.id, "第一轮 Usage 跟该回复首行");
    assert_eq!(usages[1].1, final_line.id, "第二轮 Usage 跟答复行");
    let usage_pos: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, SessionEvent::Usage { .. }))
        .map(|(i, _)| i)
        .collect();
    let tool_pos = all
        .iter()
        .position(
            |e| matches!(e, SessionEvent::Transcript(ls) if ls.iter().any(|l| l.tool.is_some())),
        )
        .expect("工具行事件");
    let final_pos = all
        .iter()
        .position(
            |e| matches!(e, SessionEvent::Transcript(ls) if ls.iter().any(|l| l.kind == "msg")),
        )
        .expect("答复行事件");
    assert!(usage_pos[0] < tool_pos, "第一轮 Usage 必须早于工具行");
    assert!(tool_pos < usage_pos[1], "第一轮工具执行后才发起第二次调用");
    assert!(
        usage_pos[1] < final_pos,
        "第二轮 Usage 也早于该条答复的落行"
    );
    assert_eq!(
        gateway.usages_at_call_start(),
        vec![0, 1],
        "第一次 complete 时事件台没有 Usage；第二次 complete 时第一轮的已发"
    );

    let views = views_of(&faces);
    let v = views.iter().find(|v| v.sid == sid).expect("会话在视图里");
    assert!(!v.running);
    let ctx = v.context.expect("会话有上下文用量");
    assert_eq!(ctx.total_tokens, 240, "最近一次调用 = 最后一次");
    assert_eq!(ctx.prompt_tokens, 220);
    assert_eq!(v.usage_totals.calls, 2, "两次模型调用各记一次");
    assert_eq!(v.usage_totals.prompt, 320);
    assert_eq!(v.usage_totals.completion, 30);
    let (meta, events) = faces.history.open(&sid).expect("读流水");
    assert_eq!(meta.usage_totals, v.usage_totals, "回合末与 meta 一致");
    let last = Content::of_events(&events)
        .last_usage()
        .expect("读回最后一条用量");
    assert_eq!(last.total_tokens, 240);
}

/// 目的：同一回复里的多个工具调用共用一份 usage——只发一次 Usage、只累计一次，工具行照常各占一行。
#[test]
fn one_reply_with_many_tool_calls_reports_and_counts_once() {
    let io = Arc::new(InMemorySysIo::new());
    let p1 = s(&["default", "trees", "w", "a", "one.txt"]);
    let p2 = s(&["default", "trees", "w", "a", "two.txt"]);
    io.seed(&["default", "trees", "w", "a", "one.txt"], "一\n");
    io.seed(&["default", "trees", "w", "a", "two.txt"], "二\n");
    let u1 = TokenUsage::new(100, 10, Some(110));
    let u2 = TokenUsage::new(200, 20, Some(220));
    let many = serde_json::json!({"type": "tool", "calls": [
        {"name": "read", "args": {"path": p1}},
        {"name": "read", "args": {"path": p2}}
    ]})
    .to_string();
    let gateway = StepGateway::new(vec![
        Step::ok(many, Some(u1)),
        Step::ok(say_call("读完两处"), Some(u2)),
    ]);
    let (handle, faces) = spawn_step(gateway.clone(), io);
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;
    let (_, base, _) = handle.events().snapshot(Some(&sid), 0);
    faces
        .turn
        .say(&sid, "读两处", Output::Final)
        .expect("跑完两轮");
    let all = events_since(&handle, &sid, base);
    let usages = usage_facts(&all);
    assert_eq!(
        usages.len(),
        2,
        "一次调用一个 Usage（不是每个工具行一个）：{usages:?}"
    );
    assert_eq!(usages[0].0, 110);
    assert_eq!(usages[1].0, 220);
    let lines = lines_of(&all);
    let tool_ids: Vec<u64> = lines
        .iter()
        .filter(|l| l.tool.is_some())
        .map(|l| l.id)
        .collect();
    assert_eq!(tool_ids.len(), 2, "两个调用各成一条工具行");
    assert_eq!(usages[0].1, tool_ids[0], "同回复的 Usage 跟首条工具行");
    let views = views_of(&faces);
    let v = views.iter().find(|v| v.sid == sid).expect("会话在视图里");
    assert_eq!(
        v.usage_totals.calls, 2,
        "一轮两工具调用只记一次调用：{:?}",
        v.usage_totals
    );
    assert_eq!(v.usage_totals.prompt, 300, "输入不按工具调用重复");
    assert_eq!(v.usage_totals.completion, 30);
    let (meta, _) = faces.history.open(&sid).expect("读流水");
    assert_eq!(meta.usage_totals, v.usage_totals);
}

/// 目的：供应商没报 usage 时每条完整回复按发送视图字符估算——逐次一条、标估算、不计入累计。
#[test]
fn missing_provider_usage_falls_back_to_per_call_estimate_without_touching_totals() {
    let io = Arc::new(InMemorySysIo::new());
    let note = s(&["default", "trees", "w", "a", "note.txt"]);
    io.seed(
        &["default", "trees", "w", "a", "note.txt"],
        "这一行内容用来让估算变大一些\n",
    );
    let gateway = StepGateway::new(vec![
        Step::ok(read_tool_call(&note), None),
        Step::ok(say_call("读完了"), None),
    ]);
    let (handle, faces) = spawn_step(gateway, io);
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;
    let (_, base, _) = handle.events().snapshot(Some(&sid), 0);
    faces
        .turn
        .say(&sid, "读一下", Output::Final)
        .expect("跑完两轮");
    let all = events_since(&handle, &sid, base);
    let usages = usage_facts(&all);
    assert_eq!(usages.len(), 2, "每轮一条估算：{usages:?}");
    assert!(usages.iter().all(|u| !u.2), "没报 usage 的标成估算");
    assert!(
        usages[0].0 > 0 && usages[1].0 > usages[0].0,
        "第二轮多了工具结果，估算应更大：{usages:?}"
    );
    let views = views_of(&faces);
    let v = views.iter().find(|v| v.sid == sid).expect("会话在视图里");
    assert_eq!(v.usage_totals.calls, 0, "估算不进累计");
    assert_eq!(v.usage_totals.prompt, 0);
    let ctx = v.context.expect("有估算上下文用量");
    assert!(!ctx.exact);
    assert_eq!(ctx.total_tokens, usages[1].0, "最近一次调用 = 末条估算");
    let (meta, _) = faces.history.open(&sid).expect("读流水");
    assert_eq!(meta.usage_totals.calls, 0);
}

/// 目的：中断 / 失败不发新 Usage、不重报旧值、不重复累计；之后成功调用仍照常逐次上报。
#[test]
fn interrupted_or_failed_calls_never_reemit_the_previous_usage() {
    let u1 = TokenUsage::new(100, 10, Some(110));
    let u3 = TokenUsage::new(300, 30, Some(330));
    let gateway = StepGateway::new(vec![
        Step::ok(say_call("第一次完成"), Some(u1)),
        Step::cancelled("被停下的半句"),
        Step::fail(),
        Step::ok(say_call("恢复后完成"), Some(u3)),
    ]);
    let (handle, faces) = spawn_step(gateway, Arc::new(InMemorySysIo::new()));
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;

    let mut since = handle.events().snapshot(Some(&sid), 0).1;
    faces
        .turn
        .say(&sid, "第一次", Output::Final)
        .expect("第一回合");
    let ev1 = events_since(&handle, &sid, since);
    assert_eq!(usage_facts(&ev1).len(), 1, "第一回合成功：一条精确用量");
    assert_eq!(usage_facts(&ev1)[0].0, 110);
    since = handle.events().snapshot(Some(&sid), 0).1;

    faces
        .turn
        .say(&sid, "第二次", Output::Final)
        .expect("被停也算正常收尾");
    let ev2 = events_since(&handle, &sid, since);
    assert!(
        usage_facts(&ev2).is_empty(),
        "被停的调用不重报上一次的用量：{:?}",
        usage_facts(&ev2)
    );
    assert!(
        ev2.iter()
            .any(|e| matches!(e, SessionEvent::Transcript(ls) if ls.iter().any(|l| l.cut))),
        "已经流出来的半句仍然留档（cut 行）"
    );
    let v = views_of(&faces)
        .into_iter()
        .find(|v| v.sid == sid)
        .expect("视图");
    assert_eq!(v.context.expect("沿用上一次完整调用").total_tokens, 110);
    assert_eq!(v.usage_totals.calls, 1, "被停的调用不计累计");
    since = handle.events().snapshot(Some(&sid), 0).1;

    faces
        .turn
        .say(&sid, "第三次", Output::Final)
        .expect("失败回合");
    let ev3 = events_since(&handle, &sid, since);
    assert!(
        usage_facts(&ev3).is_empty(),
        "失败不重报旧值：{:?}",
        usage_facts(&ev3)
    );
    let v = views_of(&faces)
        .into_iter()
        .find(|v| v.sid == sid)
        .expect("视图");
    assert_eq!(v.context.expect("仍沿用上一次完整调用").total_tokens, 110);
    assert_eq!(v.usage_totals.calls, 1);
    since = handle.events().snapshot(Some(&sid), 0).1;

    faces
        .turn
        .say(&sid, "第四次", Output::Final)
        .expect("恢复后成功");
    let ev4 = events_since(&handle, &sid, since);
    let us = usage_facts(&ev4);
    assert_eq!(us.len(), 1, "恢复后照常逐次上报：{us:?}");
    assert_eq!(us[0].0, 330);
    let v = views_of(&faces)
        .into_iter()
        .find(|v| v.sid == sid)
        .expect("视图");
    assert_eq!(v.context.expect("最新成功调用的用量").total_tokens, 330);
    assert_eq!(v.usage_totals.calls, 2, "只有两次成功的精确调用入账");
    assert_eq!(v.usage_totals.prompt, 400);
}

/// 目的：生成中 /api/state 的 usage_totals 逐次增长（meta 累计 + 已发生增量），回合末并回 meta 后不重复不漂移。
#[test]
fn usage_totals_grows_during_generation_then_matches_meta_at_turn_end() {
    let io = Arc::new(InMemorySysIo::new());
    let note = s(&["default", "trees", "w", "a", "note.txt"]);
    io.seed(&["default", "trees", "w", "a", "note.txt"], "一\n");
    let u1 = TokenUsage::new(100, 10, Some(110));
    let u2 = TokenUsage::new(220, 20, Some(240));
    let entered = Gate::new();
    let release = Gate::new();
    let gateway = StepGateway::new(vec![
        Step::ok(read_tool_call(&note), Some(u1)),
        Step::ok(say_call("读完"), Some(u2))
            .when_entered(Arc::clone(&entered))
            .blocked_by(Arc::clone(&release)),
    ]);
    let (handle, faces) = spawn_step(gateway, io);
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;
    let (_, base, _) = handle.events().snapshot(Some(&sid), 0);
    let worker = {
        let turn = Arc::clone(&faces.turn);
        let sid = sid.clone();
        std::thread::spawn(move || turn.say(&sid, "读一下", Output::Stream))
    };
    assert!(
        entered.wait(Duration::from_secs(10)),
        "第二次模型调用没进入"
    );

    let views = views_of(&faces);
    let during = views
        .iter()
        .find(|v| v.sid == sid)
        .expect("生成中的会话也在列表里");
    assert!(during.running, "正在生成");
    assert_eq!(
        during.usage_totals.calls, 1,
        "第一轮调用已经入账：{:?}",
        during.usage_totals
    );
    assert_eq!(during.usage_totals.prompt, 100);
    assert_eq!(during.usage_totals.completion, 10);
    assert!(
        during.context.is_none(),
        "生成中 SessionView.context 照旧省略（前端靠事件）"
    );
    assert_eq!(
        usage_facts(&events_since(&handle, &sid, base)).len(),
        1,
        "第一轮 Usage 事件也已发"
    );

    release.open();
    worker.join().expect("生成线程").expect("跑完");
    let views = views_of(&faces);
    let after = views.iter().find(|v| v.sid == sid).expect("视图");
    assert!(!after.running);
    assert_eq!(
        after.usage_totals.calls, 2,
        "回合末不重复计数：{:?}",
        after.usage_totals
    );
    assert_eq!(after.usage_totals.prompt, 320);
    assert_eq!(after.usage_totals.completion, 30);
    assert_eq!(after.context.expect("末次调用").total_tokens, 240);
    let (meta, _) = faces.history.open(&sid).expect("读流水");
    assert_eq!(meta.usage_totals, after.usage_totals, "meta 与视图一致");
}

/// 目的：回合边界补注入约定文档占用新行号，回复行与 usage 的 line 都不能撞上它。
#[test]
fn context_doc_injection_and_reply_lines_do_not_collide() {
    let ws = Arc::new(InMemoryWorkspace::new());
    ws.seed_text("default", "CLAUDE.md", "规矩一\n");
    let mut member = BTreeMap::new();
    member.insert("a".to_string(), vec![say_call("收到"), say_call("再收到")]);
    let gateway = gw(member, vec![]).with_usage(TokenUsage::new(400, 40, Some(440)));
    let _handle = Handle::spawn(core_with_workspace(
        vec![module_of("a")],
        gateway,
        Arc::clone(&ws),
    ))
    .expect("起核心线程");
    let faces = Faces::from_handle(&_handle);
    let sid = faces
        .session_ops
        .create_work(work("default", SINGLE, &["a"]))
        .expect("建会话")
        .0
        .sid;
    faces
        .turn
        .say(&sid, "第一句", Output::Final)
        .expect("第一回合");
    ws.seed_text("default", "AGENTS.md", "第二条规矩\n");
    faces
        .turn
        .say(&sid, "第二句", Output::Final)
        .expect("第二回合（边界补注入 AGENTS.md）");

    let (_, events) = faces.history.open(&sid).expect("读流水");
    let content = Content::of_events(&events);
    let ids: Vec<u64> = content.lines().map(|l| l.id).collect();
    let mut distinct = ids.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        ids.len(),
        "行 id 不能重复（文档行与回复行撞号）：{ids:?}"
    );
    let doc_ids: Vec<u64> = content
        .lines()
        .filter(|l| l.payload.as_ref().and_then(|p| p.get("doc")).is_some())
        .map(|l| l.id)
        .collect();
    assert_eq!(
        doc_ids.len(),
        2,
        "建会话注入 CLAUDE.md、回合边界补注入 AGENTS.md"
    );
    let usage_lines: Vec<u64> = content
        .facts("usage")
        .iter()
        .map(|ev| ev.get("line").and_then(|v| v.as_u64()).expect("usage.line"))
        .collect();
    let reply_ids: Vec<u64> = content
        .lines()
        .filter(|l| l.kind == "msg")
        .map(|l| l.id)
        .collect();
    assert_eq!(
        usage_lines, reply_ids,
        "每条 Usage 的 line 是该回复首行（不是文档行）"
    );
    assert_eq!(usage_lines.len(), 2);
}

/// 目的：fork 只保留被复制前缀里的 usage；重建按前缀的 last_usage 恢复上下文用量（不再读到被排除的后续回复）。
#[test]
fn fork_prefix_keeps_only_included_usage_and_rebuild_restores_it() {
    let io = Arc::new(InMemorySysIo::new());
    let note = s(&["default", "trees", "w", "a", "note.txt"]);
    io.seed(&["default", "trees", "w", "a", "note.txt"], "一\n");
    let u1 = TokenUsage::new(100, 10, Some(110));
    let u2 = TokenUsage::new(220, 20, Some(240));
    let gateway = StepGateway::new(vec![
        Step::ok(read_tool_call(&note), Some(u1)),
        Step::ok(say_call("读完"), Some(u2)),
    ]);
    let hist = Arc::new(InMemoryHistory::new());
    let handle = Handle::spawn(core_with_history_gateway(
        vec![module_of("a")],
        gateway.clone(),
        Arc::clone(&hist),
        Arc::clone(&io),
    ))
    .expect("起核心线程");
    gateway.attach(handle.events());
    let faces = Faces::from_handle(&handle);
    let mut spec = single_work("w", &["a"]);
    spec.worktree = false;
    let sid = faces.session_ops.create_work(spec).expect("建会话").0.sid;
    faces
        .turn
        .say(&sid, "读一下", Output::Final)
        .expect("两轮工具循环");
    let (_, source_events) = faces.history.open(&sid).expect("源流水");
    let source = Content::of_events(&source_events);
    assert_eq!(
        source.last_usage().expect("源末次用量").total_tokens,
        240,
        "源会话最后一次调用是第二轮的 240"
    );
    let tool_line = source
        .lines()
        .find(|l| l.tool.is_some())
        .expect("第一轮工具行")
        .id;
    let msg_line = source.lines().find(|l| l.kind == "msg").expect("答复行").id;
    let usage_lines: Vec<u64> = source
        .facts("usage")
        .iter()
        .map(|ev| ev.get("line").and_then(|v| v.as_u64()).expect("usage.line"))
        .collect();
    assert_eq!(usage_lines, vec![tool_line, msg_line]);

    let done = faces
        .commands
        .execute(CommandCall {
            id: "fork_session".to_string(),
            args: serde_json::json!({
                "session_id": sid,
                "line": tool_line,
                "name": "w-fork-usage"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("fork");
    let CommandResult::Done(view) = done else {
        panic!("fork_session 应同步返回新会话");
    };
    let new_sid = view
        .get("sid")
        .and_then(|v| v.as_str())
        .expect("新会话 id")
        .to_string();
    let (_, forked_events) = faces.history.open(&new_sid).expect("fork 流水");
    let forked = Content::of_events(&forked_events);
    assert_eq!(
        forked
            .last_usage()
            .expect("fork 前缀里有第一轮用量")
            .total_tokens,
        110,
        "fork 到第一轮工具行：前缀只该带第一轮的 110，不带被排除的第二轮 240"
    );
    let kept: Vec<u64> = forked
        .facts("usage")
        .iter()
        .map(|ev| ev.get("line").and_then(|v| v.as_u64()).expect("usage.line"))
        .collect();
    assert_eq!(kept, vec![tool_line], "只保留前缀内那条 usage");

    // 另起一个核心，从同一份盘上历史重建 fork 会话（原核心里的新会话还带着建出来时的空对象）。
    // 看一次裁决队（open_queue）会 ensure_session 重建但不会发起模型调用：用来验重建取的是前缀里的 last_usage。
    let rebuilt = Handle::spawn(core_with_history_gateway(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec![]),
        Arc::clone(&hist),
        Arc::new(InMemorySysIo::new()),
    ))
    .expect("起重建核心");
    let rebuilt_faces = Faces::from_handle(&rebuilt);
    // 新核心是空的内存工作区：先建一条会话把默认工作区记录铺出来，再重建 fork 会话。
    rebuilt_faces
        .session_ops
        .create_work(single_work("w-rebuild-seed", &["a"]))
        .expect("补默认工作区记录");
    rebuilt_faces
        .turn
        .open_queue(&new_sid)
        .expect("重建 fork 会话");
    let v = views_of(&rebuilt_faces)
        .into_iter()
        .find(|v| v.sid == new_sid)
        .expect("重建后的会话在视图里");
    let ctx = v.context.expect("重建后恢复上下文用量");
    assert_eq!(ctx.total_tokens, 110, "重建读的是前缀里的最后一条 usage");
}
