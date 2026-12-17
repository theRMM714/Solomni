//! 目的：回合收发——把成员的回复喂回状态机（feed_with）、取出待问的一步（take_pending_ask）、把一张已出队的回答落到业务上（dispose）以及核心的核实环境与通道参数（verify_env / disc_opts）。
//! 管：成员回合结果进状态机的入口；提问取出与回答落地；核实环境与通道参数的取用。
//! 不管：状态机本体（discussion.rs / collab.rs）；模型调用与工具执行机制。
//! 联动：被 CollabSession 消费；裁决通道见 docs/session/session-model.md 的「请用户裁决：一个形状，一条队，两种时序」。

use super::collab::*;
use crate::units::business::collab::domain::gates::{
    OPT_ASK_REPLY, OPT_BEGIN, OPT_BEGIN_ALLOW, OPT_NODE_REWORK, OPT_NODE_SAY, OPT_PLAN_SAY,
    OPT_PLAN_START, OPT_SLATE_CANCEL, OPT_SLATE_CONFIRM, Pending,
};
use crate::units::business::collab::service::discussion::TurnOut;
use crate::units::business::transcript::api::{LineView, SessionEvent};
use crate::units::pure::registry_model::api::AgentMeta;
use std::sync::Arc;

use super::lines::*;
impl CollabSession {
    /// 目的：核心把某个成员回合的结果**交回来**：吸收、外送、继续泵（驱动权在核心，见 session-model.md 二之二）。
    ///   调用前核心应把该回合的核实行落进**该 agent 自己的会话**（它们不属于主会话）。
    pub fn feed_with(
        &mut self,
        i: usize,
        turn: crate::units::business::agentloop::api::MemberTurn,
        turn_id: u64,
        sink: &mut dyn FnMut(SessionEvent),
    ) {
        let next_line = std::cell::Cell::new(self.next_line);
        let handed = std::cell::Cell::new(0usize);
        let mut on_lines = |lines: &[LineView], s: &mut dyn FnMut(SessionEvent)| {
            emit_new_lines(lines, &next_line, &handed, s);
        };
        let out = self.disc.as_mut().expect("disc 已确认存在").feed(
            i,
            turn,
            turn_id,
            &mut on_lines,
            sink,
        );
        self.next_line = next_line.get();
        self.emitted += handed.get();
        // 兜底：feed 提前返回时把剩下的行补齐；已交出去过的不会再出。
        if let Some(d) = self.disc.as_ref() {
            push_delta(d, &mut self.emitted, &mut self.next_line, sink);
        }
        if let Some(TurnOut::AskUser { member, question }) = out {
            self.ask_user(Pending::Ask { member, question }, sink);
            return;
        }
        self.pump_with(sink);
    }

    /// 目的：泵让出的那一步（该问谁、给它什么上下文）——流程面在此取走并补齐驱动要的参数。
    ///   约束：只有这一个出口；驱动不再自己拼「谁 / 什么参数」，见 `session::api::Flow`。
    pub(crate) fn take_pending_ask(
        &mut self,
    ) -> Option<(usize, String, Vec<crate::units::business::llm::api::Msg>)> {
        self.pending_ask.take()
    }

    /// 目的：第 i 个成员的 agent 名（核心据此拼出它的会话名 <工作>--<agent>）。
    pub fn member_id(&self, i: usize) -> Option<String> {
        self.disc.as_ref()?.member_id(i).map(|s| s.to_string())
    }

    /// 目的：第 i 个成员这一回合的身份（段 + 角色；成员会话按它渲染身份块、发工具面）。
    pub fn member_identity_at(
        &self,
        i: usize,
    ) -> Option<crate::units::business::turn_state::api::Identity> {
        let m = self.disc.as_ref()?.members.get(i)?;
        Some(crate::units::business::turn_state::api::Identity::new(
            &m.params.loop_id,
            &m.params.role,
        ))
    }

    /// 目的：核实用的小工具环境（只读）：按参与者位现装一份，交给核心操作的 `verify` 形参。
    ///   为什么要它：核心操作（出方案 / 节点验收…）也常需要"先看看现场再下结论"，
    ///   而核心不是 member、手里没有工具环境——没有它，模型一想核实就被判"没调用 X"而整步中断。
    /// 约束：本单元不自己拼工具面——装配在 `agentloop` 的 `verify_tools`（见 docs/session/session-model.md）。
    pub(crate) fn verify_env(
        &self,
        seat: &str,
    ) -> Option<Box<dyn crate::units::business::agentloop::api::CoreVerify>> {
        let sb = self.sandboxes.list.first()?;
        let commands = self.systools.command_book();
        crate::units::business::agentloop::api::verify_tools(
            &crate::units::business::agentloop::api::VerifySpec {
                bench: sb,
                seat,
                mode: self.core_mode,
                net: false,
                book: self.systools.book(),
                commands: commands.as_ref(),
                tools_this_turn: self
                    .prompts
                    .text(crate::units::business::prompt::api::Segment::ToolsThisTurn),
                prompt: Arc::clone(&self.prompts),
                llm: Arc::clone(&self.llm),
                log: Arc::clone(&self.log),
                tools: Arc::clone(&self.tools),
                exec: crate::units::business::tools::api::host_sandbox(Arc::clone(&self.tools)),
                context: Arc::clone(&self.context),
            },
        )
    }

    /// 目的：本回合的调用选项（流式 + 预算，取全局设置）。
    pub fn disc_opts(&self) -> crate::units::business::llm::api::CompleteOpts<'static> {
        crate::units::business::llm::api::CompleteOpts::plain(self.settings.app.streaming)
            .with_timeout(self.settings.app.llm_timeout_secs)
    }

    /// 目的：开场还没开始过就先开始（核心驱动的第一步）。
    pub fn start_if_needed(&mut self) {
        if let Some(d) = self.disc.as_mut()
            && d.not_started()
        {
            d.start(&self.task);
        }
    }

    /// 目的：回答请教那一关：用户的话进主会话（所有成员下一回合都看得到），接着往下推。
    /// 约束：那一关已由队列出队——这里只管"他的话怎么进业务"，不碰队列。
    pub(crate) fn answer(&mut self, text: &str, sink: &mut dyn FnMut(SessionEvent)) {
        let roots = crate::units::business::workspace::api::ref_roots(&self.sandboxes);
        let text = crate::units::business::prompt::api::rewrite(text, None, &roots);
        if let Some(disc) = self.disc.as_mut() {
            disc.pending_user_answers.push(text);
        }
        self.pump_with(sink);
    }

    /// 目的：把一张**已经出队**的回答落到业务上（处置归发起方）：按选项 id 分派这一关该做什么。
    /// 参数：`ticket` = 队列给的处置票（卡号 / 选项 / 附言 / 这一关的材料与建议）。
    /// 返回：这一关**放行了没有**（true = 开工 / 重派，调用方要接着跑整条流水线）+ 刚定下的名单。
    /// 错误：附言必填的那几关没给附言、选项不在这一关能分派的范围里，都如实拒绝。
    pub fn dispose(
        &mut self,
        ticket: &crate::units::business::turn_state::api::GateTicket,
        sink: &mut dyn FnMut(SessionEvent),
    ) -> Result<(bool, Option<Vec<AgentMeta>>), String> {
        let option = ticket.option.as_str();
        let note = ticket.note.trim().to_string();
        let empty_before = self.roster.is_empty();
        // 这一关是哪一种由发起方解释：队列只搬 kind + payload（见 src/units/business/transcript/domain/events.rs 的 Ask）。
        let (p, advice) = Pending::from_ask(&ticket.ask)
            .ok_or_else(|| format!("这张卡不是本机制发的：{}", ticket.ask.kind))?;
        let nodes = match &p {
            Pending::NodeBlocked { nodes } => nodes.clone(),
            _ => Vec::new(),
        };
        let go = match option {
            // 请教：他的话进主会话（所有成员下一回合都看得到），继续泵；不单独转给那个成员。
            OPT_ASK_REPLY => {
                self.answer(&note, sink);
                false
            }
            OPT_SLATE_CONFIRM | OPT_SLATE_CANCEL => {
                self.confirm_slate(option == OPT_SLATE_CONFIRM, sink);
                false
            }
            OPT_BEGIN | OPT_BEGIN_ALLOW => {
                self.begin(option == OPT_BEGIN_ALLOW, sink);
                false
            }
            // 放行类：他的附言进主会话当反馈，然后才开工 / 重派。
            OPT_PLAN_START => {
                self.note_user(&note, sink);
                self.approve_plan(sink);
                self.resume(sink);
                true
            }
            OPT_NODE_REWORK => {
                self.note_user(&note, sink);
                for n in &nodes {
                    self.reset_node(n);
                }
                self.resume(sink);
                true
            }
            // "先说一句"：他的话进主会话当反馈，**由核心 AI 判这句话是否明确**——
            // 明确才开工 / 重派，模糊就不动、关卡继续挂着（见 session-model.md「请用户裁决」）。
            OPT_PLAN_SAY | OPT_NODE_SAY => self.judge_note(&p, &advice, &note, sink),
            other => return Err(format!("这张卡上没有这个选项：{}", other)),
        };
        // 名单刚由这一答定下来：调用方要把 roster 写回 meta（重建与沙箱归属都读它）。
        let confirmed = (empty_before && !self.roster.is_empty()).then(|| self.roster.to_vec());
        Ok((go, confirmed))
    }

    /// "先说一句"这一条的处理：他的话进主会话当反馈，再由核心 AI 判**是否明确**。
    /// 明确才开工 / 重派；模糊就不动、关卡继续挂着（这一条已经答过，续一张新的接着问）。
    /// 返回：明确到可以放行 = true。
    /// 参数：advice = 上一关带着的建议（续的新卡要带上它，别让建议随出队丢掉）。
    fn judge_note(
        &mut self,
        p: &Pending,
        advice: &str,
        note: &str,
        sink: &mut dyn FnMut(SessionEvent),
    ) -> bool {
        let kind = p.kind();
        let brief = self.decision_brief(p);
        let text = note.to_string();
        sink(crate::units::business::transcript::api::working("核心"));
        let judged = {
            let mut verify_box = self.verify_env("planner");
            let verify = verify_box.as_deref_mut();
            Self::judge_clear(
                &*self.prompts,
                &*self.systools,
                &self.cancel,
                crate::units::business::llm::api::CompleteOpts::plain(self.settings.app.streaming)
                    .with_timeout(self.settings.app.llm_timeout_secs),
                self.core_mode,
                self.core_chat.as_mut(),
                verify,
                kind,
                &brief,
                &text,
                sink,
            )
        };
        sink(crate::units::business::transcript::api::idle());
        self.note_user(note, sink);
        match judged {
            Ok((true, why)) => {
                if !why.trim().is_empty() {
                    self.notice(&format!("[裁决] 照你说的开工：{}", why), sink);
                }
                match p {
                    Pending::PlanReview => {
                        self.approve_plan(sink);
                        self.resume(sink);
                        true
                    }
                    Pending::NodeBlocked { nodes } => {
                        for n in nodes {
                            self.reset_node(n);
                        }
                        self.resume(sink);
                        true
                    }
                    _ => false,
                }
            }
            // 不明确 = **不动**：不自动往下推，这一关续一张新卡接着等他补一句。
            Ok((false, why)) => {
                let note = if why.trim().is_empty() {
                    "[裁决] 我还没听出明确的意思，先不动；请再说一句（要做 / 不要做 / 照哪个走）。"
                        .to_string()
                } else {
                    format!("[裁决] 先不动——{}；请再说一句。", why)
                };
                self.notice(&note, sink);
                self.gate_advice = advice.to_string();
                self.ask_user(p.clone(), sink);
                false
            }
            Err(err) => {
                self.notice(
                    &crate::units::business::transcript::api::interrupted_note(&format!(
                        "判定你的意思时没能问模型（{}）；为稳妥先不动，请再说一句。",
                        err
                    )),
                    sink,
                );
                self.gate_advice = advice.to_string();
                self.ask_user(p.clone(), sink);
                false
            }
        }
    }

    /// 目的：用户的话进**主会话转录**（所有成员的下一回合都看得到）。空话不记。
    pub(crate) fn note_user(&mut self, text: &str, sink: &mut dyn FnMut(SessionEvent)) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let roots = crate::units::business::workspace::api::ref_roots(&self.sandboxes);
        let text = crate::units::business::prompt::api::rewrite(text, None, &roots);
        let line = self.view(LineView::user("", text));
        sink(SessionEvent::Transcript(vec![line]));
    }
}
