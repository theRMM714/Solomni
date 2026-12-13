//! 目的：轮循环与行构造——一次成员回复的完整翻译（converse_with）、请求装配（assemble）、行构造（build_round_lines）与轮 / 回复词汇（Round / verb_of / verb_tag / arg_text）。
//! 管：实时与重建共用的唯一构造函数——两边的消息与行必须逐条一致。
//! 不管：状态机（discussion.rs）；工具执行机制（在 tools 的端口后）。
//! 联动：被 driver / discussion / collab 消费；状态机在 discussion.rs。

use super::decls::{ToolDecls, tool_decls};
use super::tools::*;
use crate::kernel::api::note::Note;
use crate::kernel::api::types::ToolOutcome;
use crate::units::business::agentloop::api::reply_msgs;
use crate::units::business::agentloop::domain::member_tools::MemberTools;
use crate::units::business::i18n::api::{Lang, render};
use crate::units::business::llm::api::{self as envelope, Verb};
use crate::units::business::llm::api::{Chat, Chunk, CompleteOpts, Msg};
use crate::units::business::tools::api::{ResultBudget, cap_result_with, continuation_for};
use crate::units::business::transcript::api::{LineView, SessionEvent, ToolCallView};
use crate::units::pure::receipt::api as codes;

/// 目的：一次工具调用的产出：调用视图 + 它压进历史的消息。
pub struct ToolRun {
    pub view: ToolCallView,
    /// 目的：该工具行压进历史的消息（[工具结果] …）。
    pub msgs: Vec<Msg>,
}

/// 目的：拼一次模型调用的消息：**身份（L0）+ 本回合事实（L1）+ 对话 + 本回合提示**。
///   为什么只有这一处：身份与本回合事实都是**派生**的（登记处 + 提示词册 + 这一回合的身份），
///   它们不占对话的位置——对话里只有真正发生过的事（谁说了什么、调了什么工具）。
///   实时与重建都从这里拼，所以"回放与实时产出同样的消息"只约束对话本身。
pub fn assemble(
    identity: &str,
    tools: Option<&MemberTools>,
    ids: &[String],
    with_modules: bool,
    dialogue: &[Msg],
    turn: &[Msg],
) -> Vec<Msg> {
    // 席的事实（这一席怎么运转 + 这一刻能调什么）：派生内容，放在**历史之后**。
    // 放在 `messages[1]` 那一格会让整段已发出的对话重新计费（实测命中率归零），放尾部只多几十字符。
    let seat = tools.map(|ctx| ctx.seat_note()).unwrap_or_default();
    let mut out: Vec<Msg> = Vec::with_capacity(dialogue.len() + turn.len() + 3);
    out.push(Msg::system(identity));
    if let Some(ctx) = tools {
        let block = ctx.turn_block(ids, with_modules);
        if !block.is_empty() {
            out.push(Msg::system(block));
        }
    }
    out.extend(dialogue.iter().cloned());
    if !seat.is_empty() {
        out.push(Msg::system(seat));
    }
    out.extend(turn.iter().cloned());
    out
}

/// 目的：逐轮产出回调：拿到刚定稿的一轮 + 本次的出口。
///   出口当参数传而不是让回调捕获它——否则回调借着 sink，调用方随后用不了同一个 sink。
pub type RoundSink<'a> = dyn FnMut(&Round, &mut dyn FnMut(SessionEvent)) + 'a;

/// 目的：讨论行的**逐成员外送回调**：拿到刚定稿的行 + 本次的出口。
///   出口当参数传而不是让回调捕获它——否则回调借着 sink，`step`/`open` 的调用方随后用不了它。
pub type LineSink<'a> = dyn FnMut(&[LineView], &mut dyn FnMut(SessionEvent)) + 'a;

/// 目的：表态动词的**行标签**：讨论转录行写成 `[谁:say] 内容`（行格式与回档解析同一处定义）。
pub fn verb_tag(v: Verb) -> &'static str {
    match v {
        Verb::Say => "say",
        Verb::Ask => "ask",
        Verb::Leave => "leave",
        Verb::Agree => "agree",
        Verb::Tool => "tool",
    }
}

/// 目的：原生通道的工具名 → 讨论动词：**只认协作动词**，其余一律不认识（不认识 = 越权，如实拒绝）。
pub fn verb_of(name: &str) -> Option<Verb> {
    match name {
        "say" => Some(Verb::Say),
        "agree" => Some(Verb::Agree),
        "leave" => Some(Verb::Leave),
        "ask" => Some(Verb::Ask),
        _ => None,
    }
}

/// 目的：原生调用的参数里取正文（供应商给的是一段 JSON 文本；取不到就是空串——不猜）。
pub fn arg_text(args_json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(args_json)
        .ok()
        .and_then(|v| {
            v.get("text")
                .and_then(|t| t.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default()
}

/// 目的：一轮模型调用的产出（一轮 = 一条文本转录行；有工具时紧跟一条工具行）。
/// 约束：原始输出不进工具行——由 Round.raw 随该回复首轮携带，工具行只记参数与回执。
pub struct Round {
    /// 目的：这一轮属于哪次模型回复（一次回复可能产出多条工具行）。
    pub reply: u64,
    /// 目的：解析后的可见文本（信封缺失时即原文）；工具轮为空串（它说的就是那封信封）。
    pub text: String,
    /// 目的：该轮思维链（没给就是空串）。
    pub reasoning: String,
    /// 目的：该轮压进历史的消息：工具轮 = [assistant(raw)]，末轮 = [assistant(text)]。
    pub text_msgs: Vec<Msg>,
    /// 目的：该回复的助手消息原文（重建上下文用；每条回复只落一份，由该回复首轮携带）。
    pub raw: String,
    pub tool: Option<ToolRun>,
    /// 目的：供应商给的结束原因（原样；没给 = 空串）：核心据此分辨"写完停"还是"被长度截断"。
    pub finish: String,
    /// 目的：这次调用失败了（超时 / 网络）：非空 = **没有拿到模型回复**，这一轮不该落转录。
    ///   上层据此如实告知用户并中断本轮（用户可以点「继续」重试）。
    pub error: Option<String>,
    /// 目的：这一轮是一次**表态**（讨论席的协作动词）：它是该回合的收尾轮，行上带动词标签。
    ///   执行席不表态（恒为 None）。
    pub verb: Option<Verb>,
    /// 目的：这一轮的回复**没写成信封**（散文 / 信封写坏）：如实传给上层，不假装它是一次规范回复。
    pub degraded: bool,
    /// 目的：这一轮是**被中断的半句**：用户中途打断了生成，已经流到界面上的那部分留成一条转录行。
    ///   约束：它**不进对话**（text_msgs 为空，行上带 cut）——点「继续」是从断点**重开一轮**，
    ///   不是把这半句当发言续写（见 docs/session/session-model.md）。
    pub cut: bool,
    /// 目的：这一轮的供应商用量（`None` = 没报 / 失败轮）；回合末由驱动并进会话的累计。
    /// 约束：原样透传，不做估算——账面上只记真实花费。
    pub usage: Option<crate::units::business::llm::api::TokenUsage>,
}

impl Round {
    /// 目的：这一轮的输出是不是被供应商按长度截断了。
    pub fn truncated(&self) -> bool {
        crate::units::business::llm::api::truncated(&self.finish)
    }
}

/// 用户已停止：**不执行**，但每个调用仍留一条失败行，说明为什么没有执行。
fn refused_batch(plan: &[Planned]) -> Vec<CallDone> {
    plan.iter()
        .map(|p| {
            (
                p.module.clone().unwrap_or_default(),
                ToolOutcome::new(
                    false,
                    render(Lang::source(), &Note::info(codes::AGENT_STOPPED_BATCH)),
                ),
                Vec::new(),
                None,
            )
        })
        .collect()
}

/// 目的：同一工具在本回合里连续失败时，把"先取证再改"的提示直接写进回执——
///   否则弱模型会沿着同一个错法反复重发（真实会话里连发 12 次补丁，每次都只被告知"没认出补丁标记"）。
/// 约束：只看本回合已落的工具行，不引持久状态；只追加一句，不改失败原因本身。
fn note_repeat_failures(rounds: &[Round], views: &mut [ToolCallView]) {
    let mut seen: Vec<(String, bool)> = Vec::new();
    for r in rounds {
        if let Some(t) = &r.tool {
            seen.push((t.view.name.clone(), t.view.ok));
        }
    }
    for view in views.iter_mut() {
        let name = view.name.clone();
        if view.ok {
            seen.push((name, true));
            continue;
        }
        let streak = seen
            .iter()
            .rev()
            .take_while(|(n, ok)| n == &name && !ok)
            .count()
            + 1;
        if streak >= 2 {
            // 只有补丁才有 SEARCH/REPLACE：别的工具连着失败给通用建议，别硬塞补丁术语。
            let advice = if name == "patch" {
                render(
                    Lang::source(),
                    &Note::info(codes::AGENT_REPEAT_ADVICE_PATCH),
                )
            } else {
                render(
                    Lang::source(),
                    &Note::info(codes::AGENT_REPEAT_ADVICE_GENERIC),
                )
            };
            view.output.push('\n');
            view.output.push_str(&render(
                Lang::source(),
                &Note::info(codes::AGENT_REPEAT_FAILURE_NOTE)
                    .arg("name", &name)
                    .arg("streak", streak)
                    .arg("advice", advice),
            ));
        }
        seen.push((name, false));
    }
}

/// stream/on 透传给通道（呈现层在 on 里外送 Delta）；on 返回 false = 用户要求中止。
/// on_tool 在每个工具跑完后立刻回调（工具行与文本行因此天然有序）。
/// 终止保证：超限后告知一次并强制收尾；其后再来 tool 信封按原文作答，不再执行。
// 逐轮外送要的四个出口（分片 / 工具 / 逐轮 / 提示词）都是回调，收口成参数对象只是把参数挪个地方、
// 并让"谁在什么时候拿到什么"更难读。这是有意的设计取舍（同 docs/testing/quality-isolation.md 的 allow 清单）。
#[allow(clippy::too_many_arguments)]
pub fn converse_with(
    chat: &mut dyn Chat,
    mut tools: Option<&mut MemberTools>,
    identity: &str,
    dialogue: Vec<Msg>,
    llm: crate::units::business::llm::api::LlmOpts,
    // 本会话的上下文窗口（token）：工具批按它算这一批回执能占多少剩余空间。
    window: u64,
    speaker: &str,
    cancel: &std::sync::atomic::AtomicBool,
    on: &mut dyn FnMut(Chunk) -> bool,
    on_tool: &mut dyn FnMut(&ToolCallView),
    on_round: &mut RoundSink<'_>,
    sink: &mut dyn FnMut(SessionEvent),
    // 工具层提问端口：围栏这类"装不上就先问"的执行层经它请用户裁决（None = 没有可回答的前端）。
    ask: Option<&dyn crate::kernel::ports::AskUser>,
    // 本回合的提示（讨论席的开场/轮转词；执行席常为空——它的指令在派发行里）。
    turn: &[Msg],
    // 本回合认不认**协作表态**（讨论席认：见到动词就是这一回合的发言，收尾）。
    verbs: bool,
) -> Vec<Round> {
    // 身份 + 本回合工具 + 对话 + 本回合提示：**唯一的装配点**。
    // 工具面取自这个参与者位（执行席的表现 + 它自己模块的工具）；讨论席的动词面也在这里（见 crate::units::business::agentloop::api::TurnRun）。
    let (ids, with_modules) = match tools.as_ref() {
        // 提示词里的工具清单按**声明面**：与请求体的工具声明同一份，换席一个字节都不动。
        Some(ctx) => (ctx.face.declared.clone(), ctx.face.with_modules),
        None => (Vec::new(), false),
    };
    let mut msgs = assemble(
        identity,
        tools.as_deref(),
        &ids,
        with_modules,
        &dialogue,
        turn,
    );
    // 对话在最终 messages 里的连续区间：只交给请求记录折叠，装配本身不省一条消息。
    let dialogue_span = {
        let start = msgs
            .len()
            .saturating_sub(turn.len())
            .saturating_sub(dialogue.len());
        start..start + dialogue.len()
    };
    // 观察账本随会话保存（回档时清空），这里不动它——它的语义是"这一段转录里的读取证据"。
    let mut rounds: Vec<Round> = Vec::new();
    // 逐轮产出：**一轮跑完就把它交出去**（调用方据此立刻外送与落盘，不必等整个回合结束）。
    // 用宏而不是逐个改写 push 点：5 个分支都要"先回调、再入册"，写死五遍迟早漏一处。
    macro_rules! push_round {
        ($r:expr) => {{
            let r = $r;
            on_round(&r, sink);
            rounds.push(r);
        }};
    }
    // 没有工具环境时的回复号来源（见下面 reply_id）。
    let mut local_reply = 0u64;
    // 本代是否被用户中途停止（通道回调返回 false）：循环顶部据此退出（见下）。
    let mut aborted = false;
    loop {
        // 用户在生成中途点了「停止」（通道回调返回 false）：**这一轮到此为止**，不再发起下一次调用。
        // 没有这条出口，被停的生成会以"每次调用立刻返回"的速度空转；工具调用没有上限兜底，出口必须自己站住。
        if aborted {
            return rounds;
        }
        // 这一回复的稳定 id：一次模型回复一个号，本次问询里的多条工具行共用它。
        // 没有工具环境时给本代内的局部号即可（那条路径不落转录行、也不分组）。
        let reply_id = match tools.as_deref_mut() {
            Some(ctx) => ctx.next_reply(),
            None => {
                local_reply += 1;
                local_reply
            }
        };
        // 形态与工具声明面：由本成员的通道形态决定（envelope = 不声明，走手写信封；native = 声明本成员的工具）
        let (mode, decls) = match tools.as_deref_mut() {
            Some(ctx) if ctx.face.mode.native_surface() => {
                let mode = ctx.face.mode;
                (mode, tool_decls(&ctx.face))
            }
            Some(ctx) => (ctx.face.mode, ToolDecls::default()),
            None => (
                crate::units::pure::registry_model::api::ToolMode::Envelope,
                ToolDecls::default(),
            ),
        };
        // 逐轮累积思维链（原文以通道返回值为准：非流式通道不回 Chunk）。
        let mut reasoning = String::new();
        let done = {
            let mut sink = |chunk: Chunk| {
                match &chunk {
                    Chunk::Start => reasoning.clear(),
                    Chunk::Text(_) => {}
                    Chunk::Reasoning(r) => reasoning.push_str(r),
                }
                let keep = on(chunk);
                if !keep {
                    aborted = true;
                }
                keep
            };
            // 本回合内追加的工具循环也属于转录：与对话段一起折进同一个占位块；
            // turn 夹在两段之间时仍留在原位（占位块落最早一段的起点）。
            let history = {
                let mut spans = vec![dialogue_span.clone()];
                let loop_start = dialogue_span.end + turn.len();
                if msgs.len() > loop_start {
                    spans.push(loop_start..msgs.len());
                }
                spans
            };
            let opts = CompleteOpts {
                stream: llm.stream,
                tools: if decls.list.is_empty() {
                    None
                } else {
                    Some(&decls.list)
                },
                timeout_secs: llm.timeout_secs,
                cancel: None,
                thinking: llm.thinking.clone(),
                history: Some(history),
            }
            .with_cancel(crate::units::business::llm::api::cancel_flag_ref(cancel));
            chat.complete(&msgs, opts, &mut sink)
        };
        // 用户「停止」：请求已被取消关闭。停止优先于同一次调用的错误；
        // 后面的工具分支只记录"未执行"的失败行，绝不真的执行已流到一半的 tool_call。
        let user_stopped = done.cancelled || cancel.load(std::sync::atomic::Ordering::Relaxed);
        // 这一轮的用量先取出来：下面几处分支会遮蔽 `done`（工具批次结果同名）。
        let usage = done.usage;
        if user_stopped {
            // 这一轮只记录"未执行"的失败行；循环顶部据此退出，不再发起下一次调用。
            aborted = true;
            // 已经流到界面上的那半句**留档**（用户亲眼看到的东西），但**不进对话**：
            // text_msgs 留空 + 行上带 cut——点「继续」是重开一轮，不是把它当发言续写。
            let visible = match done.raw.find('{') {
                Some(i) => done.raw[..i].to_string(),
                None => done.raw.clone(),
            };
            let think = if reasoning.is_empty() {
                done.reasoning.clone()
            } else {
                reasoning.clone()
            };
            if !visible.trim().is_empty() || !think.trim().is_empty() {
                push_round!(Round {
                    reply: reply_id,
                    text: visible,
                    reasoning: think,
                    text_msgs: Vec::new(),
                    raw: String::new(),
                    tool: None,
                    finish: done.finish.clone(),
                    error: None,
                    verb: None,
                    degraded: false,
                    cut: true,
                    usage,
                });
            }
        }
        // 调用失败（超时 / 网络）：**不是模型的回复**——这一轮不解析信封、不执行工具、不落转录，只把原因带回。
        // 为什么必须短路：错误文本若被当成发言吸收，核心按转录派生的"下一步该谁说话"就歪了。
        if let Some(err) = done.error.clone().filter(|_| !user_stopped) {
            push_round!(Round {
                reply: reply_id,
                text: String::new(),
                reasoning: String::new(),
                text_msgs: Vec::new(),
                raw: String::new(),
                tool: None,
                finish: String::new(),
                error: Some(err),
                verb: None,
                degraded: false,
                cut: false,
                usage,
            });
            return rounds;
        }
        // 非流式供应商不回 Chunk，使用响应里的思维链。
        if reasoning.is_empty() {
            reasoning = done.reasoning.clone();
        }
        // 结束原因如实带回：被长度截断要落日志——事后才判定得出"是截断还是模型自己写错"。
        let finish = done.finish.clone();
        let truncated = done.truncated();
        let calls = done.calls.clone();
        let raw = done.raw;
        if truncated && let Some(t) = tools.as_deref_mut() {
            t.log.warn(
                "engine::converse",
                &render(
                    Lang::source(),
                    &Note::info(codes::AGENT_LENGTH_TRUNCATED_LOG)
                        .arg("finish", &finish)
                        .arg("round", rounds.len() + 1)
                        .arg("chars", raw.chars().count()),
                ),
            );
        }
        let mut reply = envelope::parse(&raw);
        // 被中断的那一轮：已经流到界面上的半句只作为 cut 行留档，**不当发言进对话**
        // （「继续」是重开一轮，不是续写半句）。流到一半的 tool_call 仍要落「未执行」行，所以下面照走。
        let dialog_raw = if user_stopped {
            String::new()
        } else {
            raw.clone()
        };
        // 手写信封不合法时**先**问修复端口：只做无歧义的修补（默认实现只转义字符串里的裸控制字符）；修好并重新解析成
        // 合法工具信封 = 本轮照常执行工具，修不了走"失败工具行"；封顶后、用户中止、自由格式工具（patch）都不修。
        let freeform_tool = reply
            .tools
            .iter()
            .any(|t| crate::units::pure::tool_names::api::is_freeform(&t.name));
        let mut repaired: Option<String> = None;
        if !aborted
            && !freeform_tool
            && let Some(kind) = reply.tools.first().and_then(|t| t.malformed.clone())
            && let Some(ctx) = tools.as_deref_mut()
        {
            let out = ctx.llm.repair(&raw, &kind);
            if let Some(text) = out.repaired.as_deref() {
                let again = envelope::parse(text);
                if !again.tools.is_empty() && again.tools.iter().all(|t| t.malformed.is_none()) {
                    reply = again;
                    repaired = Some(out.what.join("；"));
                }
            }
        }
        // ── 讨论席的**表态**：这一轮就是它的发言——不执行任何调用，本回合到此收尾（与单 agent 末轮同一形态）──
        // 两条通道各认各的：native 从结构化槽位认动词，信封从信封自己的动词字段认（散文不算表态）。
        if verbs && !user_stopped {
            let from_envelope = |r: &envelope::Reply| -> Option<(Verb, String, bool)> {
                if r.degraded {
                    None
                } else if r.verb != Verb::Tool {
                    // 旧控制信封仍能读（测试与既有脚本）；新提示词只教工具形态。
                    Some((r.verb, r.text.clone(), false))
                } else {
                    // 工具形态：say / agree / leave / ask 也是普通工具调用。
                    r.tools
                        .iter()
                        .find_map(|c| verb_of(&c.name).map(|v| (v, arg_text(&c.args_json), false)))
                }
            };
            let said: Option<(Verb, String, bool)> = if mode.native_surface() {
                calls
                    .iter()
                    .find_map(|c| verb_of(&c.name).map(|v| (v, arg_text(&c.args_json), false)))
                    .or_else(|| from_envelope(&reply))
            } else {
                from_envelope(&reply)
            };
            if let Some((verb, text, degraded)) = said {
                let has_line = !text.trim().is_empty() || !reasoning.trim().is_empty();
                let text_msgs = if has_line {
                    vec![Msg::assistant(text.trim().to_string())]
                } else {
                    Vec::new()
                };
                push_round!(Round {
                    reply: reply_id,
                    text,
                    reasoning,
                    text_msgs,
                    raw: String::new(),
                    tool: None,
                    finish,
                    error: None,
                    verb: Some(verb),
                    degraded,
                    cut: false,
                    usage,
                });
                return rounds;
            }
        }
        // ── 信封通道：供应商偶尔把调用放进原生槽位：两套形态互斥，不能执行，但也绝不静默丢——
        // 落一条失败工具行 + warn，让模型改写信封重发（否则正文停在冒号，没有任何错误行）。
        if mode == crate::units::pure::registry_model::api::ToolMode::Envelope
            && !calls.is_empty()
            && reply.tools.is_empty()
            && let Some(ctx) = tools.as_deref_mut()
        {
            let c = &calls[0];
            ctx.log.warn(
                "engine::converse",
                &render(
                    Lang::source(),
                    &Note::info(codes::AGENT_ENVELOPE_NATIVE_LOG)
                        .arg("count", calls.len())
                        .arg("finish", &finish),
                ),
            );
            let view = ToolCallView {
                speaker: speaker.to_string(),
                module: String::new(),
                name: c.name.clone(),
                ok: false,
                severity: crate::kernel::api::note::Severity::Error,
                notes: Vec::new(),
                args: c.args_json.clone(),
                output: render(
                    Lang::source(),
                    &Note::info(codes::AGENT_ENVELOPE_NATIVE_REFUSED)
                        .arg("name", &c.name)
                        .arg("finish", &finish)
                        .arg(
                            "example",
                            "{\"type\":\"tool\",\"name\":\"...\",\"args\":{...}}",
                        ),
                ),
                call_id: String::new(),
                reply: reply_id,
                observations: Vec::new(),
                shell: None,
            };
            let msgs_of = reply_msgs(mode, &dialog_raw, std::slice::from_ref(&view));
            for m in &msgs_of {
                msgs.push(m.clone());
            }
            on_tool(&view);
            push_round!(Round {
                reply: reply_id,
                text: if user_stopped {
                    String::new()
                } else {
                    reply.text.clone()
                },
                reasoning: std::mem::take(&mut reasoning),
                text_msgs: vec![msgs_of[0].clone()],
                raw: dialog_raw.clone(),
                tool: Some(ToolRun {
                    view,
                    msgs: vec![msgs_of[1].clone()],
                }),
                finish,
                error: None,
                verb: None,
                degraded: false,
                cut: false,
                usage,
            });
            return rounds;
        }

        // ── 原生通道：工具调用来自供应商的结构化槽位（不解析信封）──
        if mode.native_surface()
            && let Some(ctx) = tools.as_deref_mut()
        {
            // ① 有原生调用：逐个执行，各成一条工具行；助手消息如实记下"它调了什么"（回放与下一轮都看得到）
            if !calls.is_empty() {
                // 自由格式工具（patch）的正文在 body 参数里：原生协议要求参数是 JSON 对象，正文就成了 JSON 字符串。
                // 模型漏转义时核心先按无歧义方式补好；补不了就落一条说清原因的失败行，绝不退化成空串喂给工具。
                let plan: Vec<Planned> = calls
                    .iter()
                    .map(|c| {
                        let (module, tool) = decls
                            .wire
                            .get(&c.name)
                            .cloned()
                            .unwrap_or((None, c.name.clone()));
                        if !crate::units::pure::tool_names::api::is_freeform(&tool) {
                            return Planned::new(module, tool, c.args_json.clone());
                        }
                        match decode_freeform(ctx, &tool, &c.args_json) {
                            Ok((body, note)) => Planned {
                                note,
                                ..Planned::new(module, tool, body)
                            },
                            Err(why) => Planned {
                                fault: Some(why),
                                ..Planned::new(module, tool, c.args_json.clone())
                            },
                        }
                    })
                    .collect();
                // 调度：**连续**声明可并发的调用合成一批并发跑，其余各自独占（写入类因此是批次之间的屏障）。
                // 结果按原始下标返回，随后一律按原序回填——并发只影响执行，不影响上下文里的顺序。
                note_unauthorized(ctx, &plan, sink);
                let budget = if user_stopped {
                    ResultBudget::full()
                } else {
                    ResultBudget::for_batch(
                        window,
                        usage.map(|u| u.total_tokens).unwrap_or(0),
                        plan.len(),
                    )
                };
                let done = if user_stopped {
                    refused_batch(&plan)
                } else {
                    run_batch(ctx, &plan, ask, cancel, budget)
                };
                // 先按原序把工具行建好（执行已经做完），再让**唯一那处**构造函数产出这一回复的消息：
                // 被中断的那一轮正文已作为 cut 行留档，这里只留「未执行」工具行、正文置空、不进对话。
                let reply_text = if user_stopped {
                    String::new()
                } else {
                    reply.text.clone()
                };
                let mut views: Vec<ToolCallView> = calls
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let (label, mut outcome, observations, mut shell) = done[i].clone();
                        // 模型可见的最末一处：与执行侧共用同一批预算（执行侧已收过的原样放回）。
                        cap_result_with(
                            &mut outcome,
                            continuation_for(&label, &plan[i].tool),
                            budget,
                        );
                        // 核心替它补过转义就明说一句：模型才知道下次别把裸换行写进 JSON 字符串。
                        if let Some(note) = &plan[i].note {
                            outcome.output.push_str(&format!("\n（{note}）"));
                        }
                        if let Some(facts) = shell.as_mut() {
                            facts.truncated =
                                crate::units::business::tools::api::truncated(&outcome.notes);
                        }
                        ToolCallView {
                            speaker: speaker.to_string(),
                            module: label,
                            name: plan[i].tool.clone(),
                            ok: outcome.ok,
                            severity: outcome.severity,
                            notes: outcome.notes.clone(),
                            args: plan[i].args.clone(),
                            output: outcome.output,
                            call_id: c.id.clone(),
                            reply: reply_id,
                            observations,
                            shell,
                        }
                    })
                    .collect();
                note_repeat_failures(&rounds, &mut views);
                let msgs_of = reply_msgs(ctx.face.mode, &reply_text, &views);
                for m in &msgs_of {
                    msgs.push(m.clone());
                }
                for (i, view) in views.into_iter().enumerate() {
                    on_tool(&view);
                    push_round!(Round {
                        reply: reply_id,
                        // 正文只挂在本回复的第一条工具行上（只显示一条，不重复）
                        text: if i == 0 {
                            reply_text.clone()
                        } else {
                            String::new()
                        },
                        reasoning: std::mem::take(&mut reasoning),
                        text_msgs: if i == 0 {
                            vec![msgs_of[0].clone()]
                        } else {
                            Vec::new()
                        },
                        // 助手消息正文 = 这一回复的原文（每条回复只带一份）
                        raw: if i == 0 {
                            reply_text.clone()
                        } else {
                            String::new()
                        },
                        tool: Some(ToolRun {
                            view,
                            msgs: vec![msgs_of[i + 1].clone()],
                        }),
                        finish: finish.clone(),
                        error: None,
                        verb: None,
                        degraded: false,
                        cut: false,
                        usage,
                    });
                }
                continue;
            }
            // ② 没有原生调用却写了信封：**不执行**（两套形态互斥），但也不静默丢掉意图
            {
                if let Some(inv) = reply.tools.first().cloned() {
                    let view = ToolCallView {
                        speaker: speaker.to_string(),
                        module: inv.module.clone().unwrap_or_default(),
                        name: inv.name.clone(),
                        ok: false,
                        severity: crate::kernel::api::note::Severity::Error,
                        notes: Vec::new(),
                        args: inv.args_json.clone(),
                        output: render(
                            Lang::source(),
                            &Note::info(codes::AGENT_NATIVE_ENVELOPE_REFUSED),
                        ),
                        call_id: String::new(),
                        reply: reply_id,
                        observations: Vec::new(),
                        shell: None,
                    };
                    on_tool(&view);
                    // 这条没有合法原生 id（模型是手写的信封）：走文本形状，不能发 role=tool。
                    let msgs_of = reply_msgs(mode, &dialog_raw, std::slice::from_ref(&view));
                    for m in &msgs_of {
                        msgs.push(m.clone());
                    }
                    push_round!(Round {
                        reply: reply_id,
                        text: if user_stopped {
                            String::new()
                        } else {
                            reply.text.clone()
                        },
                        reasoning,
                        text_msgs: vec![msgs_of[0].clone()],
                        raw: dialog_raw.clone(),
                        tool: Some(ToolRun {
                            view,
                            msgs: vec![msgs_of[1].clone()],
                        }),
                        finish: finish.clone(),
                        error: None,
                        verb: None,
                        degraded: false,
                        cut: false,
                        usage,
                    });
                    continue;
                }
            }
        }
        // 信封这一线的分派依据：不合法时恰好一条（见 envelope::build_invokes），合法时为空。
        let malformed = reply.tools.first().and_then(|t| t.malformed.clone());
        match malformed.clone() {
            // 信封不合法（缺 name / 混用两种形态 / calls 为空 / 没写完…）：**一个工具都不执行**，
            // 但记一条失败的工具行把"哪里不合法"回注给模型（下一轮自己改）。同样计入上限，不会死循环。
            _ if malformed.is_some() && tools.is_some() => {
                let inv = reply.tools.first().cloned().expect("上臂已判非空");
                // 回执按判定出的类别给修法（未闭合 / 裸控制字符 / 语法错 / 字段不合法）。
                let mut why = crate::units::business::llm::api::malformed_report(
                    inv.malformed.as_ref().expect("上臂已判存在"),
                );
                // 供应商说是长度截断：那"写坏 JSON"就不是模型的错，改法也不同（分次写/拆小步骤）。
                if truncated {
                    why.push('\n');
                    why.push_str(&render(
                        Lang::source(),
                        &Note::info(codes::AGENT_MALFORMED_TRUNCATED_NOTE),
                    ));
                }
                let view = ToolCallView {
                    speaker: speaker.to_string(),
                    module: inv.module.clone().unwrap_or_default(),
                    name: inv.name.clone(),
                    ok: false,
                    severity: crate::kernel::api::note::Severity::Error,
                    notes: Vec::new(),
                    args: inv.args_json.clone(),
                    output: why,
                    call_id: String::new(),
                    reply: reply_id,
                    observations: Vec::new(),
                    shell: None,
                };
                on_tool(&view);
                let msgs_of = reply_msgs(mode, &dialog_raw, std::slice::from_ref(&view));
                for m in &msgs_of {
                    msgs.push(m.clone());
                }
                push_round!(Round {
                    reply: reply_id,
                    text: if user_stopped {
                        String::new()
                    } else {
                        reply.text.clone()
                    },
                    reasoning,
                    text_msgs: vec![msgs_of[0].clone()],
                    raw: dialog_raw.clone(),
                    tool: Some(ToolRun {
                        view,
                        msgs: vec![msgs_of[1].clone()],
                    }),
                    finish: finish.clone(),
                    error: None,
                    verb: None,
                    degraded: true,
                    cut: false,
                    usage,
                });
            }
            // 合法信封：**一次回复里的多个调用一起执行**（同一套声明并发调度），各成一条工具行。
            _ if tools.is_some() && !reply.tools.is_empty() => {
                let ctx = tools.as_deref_mut().expect("上臂已判存在");
                let invokes = reply.tools.clone();
                // 自由格式工具（patch）只能单发：它的输入是**信封之后的那段正文**（不必转义），
                // 显示正文只认信封**之前**那段——补丁内容不该被当成 AI 发言渲染出来。
                if invokes.len() == 1
                    && crate::units::pure::tool_names::api::is_freeform(&invokes[0].name)
                {
                    reply.text = invokes[0].lead.clone();
                }
                let plan: Vec<Planned> = invokes
                    .iter()
                    .map(|t| {
                        // 自由格式的正文在信封之后（不必转义），普通工具的参数仍是一段 JSON。
                        let args = if crate::units::pure::tool_names::api::is_freeform(&t.name) {
                            t.body.clone()
                        } else {
                            t.args_json.clone()
                        };
                        Planned::new(t.module.clone(), t.name.clone(), args)
                    })
                    .collect();
                // 内置工具（read/write/edit/grep）优先且不属于任何模块；外部工具按模块定 cwd。
                note_unauthorized(ctx, &plan, sink);
                let budget = if user_stopped {
                    ResultBudget::full()
                } else {
                    ResultBudget::for_batch(
                        window,
                        usage.map(|u| u.total_tokens).unwrap_or(0),
                        plan.len(),
                    )
                };
                let done = if user_stopped {
                    refused_batch(&plan)
                } else {
                    run_batch(ctx, &plan, ask, cancel, budget)
                };
                // 修过信封就如实标注在回执最前面（模型与用户都能看到核心没有瞎猜）
                let annotate = |outcome: ToolOutcome| -> ToolOutcome {
                    match repaired.as_deref() {
                        Some(what) if !what.is_empty() => {
                            let repaired = render(
                                Lang::source(),
                                &Note::info(codes::AGENT_ENVELOPE_REPAIRED).arg("what", what),
                            );
                            ToolOutcome {
                                ok: outcome.ok,
                                severity: outcome.severity,
                                output: format!("{}\n{}", repaired, outcome.output),
                                notes: outcome.notes,
                            }
                        }
                        _ => outcome,
                    }
                };
                let mut views: Vec<ToolCallView> = plan
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let (label, outcome, observations, mut shell) = done[i].clone();
                        let mut outcome = annotate(outcome);
                        // 与原生通道同一处预算：信封通道的回执也收进同一批剩余空间（read / 模块工具的续读提示各按能力给）。
                        cap_result_with(&mut outcome, continuation_for(&label, &p.tool), budget);
                        if let Some(facts) = shell.as_mut() {
                            facts.truncated =
                                crate::units::business::tools::api::truncated(&outcome.notes);
                        }
                        ToolCallView {
                            speaker: speaker.to_string(),
                            module: label,
                            name: p.tool.clone(),
                            ok: outcome.ok,
                            severity: outcome.severity,
                            notes: outcome.notes.clone(),
                            args: p.args.clone(),
                            output: outcome.output,
                            call_id: String::new(),
                            reply: reply_id,
                            observations,
                            shell,
                        }
                    })
                    .collect();
                note_repeat_failures(&rounds, &mut views);
                let msgs_of = reply_msgs(mode, &dialog_raw, &views);
                for m in &msgs_of {
                    msgs.push(m.clone());
                }
                // 按原序回填：每条调用一条工具行（多调用时正文只挂第一条）。
                // text = 信封之外的那段正文（可能为空；信封 JSON 已被 parse 剥掉，永不进 text）。
                for (i, view) in views.into_iter().enumerate() {
                    on_tool(&view);
                    push_round!(Round {
                        reply: reply_id,
                        text: if i == 0 && !user_stopped {
                            reply.text.clone()
                        } else {
                            String::new()
                        },
                        reasoning: std::mem::take(&mut reasoning),
                        text_msgs: if i == 0 {
                            vec![msgs_of[0].clone()]
                        } else {
                            Vec::new()
                        },
                        raw: if i == 0 {
                            dialog_raw.clone()
                        } else {
                            String::new()
                        },
                        tool: Some(ToolRun {
                            view,
                            msgs: vec![msgs_of[i + 1].clone()],
                        }),
                        finish: finish.clone(),
                        error: None,
                        verb: None,
                        degraded: false,
                        cut: false,
                        usage,
                    });
                }
            }
            // 无工具环境 / 模型不再发起调用：按原文口径如实收录（信封已被剥掉，显示文本里不会有 JSON），循环终止。
            _ => {
                // 被中断的那一轮：可见的半句已经作为 cut 行留档，这里不再收一条 assistant
                // （否则「继续」会把半句当发言接着写）。
                if user_stopped {
                    return rounds;
                }
                // 只有会出文本行（有正文或思维链）时才往历史里放这条 assistant，
                // 否则实时历史会比重建历史多一条空消息。
                let text = reply.text;
                let has_line = !text.trim().is_empty() || !reasoning.trim().is_empty();
                let text_msgs = if has_line {
                    vec![Msg::assistant(text.trim().to_string())]
                } else {
                    Vec::new()
                };
                push_round!(Round {
                    reply: reply_id,
                    text,
                    reasoning,
                    text_msgs,
                    raw: String::new(),
                    tool: None,
                    finish,
                    error: None,
                    verb: None,
                    degraded: reply.degraded || reply.verb == Verb::Tool,
                    cut: false,
                    usage,
                });
                return rounds;
            }
        }
    }
}

/// 目的：一轮的转录行：文本行（有正文/思维链时）+ 工具行（有工具时）。
///   **不依赖 `&mut self`**：它由逐轮回调在 `converse_with` 内部调用，那时 `self` 已被拆开。
///   行号从 `next_line` 递增（回调里记不了账，所以由调用方在回合收尾时按同一批行补 marks）。
///   `turn` = 这一行属于哪个回合（讨论席的回合号）；None = 用该轮自己的回复号（单 agent 每轮各成回合）。
///   **行格式只有这一处定义**：单 agent 与讨论席的行都从这里出（回档按同一口径解析回发言）。
pub fn build_round_lines(
    id: &str,
    round: &Round,
    next_line: &std::cell::Cell<u64>,
    turn: Option<u64>,
) -> Vec<LineView> {
    let text = round.text.trim().to_string();
    let has_line = !text.is_empty() || !round.reasoning.trim().is_empty();
    let truncated = round.truncated();
    let mut reasoning = if round.reasoning.trim().is_empty() {
        None
    } else {
        Some(round.reasoning.clone())
    };
    // 回合号：讨论席一轮一个回合号（整场工作单调递增）；单 agent 的每一轮各成"回合"（回档按它对齐）。
    let turn = turn.unwrap_or(round.reply);
    // 说话人与动词是**结构化字段**（正文里不再带 [谁:动词] 标签）；渲染由 LineView::render 拼回。
    let speaker = id.to_string();
    let verb = round.verb.map(verb_tag).unwrap_or_default();
    let make = |line: String,
                verb: &str,
                kind: &str,
                reasoning: Option<String>,
                tool: Option<ToolCallView>| {
        let num = next_line.get();
        next_line.set(num + 1);
        LineView {
            id: num,
            reply: round.reply,
            line,
            speaker: speaker.clone(),
            verb: verb.to_string(),
            kind: kind.to_string(),
            reasoning,
            raw: String::new(),
            tool,
            degraded: false,
            cut: false,
            system: false,
            task: false,
            turn,
            payload: None,
        }
    };
    let mut out = Vec::new();
    let text_line = |reasoning: &mut Option<String>, out: &mut Vec<LineView>| {
        // 工具轮没有正文时，思维链必须挂到工具行，不能额外造一条空回答行。
        if !has_line || (text.is_empty() && round.tool.is_some()) {
            return;
        }
        // 正文 = 内容本身（说话人/动词在字段里）；被中断/被截断的说明照样跟在正文后。
        let mut line = text.clone();
        if round.cut {
            line.push_str(&render(Lang::source(), &Note::info(codes::TRANSCRIPT_CUT)));
        }
        if truncated {
            line.push_str(&render(
                Lang::source(),
                &Note::info(codes::TRANSCRIPT_TRUNCATED),
            ));
        }
        let mut v = make(line, verb, "msg", reasoning.take(), None);
        // 半句只给人看：行上带结构化标记，重建与回放据此把它挡在对话之外。
        v.cut = round.cut;
        out.push(v);
    };
    match &round.tool {
        Some(run) => {
            // 先出「思考+正文」文本行（只有信封没有正文/思维链时不出空行）。
            text_line(&mut reasoning, &mut out);
            let status = if run.view.ok { "ok" } else { "fail" };
            // 没有文本行时思维链挂到工具行上，不丢。
            // 工具行自带调用视图（呈现层按卡片渲染）：说话人已知，动词留空（不是一次表态）。
            out.push(make(
                render(
                    Lang::source(),
                    &Note::info(codes::TOOLS_RESULT)
                        .arg("label", run.view.label())
                        .arg("status", status),
                ),
                "",
                "tool",
                reasoning.take(),
                Some(run.view.clone()),
            ));
        }
        None => text_line(&mut reasoning, &mut out),
    }
    // 助手消息原文是**回复级事实**：只挂在该回复的首行（有正文时是正文行，纯工具轮是工具行）。
    if !round.raw.is_empty()
        && let Some(first) = out.first_mut()
    {
        first.raw = round.raw.clone();
    }
    out
}
