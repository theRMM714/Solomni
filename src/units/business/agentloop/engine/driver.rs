//! 目的：单 agent 回合驱动——在一条 AgentSession 上跑一个回合（单 agent 的话 / 子会话的任务 / 压缩）。
//! 管：say / dispatch_task / continue_reply / compact_session 四个方法，以及它们用的私有装配（压缩、发送视图、轮循环接线）。
//! 不管：会话类型与状态（归会话单元的 domain）；轮循环本体（在 round.rs）；工具循环（在 tools.rs）；裁决队与提问端口的形状（在 io.rs 与各自端口后）。
//! 联动：turn 能力的生成流程取 AgentSession 后调这些方法；契约见 docs/session/session-model.md。

use super::io::{CompactedTurn, TurnIo};
use super::round::{
    CallUsage, Round, RoundSink, UsageSink, assemble, build_round_lines, converse_with,
};
use crate::units::business::agentloop::api::{AgentSession, TurnRun, delta_visible, stream_piece};
use crate::units::business::llm::api::{Chunk, Msg};
use crate::units::business::transcript::api::{ContextUsage, LineView, SessionEvent, ToolCallView};
use std::sync::atomic::AtomicBool;

/// 目的：只把被总结的前缀发给模型、只声明 compact 工具，跑一次模型并返回摘要。
/// 约束：两条通道都认：native 从结构化槽位取，信封通道从正文里的信封取（与讨论回合同口径）。
pub fn compact_turn(
    s: &mut AgentSession,
    prompt: &str,
    plan: &crate::units::business::agentloop::api::CompactionPlan,
    identity: &str,
) -> Result<String, String> {
    let decl = s
        .tools
        .as_ref()
        .and_then(|t| t.face.builtin_tools.get("compact"))
        .map(|t| crate::units::business::tools::api::llm_tool_decl(t, "compact"));
    let mut spec = s.compact_chat()?;
    let thinking = if spec.is_some() { None } else { s.thinking() };
    let cut = plan.cut.min(s.dialogue.len());
    // 整条消息**只有这一处装配**：身份 + 本回合工具（只有 compact）+ 被总结前缀 + 压缩提示。
    let assembled = assemble(
        identity,
        s.tools.as_ref(),
        &s.dialogue[..cut],
        &[Msg::user(prompt.to_string())],
    );
    let msgs = assembled.msgs;
    // 被总结前缀在最终 messages 里的连续区间：只交给请求记录折叠。
    let history = assembled.dialogue;
    if let Some(c) = spec.as_ref() {
        let chars: usize = msgs.iter().map(|m| m.content.chars().count()).sum();
        let estimate = (chars / 4).max(if chars > 0 { 1 } else { 0 }) as u64;
        if c.window > 0 && estimate > c.window {
            return Err(format!(
                "压缩模型 {} 的上下文窗口不足：被总结前缀约 {} tokens，窗口 {}；换更大窗口的模型或提高保留比例",
                c.model, estimate, c.window
            ));
        }
    }
    let mut opts =
        crate::units::business::llm::api::CompleteOpts::plain(false).with_thinking(thinking);
    if let Some(d) = decl.as_ref() {
        opts.tools = Some(std::slice::from_ref(d));
    }
    opts.history = Some(vec![history]);
    let mut keep = |_c: crate::units::business::llm::api::Chunk| true;
    let chat: &mut crate::units::business::llm::api::BoxedChat = match spec.as_mut() {
        Some(c) => &mut c.chat,
        None => &mut s.chat,
    };
    let done = chat.complete(&msgs, opts, &mut keep);
    // 压缩调用也是真实花费：并进会话的累计（下一轮据此不再重复触发压缩的那份估算不在此列）。
    // 优先本次 `Completion.usage`；通道只在 `last_usage` 留了同一次成功事实的，完整成功时也认。
    let reported = done
        .usage
        .or_else(|| done.error.is_none().then(|| chat.last_usage()).flatten());
    if let Some(u) = reported {
        s.note_usage(u);
    }
    if let Some(err) = done.error {
        return Err(err);
    }
    let (name, args) = match done.calls.first() {
        Some(c) => (c.name.clone(), c.args_json.clone()),
        None => {
            let r = crate::units::business::llm::api::parse(&done.raw);
            let t = r
                .tools
                .first()
                .ok_or_else(|| "压缩回合没有调用 compact（没给出摘要）".to_string())?;
            (t.name.clone(), t.args_json.clone())
        }
    };
    if name != "compact" {
        return Err(format!("压缩回合该只调 compact，实际调了 {}", name));
    }
    let v: serde_json::Value =
        serde_json::from_str(&args).map_err(|e| format!("压缩参数不合法（{}）：{}", e, args))?;
    let summary = v
        .get("summary")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    if summary.trim().is_empty() {
        return Err("压缩回合给出的摘要是空的".to_string());
    }
    Ok(summary)
}

/// 到点自动压一次：有供应商 usage 用精确 token；拿不到才按字符估算（≈ tokens × 4）。
/// 压不动就**如实通知并继续用完整上下文**（不静默降级、不假装压过）。
fn maybe_compact(
    s: &mut AgentSession,
    identity: &str,
    protect_from: Option<u64>,
    sink: &mut dyn FnMut(SessionEvent),
) {
    if s.compact_percent == 0 {
        return;
    }
    let exceeded = match s.context_usage() {
        // 供应商报过 usage：用它和窗口比，别让字符估算与状态栏的百分比各说各话。
        Some(u) if u.window > 0 => u.total_tokens * 100 >= u.window * s.compact_percent as u64,
        // 没报过：退回字符预算。
        _ => {
            if s.compact_at == 0 {
                return;
            }
            s.dialogue_chars() > s.compact_at
        }
    };
    if !exceeded {
        return;
    }
    match s.compact_session(identity, protect_from) {
        Ok(Some(c)) => {
            sink(SessionEvent::Transcript(vec![c.line.clone()]));
            // 压完发送视图变小了：留一份估算用量，别让下一轮继续拿旧的大数字反复触发。
            sink(SessionEvent::Usage {
                usage: c.usage,
                line: c.line.id,
            });
            for ev in c.extra {
                sink(ev);
            }
        }
        Ok(None) => {}
        Err(err) => {
            let note = format!("[警告] 自动压缩没成功：{}（继续用完整上下文）", err);
            for ev in s.note_notice(&note) {
                sink(ev);
            }
        }
    }
}

impl AgentSession {
    /// 目的：发言：先把 @ 引用改写成寻址 → 压入用户消息 → 逐轮（文本行 / 工具行）落转录。
    ///   改写在这一处完成，所以转录行与进上下文的消息是同一份文本（转录即内容）。
    pub fn say(
        &mut self,
        text: &str,
        identity: &str,
        io: &TurnIo,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(SessionEvent),
        sink: &mut dyn FnMut(SessionEvent),
    ) {
        let text =
            crate::units::business::prompt::api::rewrite(text, Some(&self.id), &self.roots());
        self.dialogue.push(Msg::user(text.clone()));
        // 用户行不属于任何模型回复：给它**自己的行号**当回复号（与重建时的规则一致），
        // 否则它会继承上一轮的回复号，回档时与上一轮误并成一组。
        self.cur_reply = self.next_line;
        let user_line = self.line(text.to_string(), "user", "用户", "", None, None);
        let user_line_id = user_line.id;
        sink(SessionEvent::Transcript(vec![user_line]));
        // 到点先压一次：本轮刚收到的用户消息必须原样保留，更早的内容才进摘要。
        maybe_compact(self, identity, Some(user_line_id), sink);
        rounds_events(self, identity, io, cancel, emit, sink);
    }

    /// 目的：**派发并跑这一回合**：注入任务（`note_task`）后正常问模型。
    ///   节点派发只有这一条语义——CLI 与 Web 各自只是"点火"，不各写一套（见 session-model.md 四之二）。
    pub fn dispatch_task(
        &mut self,
        text: &str,
        identity: &str,
        io: &TurnIo,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(SessionEvent),
        sink: &mut dyn FnMut(SessionEvent),
    ) {
        let mut task_line = 0u64;
        for e in self.note_task(text) {
            if let SessionEvent::Transcript(lines) = &e
                && let Some(l) = lines.first()
            {
                task_line = l.id;
            }
            sink(e);
        }
        // 本轮派发的任务必须原样保留，更早的内容才进摘要。
        maybe_compact(
            self,
            identity,
            if task_line > 0 { Some(task_line) } else { None },
            sink,
        );
        rounds_events(self, identity, io, cancel, emit, sink);
    }

    /// 目的：继续：末条已是用户发言，直接用现有对话问模型（不新增用户消息）。
    pub fn continue_reply(
        &mut self,
        identity: &str,
        io: &TurnIo,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(SessionEvent),
        sink: &mut dyn FnMut(SessionEvent),
    ) {
        maybe_compact(self, identity, None, sink);
        rounds_events(self, identity, io, cancel, emit, sink);
    }

    /// 目的：压一次：算切分点 → 只把被总结前缀交给模型 → 应用并落压缩记录行。
    /// 返回：没有可压缩内容时 `None`（调用方决定提示还是静默跳过）。
    /// 错误：模型调用失败 / 摘要为空时如实返回原因。
    pub fn compact_session(
        &mut self,
        identity: &str,
        protect_from: Option<u64>,
    ) -> Result<Option<CompactedTurn>, String> {
        let Some(plan) = self.plan_compaction(protect_from) else {
            return Ok(None);
        };
        let prompt = self.compact_prompt.clone();
        let summary = compact_turn(self, &prompt, &plan, identity)?;
        let Some(line) = self.apply_compaction(&plan, &summary) else {
            return Ok(None);
        };
        let usage = self.estimate_usage();
        self.set_last_usage(Some(usage));
        // 注入行被这次压缩带进摘要了 → 重注入（或提示重读），与压缩记录行一起交回调用方落盘。
        let extra = self.reinject_context_docs();
        Ok(Some(CompactedTurn { line, usage, extra }))
    }
}

/// 单 agent / 节点的一回合：**同一条轮循环**（见 TurnRun），身份就是会话当前坐的那一段与角色。
fn rounds_events(
    s: &mut AgentSession,
    identity: &str,
    io: &TurnIo,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(SessionEvent),
    sink: &mut dyn FnMut(SessionEvent),
) {
    let spec = TurnRun { identity };
    run_rounds(s, &spec, io, cancel, emit, sink);
}

/// 把一次问询的逐轮产出落成转录行：一轮的正文/思维链出文本行，工具另占一条工具行。
/// marks 逐行精确（回档按行截断）；工具轮的文本行与工具行同属一轮，
/// 所以历史统一在工具行推进（这一轮只贡献 assistant(raw) + [工具结果]），实时与重建两边一致。
/// 逐轮外送：**一轮跑完就出这一轮的行**（攒到回合收尾才一次性出，工具轮会把上一轮的
/// 流式文本从界面上抹掉）。行在回调里**只构造一次**；`run` 返回后只补记账——`marks` 是回档
/// 依据，必须保持"文本行的 mark 在 text_msgs 之前、工具行的 mark 在两个 msgs 之后"这个原时序。
fn run_rounds(
    s: &mut AgentSession,
    spec: &TurnRun<'_>,
    io: &TurnIo,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(SessionEvent),
    sink: &mut dyn FnMut(SessionEvent),
) -> Vec<Round> {
    let label = s.id.clone();
    let window = s.context_window();
    // 这次生成的精确用量账本：工作线程逐次回调直接记账，核心视图把它叠加到 meta 累计上。
    let usage_live = s.usage_delta_handle();
    // 约定文档变了就先追加回执，再问模型：追加在末尾，所以不动已缓存的前缀。
    // 必须赶在下面捕获 `next_line` **之前**：注入行会推进 `s.next_line`，否则回复行号会与它撞号。
    sync_context_docs(s, sink);
    // 取消位在整段回合里只读地观察：每一轮构造行/收尾时都重新读，不能用开始时的快照。
    let next_line = std::cell::Cell::new(s.next_line);
    let per_round: std::cell::RefCell<Vec<Vec<LineView>>> = std::cell::RefCell::new(Vec::new());
    let error: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    let last_usage: std::cell::RefCell<Option<ContextUsage>> = std::cell::RefCell::new(None);
    let mut on_round = |round: &Round, s: &mut dyn FnMut(SessionEvent)| {
        if let Some(err) = round.error.clone() {
            *error.borrow_mut() = Some(err);
            return;
        }
        // 中断标记由轮自己带（round.cut）：取消位是**这次生成**的状态，不是"构造这一行时"的状态——
        // 用它判标记会把恰好收完的那一轮也打成半句。
        let views = build_round_lines(&label, round, &next_line);
        if !views.is_empty() {
            s(SessionEvent::Transcript(views.clone()));
        }
        per_round.borrow_mut().push(views);
    };
    // 一次模型调用返回结束（解析与工具执行之前）就交用量：每条回复各发一次，同回复多工具调用也只一次。
    // 精确报回 → 按实际入账并上报；没报 → 完整回复按发送视图字符估算（估算不进累计）；被停 / 失败不重报旧值。
    let mut on_usage = |call: CallUsage, s: &mut dyn FnMut(SessionEvent)| {
        let usage = match call.usage {
            Some(tokens) => {
                // 供应商精确报回的调用是真实花费（被用户停下的调用只要报回了也算）。
                AgentSession::add_usage(&usage_live, tokens);
                ContextUsage::from_tokens(tokens, window)
            }
            None if call.cancelled => return,
            None => ContextUsage::estimated(call.estimated_chars, window),
        };
        *last_usage.borrow_mut() = Some(usage);
        s(SessionEvent::Usage {
            usage,
            line: next_line.get(),
        });
    };
    let rounds = run(
        s,
        spec,
        io,
        cancel,
        emit,
        (&mut on_round, &mut on_usage),
        sink,
    );
    // 行号与工具行锚一起推进（`set_next_line` 同步 tools 的原子锚）。
    s.set_next_line(next_line.get());
    // 最后一次完整回复的用量是会话的"最近一次调用"；全失败 / 被停没有产生用量时不动旧值。
    if let Some(usage) = last_usage.into_inner() {
        s.set_last_usage(Some(usage));
    }

    // 只补记账（不构造行、不外送）：顺序与出账时序一致。
    for (round, views) in rounds.iter().zip(per_round.into_inner()) {
        if error.borrow().is_some() {
            break;
        }
        s.cur_reply = round.reply;
        let has_line = !round.text.trim().is_empty() || !round.reasoning.trim().is_empty();
        let mut it = views.into_iter();
        match &round.tool {
            Some(run) => {
                if has_line && let Some(v) = it.next() {
                    s.line_reply.push(v.reply);
                    s.line_ids.push(v.id);
                    s.marks.push(s.dialogue.len());
                }
                for m in &round.text_msgs {
                    s.dialogue.push(m.clone());
                }
                for m in &run.msgs {
                    s.dialogue.push(m.clone());
                }
                if let Some(v) = it.next() {
                    s.line_reply.push(v.reply);
                    s.line_ids.push(v.id);
                    s.marks.push(s.dialogue.len());
                }
            }
            None => {
                // 与出账同一时序：先扩展历史，再记这一行的 mark。
                for m in &round.text_msgs {
                    s.dialogue.push(m.clone());
                }
                if let Some(v) = it.next() {
                    s.line_reply.push(v.reply);
                    s.line_ids.push(v.id);
                    s.marks.push(s.dialogue.len());
                }
            }
        }
    }
    // 停止优先于同一次调用的错误：用户按了停止就是「我停的」，不再报成故障。
    let stopped = cancel.load(std::sync::atomic::Ordering::Relaxed);
    if stopped {
        for ev in s.note_notice(&crate::units::business::transcript::api::stopped_note()) {
            sink(ev);
        }
    } else if let Some(err) = error.borrow().as_ref() {
        for ev in s.note_notice(&crate::units::business::transcript::api::interrupted_note(
            err,
        )) {
            sink(ev);
        }
    }
    rounds
}

/// 目的：一轮的发送视图状态——读台账随工具行逐轮增长，每次模型调用前重新判过期。
///
/// 约束：只改**派生视图**，不动 `dialogue` 与转录。开关关、没有工作区、判定失败三者都原样返回——
///   判定失败宁可供旧内容，也不悄悄丢内容。主副本的读对照主线树，私有沙箱的读对照沙箱当前内容。
///   保底：前 freshness_keep_percent 的内容原样保留（前缀缓存靠它保住），只替换其后的过期读。
///   读事实由 `note_view` 在每条工具行定稿时记入；渲染在下一次模型调用前发生，同一回合内也能生效。
struct FreshnessPass {
    enabled: bool,
    keep_percent: u8,
    context: Option<std::sync::Arc<dyn crate::units::business::context::api::ContextHooks>>,
    reads: Vec<crate::units::business::agentloop::api::ReadAt>,
    stats: Option<crate::units::business::agentloop::api::FreshnessStats>,
}

impl FreshnessPass {
    fn new(s: &AgentSession) -> Self {
        Self {
            enabled: s.context_freshness(),
            keep_percent: s.freshness_keep_percent(),
            context: s.tools.as_ref().map(|t| t.context.clone()),
            reads: s.reads().to_vec(),
            stats: s.freshness_stats(),
        }
    }

    /// 目的：把一条刚定稿的工具行里的读事实接进本轮台账——下一轮发送视图就能判它是否过期。
    fn note_view(&mut self, view: &ToolCallView) {
        let body = crate::units::business::agentloop::api::tool_result_body(view);
        for fact in &view.observations {
            for read in fact.read_facts() {
                crate::units::business::agentloop::domain::session::record_read_at(
                    &mut self.reads,
                    body.clone(),
                    fact.reply,
                    read,
                );
            }
        }
    }

    /// 目的：按当前台账渲染本轮的对话发送视图，并把统计留给会话视图。
    ///   None = 不做替换；调用方拿到原样的对话切片（`render` 会把 stats 置空，与旧 send_view 同口径）。
    fn render(
        &mut self,
        dialogue: &[crate::units::business::llm::api::Msg],
    ) -> Vec<crate::units::business::llm::api::Msg> {
        let computed = self.freshness(dialogue);
        self.stats = computed.as_ref().map(|(_, stats)| *stats);
        match computed {
            Some((view, _)) => view,
            None => dialogue.to_vec(),
        }
    }

    fn freshness(
        &self,
        dialogue: &[crate::units::business::llm::api::Msg],
    ) -> Option<(
        Vec<crate::units::business::llm::api::Msg>,
        crate::units::business::agentloop::api::FreshnessStats,
    )> {
        if !self.enabled || self.reads.is_empty() {
            return None;
        }
        let context = self.context.as_ref()?;
        let facts: Vec<crate::units::business::workbench::api::ReadFact> =
            self.reads.iter().map(|r| r.fact.clone()).collect();
        if facts.is_empty() {
            return None;
        }
        // 占位符策略：只有内容真变了（Changed）才换；版本变了但那段内容还在（Shifted）照旧供着。
        let stale: Vec<bool> = context
            .stale_reads(&facts)
            .into_iter()
            .map(|v| v.is_stale())
            .collect();
        let judged: Vec<(&crate::units::business::agentloop::api::ReadAt, bool)> =
            self.reads.iter().zip(stale).collect();
        // 保底按**字符**算（与压缩估算同一口径：4 字符 ≈ 1 token）。
        let total_chars: usize = dialogue.iter().map(|m| m.content.chars().count()).sum();
        let keep_chars = total_chars * self.keep_percent as usize / 100;
        let (view, mut stats) =
            crate::units::business::agentloop::api::freshness_view(dialogue, &judged, keep_chars);
        stats.keep_percent = self.keep_percent;
        Some((view, stats))
    }
}

/// 目的：回合开始前把**约定文档**的上下文向名单收敛一次：该注入的注入、该报变化的报变化、
///   已离开名单的停止跟踪，然后才问模型。
/// 约束：判据在 `AgentSession::plan_context_docs`（名单 = 意图，账本 = 现状），这里只负责问盘与落行；
///   只追加、不改已发出的行（所以不动已缓存前缀，与过期占位符的"就地替换"是两回事）；
///   这一席没有判定入口、或 `doc_state` 判不动（返回 None）时一律什么都不做——
///   宁可这轮不报变化，也不拿"读不到"当成"变了"或"没变"。
///   名单内的文档盘上没有 / 读不出正文时**不记账也不占行**（名单是**候选**），所以会话中途才写出来的
///   约定文档会在它出现后的那一回合补上；离开名单只停止跟踪，已注入的正文仍是转录事实。
fn sync_context_docs(s: &mut AgentSession, sink: &mut dyn FnMut(SessionEvent)) {
    use crate::units::business::agentloop::domain::session::DocAction;
    use crate::units::business::context::api::DocState;

    if s.context_docs().is_empty() && s.docs().is_empty() {
        return;
    }
    // 先把判定入口取出来，避免拿着 `s.tools` 的借图去改 `s`。
    let Some(context) = s.tools.as_ref().map(|t| t.context.clone()) else {
        return;
    };
    let cap = crate::units::business::session_model::api::CONTEXT_DOC_MAX_BYTES;
    for (path, action) in s.plan_context_docs() {
        match action {
            // 还没注入过：`known` 传空串，回来的就是"当前内容"。超上限只注入开头并标 `truncated`，
            // 但指纹覆盖整份文件，后续回合照样判得出变没变。
            DocAction::Inject => {
                if let Some(DocState::Changed {
                    sha256,
                    size,
                    text,
                    complete,
                    ..
                }) = context.doc_state(&path, "", None, cap)
                    && let Some(body) = text.as_deref()
                {
                    for ev in s.note_context_doc(&path, body, &sha256, size, !complete) {
                        sink(ev);
                    }
                }
            }
            DocAction::Check { sha256, body } => {
                match context.doc_state(&path, &sha256, body.as_deref(), cap) {
                    Some(DocState::Changed {
                        sha256,
                        size,
                        text,
                        complete,
                        diff,
                    }) => {
                        // 账本只留**完整**正文做下次的 diff 基线；被截断过的宁可不给摘要也不拿半份冒充。
                        for ev in s.note_context_doc_change(
                            &path,
                            Some(&sha256),
                            Some(size),
                            complete.then_some(text).flatten().as_deref(),
                            diff.as_deref(),
                        ) {
                            sink(ev);
                        }
                    }
                    Some(DocState::Gone) => {
                        for ev in s.note_context_doc_change(&path, None, None, None, None) {
                            sink(ev);
                        }
                    }
                    // Same / 判不动：这轮照旧，什么都不追加。
                    Some(DocState::Same) | None => {}
                }
            }
            DocAction::Untrack => s.untrack_context_doc(&path),
        }
    }
}

/// 以现有对话跑一次工具循环；流式时逐片外送短暂 Delta（信封正文不外流，避免糊屏）。
/// identity = 本回合的身份块（由驱动按当前提示词册现渲染；不进对话）。
/// hooks = 逐轮落行与逐次用量两个回调（同 `converse_with` 的取舍：回调各带 sink 参数，收成一对免得参数再拆散）。
fn run(
    s: &mut AgentSession,
    spec: &TurnRun<'_>,
    io: &TurnIo,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(SessionEvent),
    hooks: (&mut RoundSink<'_>, &mut UsageSink<'_>),
    sink: &mut dyn FnMut(SessionEvent),
) -> Vec<Round> {
    let (on_round, on_usage) = hooks;
    let label = s.id.clone();
    let llm = io.llm.clone();
    // 两个回调（流式分片 / 工具完成）都要外送短暂事件：把 emit 借出来共享（顺序因此天然正确）。
    let emit = std::cell::RefCell::new(emit);
    let mut acc = String::new();
    // 本轮发送视图的活状态：读事实随每条工具行记入，下一次模型调用前重算占位符。
    // 对话原文始终完整留在 msgs 里；只把渲染后的切片交给通道，不污染转录。
    let freshness = std::rc::Rc::new(std::cell::RefCell::new(FreshnessPass::new(s)));
    let dialogue = s.dialogue.clone();
    let mut wrapped_on_round = {
        let freshness = std::rc::Rc::clone(&freshness);
        move |round: &Round, sink: &mut dyn FnMut(SessionEvent)| {
            if let Some(tool) = &round.tool {
                freshness.borrow_mut().note_view(&tool.view);
            }
            on_round(round, sink);
        }
    };
    let mut render = {
        let freshness = std::rc::Rc::clone(&freshness);
        move |conversation: &[Msg]| -> Vec<Msg> { freshness.borrow_mut().render(conversation) }
    };
    let window = s.context_window();
    let rounds = {
        let AgentSession { chat, tools, .. } = s;
        converse_with(
            chat.as_mut(),
            tools.as_mut(),
            spec.identity,
            dialogue,
            llm,
            window,
            &label,
            cancel,
            &mut |chunk| {
                let mut kind = "text";
                let mut piece = String::new();
                match &chunk {
                    Chunk::Start => {
                        acc.clear();
                        kind = "start";
                    }
                    Chunk::Text(t) => {
                        let (send, next) = stream_piece(&acc, t);
                        piece = send;
                        acc = next;
                    }
                    Chunk::Reasoning(r) => {
                        kind = "reasoning";
                        piece = r.clone();
                    }
                }
                // 空片段不刷事件流：信封被抑制、重复快照合并掉的片都不该让前端每秒收几十条空 delta。
                if delta_visible(kind, &piece) {
                    (emit.borrow_mut())(SessionEvent::Delta {
                        speaker: label.clone(),
                        kind: kind.to_string(),
                        text: piece,
                    });
                }
                !cancel.load(std::sync::atomic::Ordering::Relaxed)
            },
            &mut |view: &ToolCallView| {
                (emit.borrow_mut())(SessionEvent::ToolCall(view.clone()));
            },
            &mut wrapped_on_round,
            on_usage,
            sink,
            // 工具层提问端口（围栏这类"装不上就先问"）：用户回答走会话的裁决队。
            io.ask.as_deref(),
            Some(&mut render),
        )
    };
    // 本轮记下的读事实与最后一次发送的替换统计回写会话（重建按转录重放同一本账）。
    let fresh = freshness.borrow();
    s.reads = fresh.reads.clone();
    s.set_freshness_stats(fresh.stats);
    rounds
}
