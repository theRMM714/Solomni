//! 目的：回合状态——会话在核心线程里的在世表、运行态与创建占位、裁决队、每会话的 shell 活进程槽与生成中用量账本。
//! 管：`Session`（单 agent 会话）的在世表；运行态与创建占位的标记；每会话的裁决通道；
//!   每会话的 shell 活进程槽（同一会话的多次 shell 调用共用一份活进程）；
//!   生成中会话的用量账本句柄（工作线程逐次记账，视图在 meta 累计上叠加这份增量）。
//! 不管：会话对象与装配（`agentloop`）、生成驱动、落盘；谁在什么时候放取会话由 `runtime` 的用例决定。
//! 联动：`runtime` 经 `api` 读写；裁决通道来自本单元的 `api`，shell 槽是 `agentloop::api::ShellSlot`。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use crate::units::business::agentloop::api::{AgentSession, ShellSlot};
use crate::units::business::session_model::api::{SessionId, UsageTotals};
use crate::units::business::turn_state::domain::decisions::{Decisions, Gates, decisions};

/// 目的：一份在世会话的形态：单 agent（含代理会话与子会话）。
pub enum Session {
    /// 目的：单 agent 会话的在世记录。
    Single(AgentSession),
}

/// 目的：核心线程持有的回合状态；一个进程一份，只在核心线程上读写。
pub struct TurnState {
    /// 目的：在世会话表（键是会话名）。
    sessions: HashMap<SessionId, Session>,
    /// 目的：正在生成的会话（生成期间会话本体被取出，表里不留对象）。
    running: BTreeSet<SessionId>,
    /// 目的：核心侧的工作台版本写入占位（会话 id → 占位数）：占位期间拒绝开始生成，
    ///   调用线程的版本 IO 结束后释放；允许同子树多个写动作重叠（版本库内部串行）。
    work_writes: BTreeMap<SessionId, usize>,
    /// 目的：正在创建 / 启动的会话（创建占位，防止并发建同名会话）。
    starting: BTreeSet<String>,
    /// 目的：全会话的裁决通道表（每会话一条，同会话一次只问一条）。
    desk: Arc<dyn Decisions>,
    /// 目的：每会话的 shell 活进程槽（同一会话的 shell 调用共用一个活进程）。
    shell_slots: Mutex<BTreeMap<String, Arc<ShellSlot>>>,
    /// 目的：生成中会话的用量账本句柄：值是会话对象里 `usage_delta` 的同一份共享账本。
    /// 约束：只在核心线程增删；锁内的 `UsageTotals` 由工作线程逐次记账、核心视图只读。
    usage_live: BTreeMap<SessionId, Arc<Mutex<UsageTotals>>>,
}

impl Default for TurnState {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnState {
    /// 目的：造一份空的回合状态（裁决通道表随之就绪）。
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            running: BTreeSet::new(),
            work_writes: BTreeMap::new(),
            starting: BTreeSet::new(),
            desk: decisions(),
            shell_slots: Mutex::new(BTreeMap::new()),
            usage_live: BTreeMap::new(),
        }
    }

    /// 目的：取一份在世会话的只读引用。
    pub fn session(&self, sid: &str) -> Option<&Session> {
        self.sessions.get(sid)
    }

    /// 目的：取一份在世会话的可写引用。
    pub fn session_mut(&mut self, sid: &str) -> Option<&mut Session> {
        self.sessions.get_mut(sid)
    }

    /// 目的：这份会话是否在世。
    pub fn holds(&self, sid: &str) -> bool {
        self.sessions.contains_key(sid)
    }

    /// 目的：把会话放进在世表（生成结束后放回，或新建时放入）。
    pub fn put(&mut self, sid: impl Into<SessionId>, session: Session) {
        self.sessions.insert(sid.into(), session);
    }

    /// 目的：从在世表取出会话（生成开始时取出，表里不留对象）。
    pub fn take(&mut self, sid: &str) -> Option<Session> {
        self.sessions.remove(sid)
    }

    /// 目的：这份会话是否正在生成。
    pub fn is_running(&self, sid: impl AsRef<str>) -> bool {
        self.running.contains(sid.as_ref())
    }

    /// 目的：标记开始生成（生成期间拒绝改配 / 回档 / 删除）。
    pub fn mark_running(&mut self, sid: impl Into<SessionId>) {
        self.running.insert(sid.into());
    }

    /// 目的：撤销运行态（区间结束或中断收尾）。
    pub fn unmark_running(&mut self, sid: impl AsRef<str>) {
        self.running.remove(sid.as_ref());
    }

    /// 目的：这份会话是否有工作台版本写入占位。
    pub fn is_work_write_held(&self, sid: &str) -> bool {
        self.work_writes.get(sid).copied().unwrap_or(0) > 0
    }

    /// 目的：核心侧占住一条会话，防止人的版本写入期间开始生成。
    pub fn mark_work_write(&mut self, sid: &str) {
        *self.work_writes.entry(sid.to_string()).or_insert(0) += 1;
    }

    /// 目的：释放一条会话的版本写入占位（同会话多个占位按次数递减）。
    pub fn unmark_work_write(&mut self, sid: &str) {
        if let Some(count) = self.work_writes.get_mut(sid) {
            if *count <= 1 {
                self.work_writes.remove(sid);
            } else {
                *count -= 1;
            }
        }
    }

    /// 目的：正在生成的会话（工作列表要如实列出，虽然对象在工作线程上）。
    pub fn running_iter(&self) -> impl Iterator<Item = &SessionId> {
        self.running.iter()
    }

    /// 目的：遍历在世会话表（只读，工作列表与界面用）。
    pub fn sessions_iter(&self) -> impl Iterator<Item = (&SessionId, &Session)> {
        self.sessions.iter()
    }

    /// 目的：这份会话是否正在创建 / 启动。
    pub fn is_starting(&self, sid: impl AsRef<str>) -> bool {
        self.starting.contains(sid.as_ref())
    }

    /// 目的：占住创建位（并发建同名会话时后到的那次直接拒绝）。
    pub fn mark_starting(&mut self, sid: impl Into<String>) {
        self.starting.insert(sid.into());
    }

    /// 目的：放开创建位。
    pub fn unmark_starting(&mut self, sid: impl AsRef<str>) {
        self.starting.remove(sid.as_ref());
    }

    /// 目的：全会话的裁决通道表。
    pub fn desk(&self) -> &Arc<dyn Decisions> {
        &self.desk
    }

    /// 目的：一份会话的裁决闸：已开队直接取，未开队按 `issued` 现开一条。
    /// 参数：`issued` = 会话落盘里的裁决代号；同一条队重复取到的是同一把闸。
    pub fn desk_for(&self, sid: &str, issued: u64) -> Arc<dyn Gates> {
        self.desk.gate(sid, issued)
    }

    /// 目的：读会话最近一次 shell 的快照；没跑过就是 None（状态栏据此决定要不要出 chip）。
    pub fn shell_view(
        &self,
        sid: &str,
    ) -> Option<crate::units::business::agentloop::api::ShellLive> {
        self.shell_slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(sid)
            .and_then(|s| s.get())
    }

    /// 目的：这份会话的 shell 活进程槽（第一次用时建，之后共用）。
    pub fn shell_slot(&self, sid: &str) -> Arc<ShellSlot> {
        let mut map = self.shell_slots.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            map.entry(sid.to_string())
                .or_insert_with(|| Arc::new(ShellSlot::default())),
        )
    }

    /// 目的：登记这次生成共用的用量账本（`take_single` 取会话时挂上，`put_single` / `abort_running` 摘掉）。
    pub fn track_usage(&mut self, sid: SessionId, delta: Arc<Mutex<UsageTotals>>) {
        self.usage_live.insert(sid, delta);
    }

    /// 目的：读生成中会话已经发生的真实调用累计（没有 = 全零）；视图把它叠在 meta 累计上。
    pub fn live_usage(&self, sid: &str) -> UsageTotals {
        self.usage_live
            .get(sid)
            .map(|d| *d.lock().unwrap_or_else(|e| e.into_inner()))
            .unwrap_or_default()
    }

    /// 目的：摘掉生成中会话的用量账本（生成交回 / 崩溃收尾时调用，防止旧增量继续叠在视图上）。
    pub fn clear_usage(&mut self, sid: &str) {
        self.usage_live.remove(sid);
    }
}
