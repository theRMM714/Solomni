//! 目的：Turn 的会话收放与子会话派生——节点同步执行、按父会话造子会话、代理收尾通知与用量累计。
//! 管：`drive_node` / `spawn_agent_session` / `notify_proxy_of_child` / `put_single` / `put_single_recorded` / `abort_running`。
//! 不管：回合收发（turn.rs）、生成线程（generation）、准入与重建（admit / rebuild）。
//! 联动：CLI 与测试走 `drive_node`；代理子会话收尾走 `notify_proxy_of_child`；生成线程交回走 `put_single`。

use crate::kernel::ports::HostProbe;
use crate::units::business::catalog::registry::api::Registry;
#[cfg(test)]
use crate::units::business::conversation::session::api::work_root;
use crate::units::business::session_model::api::UsageTotals;
#[cfg(test)]
use crate::units::business::session_model::api::{RunState, ServiceSpec, SessionMeta};
use crate::units::business::transcript::api::SessionEvent;
use crate::units::business::turn_state::api::{Session, Turn};

impl Turn {
    /// 目的：为一个 agent 建它的子会话（测试夹具）：复用"按 meta 重建"的整条装配路径。
    #[cfg(test)]
    pub(crate) fn spawn_agent_session(
        &mut self,
        parent: &str,
        agent: &str,
        registry: &dyn Registry,
        probe: &dyn HostProbe,
    ) -> Result<String, String> {
        let (pmeta, _) = self.history.load(parent)?;
        let a = pmeta
            .agents
            .iter()
            .find(|x| x.name == agent)
            .cloned()
            .ok_or_else(|| format!("名单里没有 {}", agent))?;
        let child = format!("{}--{}", parent, agent);
        if let Ok((existing, _)) = self.history.load(&child) {
            return Ok(existing.name);
        }
        let mut child_spec = ServiceSpec::plain("", "");
        child_spec.kind = pmeta.spec.kind.clone();
        child_spec.tools = pmeta.spec.tools.clone();
        child_spec.injected_tools = pmeta.spec.injected_tools.clone();
        let meta = SessionMeta {
            multi_nodes: None,
            context_docs: Vec::new(),
            usage_totals: Default::default(),
            // 子会话的开关与保底沿**工作根**继承：重建时取自根 meta，这两格只是占位。
            context_freshness: false,
            freshness_keep_percent: 80,
            name: child.clone(),
            spec: child_spec,
            delegate: false,
            modules: a.modules.clone(),
            task: pmeta.task.clone(),
            ts: crate::kernel::api::procs::unix_seconds(),
            agents: vec![a.clone()],
            sandbox: pmeta.sandbox.clone(),
            facts: pmeta.facts.clone(),
            access: pmeta.access.clone(),
            permission: Default::default(),
            parent: Some(parent.to_string()),
            node: None,
            delegation: None,
            thinking: None,
            run: RunState::Active,
            workspace: pmeta.workspace.clone(),
            worktree: pmeta.worktree,
        };
        let work = work_root(self.history.as_ref(), parent)?;
        self.workspace
            .ensure_layout(&pmeta.workspace.id, &work, std::slice::from_ref(&a.name))?;
        self.history.create(&meta)?;
        self.ensure_session(&child, registry, probe)?;
        Ok(child)
    }

    /// 目的：代理模式：一个子会话停下了 → 往**代理会话**写一条通知行（只写这一条，不转发子会话转录）。
    ///  返回被通知的代理会话名；父不是代理会话（协作节点等）就返回 None、什么都不做。
    pub(crate) fn notify_proxy_of_child(&mut self, child: &str) -> Option<String> {
        let (meta, _) = self.history.load(child).ok()?;
        let parent = meta.parent.clone()?;
        let (pm, _) = self.history.load(&parent).ok()?;
        if !pm.is_proxy() {
            return None;
        }
        let mut ps = self.take_single(&parent).ok()?;
        // 停在门上时把**那张卡与它的选项 id 一并说出**：代理要代答就得按选项 id 答（否则只能等用户）。
        let gate = self
            .desk_of(child)
            .queue()
            .map(|q| {
                format!(
                    "；它停在等你答的那张卡上：card={}，问「{}」，选项：{}。要代答就 send_session_message（kind=user_reply，reply=<选项 id>）",
                    q.card.id,
                    q.card.message.title,
                    q.card
                        .options
                        .iter()
                        .map(|o| o.id.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                )
            })
            .unwrap_or_default();
        let mut evs = ps.note_task(&format!(
            "[子会话] {} 这一轮结束{}。要看它说了什么用 read_session_messages（0 = 最新）；要它继续或返工用 send_session_message。",
            child, gate
        ));
        self.put_single(&parent, ps);
        self.record_events(&parent, &mut evs);
        Some(parent)
    }

    /// 目的：生成结束**交回**：重新插入 + 解除"生成中"。
    ///  转录**已由工作线程按"一轮一次"的粒度增量落盘**（见 `Persister`），这里不重复落。
    ///  返回：若这是个**子会话**，返回它的父会话（调用方据此叫醒父会话）。
    pub(crate) fn put_single(
        &mut self,
        sid: &str,
        mut s: crate::units::business::agentloop::api::AgentSession,
    ) -> Option<String> {
        let usage_delta = s.take_usage_delta();
        self.unmark_running(sid);
        self.put(sid.to_string(), Session::Single(s));
        self.flush_usage_totals(sid, usage_delta);
        self.clear_usage(sid);
        let (meta, _) = self.history.load(sid).ok()?;
        let parent = meta.parent.clone()?;
        // 代理模式的父：把"这个子会话停下了"如实告诉它（**不转发子会话转录**），
        // 由调用方按形态叫醒父会话。
        let _ = self.notify_proxy_of_child(sid);
        Some(parent)
    }

    /// 目的：同步路径的交回：整段落盘（同步跑不经过工作线程，所以没有逐轮增量落盘那一步）。
    #[cfg(test)]
    pub(crate) fn put_single_recorded(
        &mut self,
        sid: &str,
        mut s: crate::units::business::agentloop::api::AgentSession,
        events: &[SessionEvent],
    ) {
        let usage_delta = s.take_usage_delta();
        self.unmark_running(sid);
        self.put(sid.to_string(), Session::Single(s));
        self.flush_usage_totals(sid, usage_delta);
        self.clear_usage(sid);
        let mut ev = events.to_vec();
        self.record_events(sid, &mut ev);
    }

    /// 目的：把这一回合**真实花掉**的用量并进会话 meta 的累计（面板的累计输入 / 输出读它）。
    /// 约束：只写本会话自己的 meta（子会话花的花在子会话身上）；回档、折叠、压缩都不动它。
    fn flush_usage_totals(&self, sid: &str, delta: UsageTotals) {
        if delta.is_empty() {
            return;
        }
        let Ok(mut meta) = self.history.meta(sid) else {
            return;
        };
        meta.usage_totals.add(delta);
        if let Err(e) = self.history.save_meta(&meta) {
            self.log.warn(
                "turn::usage",
                &format!("累计用量写回失败（{}）：{}", sid, e),
            );
        }
    }

    /// 目的：生成线程崩溃：会话对象随线程一起没了，但**转录在盘上**。
    ///  只解除"生成中"，下次访问按落盘转录重建——绝不把会话卡在"生成中"。
    pub(crate) fn abort_running(&mut self, sid: &str) {
        self.unmark_running(sid);
        self.clear_usage(sid);
    }

    /// 目的：回答队首那张卡（工具级确认）：校验、出队、唤醒等待方，并把回答与换卡事件落盘。
    pub fn answer_card(
        &mut self,
        sid: &str,
        card: &str,
        option: &str,
        note: &str,
    ) -> Result<Vec<SessionEvent>, String> {
        let Some(door) = self.desk().peek_gate(sid) else {
            return Err("[裁决] 现在没有等你定的事。".to_string());
        };
        let mut evs = door.answer(card, option, note)?;
        self.record_events(sid, &mut evs);
        Ok(evs)
    }

    /// 目的：当前挂着的那一队裁决（没有挂起 = None）：呈现层按它渲染，回答按**队首**认卡。
    pub fn open_queue(
        &mut self,
        sid: &str,
        registry: &dyn Registry,
        probe: &dyn HostProbe,
    ) -> Result<Option<crate::units::business::transcript::api::DecisionQueue>, String> {
        // 生成中的会话不在表里（对象在工作线程手里）：**队不跟着走**——工具级确认正是"生成中"问的，
        // 所以这一刻照样取得到（否则呈现层在生成中取不到卡，就答不了那一问）。
        if !self.is_running(sid) {
            self.ensure_session(sid, registry, probe)?;
        }
        Ok(self.desk().peek_gate(sid).and_then(|d| d.queue()))
    }
}
