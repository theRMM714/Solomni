//! 目的：IO 并发准入——出站请求、子进程、回环服务共用的一份配额、排队与失败事件。
//! 管：限额热更新、交互 / 后台两条车道、owner 预算、有界排队与结构化拒绝；`Permit` 的 RAII 释放。
//! 不管：谁算交互谁算后台（调用方声明）、请求内容与进程命令、设置值与界面文案。
//! 联动：`api::admit` 是单元的取用口；`detail/io/net/{outbound,loopback}.rs`、`detail/process.rs` 直接取本机制。

use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 目的：两条车道——交互回合优先，后台补齐不得挤掉交互。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Interactive,
    Background,
}

/// 目的：排队的上限（条）——超过就如实拒绝，不把等待者无限堆在内存里。
pub const MAX_WAITERS: usize = 64;

/// 目的：一次排队最多等多久——到点如实拒绝并点名 owner，不无限挂住调用方。
pub const WAIT_BUDGET: Duration = Duration::from_secs(60);

/// 目的：等名额时的轮询间隔：让取消位与截止时间都能被及时看到。
const WAIT_TICK: Duration = Duration::from_millis(50);

/// 目的：拒绝事件的环形容量：设置页与诊断只看最近这些条，内存有界。
const RECENT_EVENTS: usize = 64;

/// 目的：一份配额——五个数都是用户设置项；0 = 不限制。
/// 约束：`outbound_background` 是出站总量里的份额，不是额外名额；进程的后台份额由内部按总量折半。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Limits {
    pub outbound: usize,
    pub outbound_background: usize,
    pub processes: usize,
    pub processes_per_owner: usize,
    pub loopback: usize,
}

/// 目的：一次等待的要求——预算与可选的取消判据（停止按钮、作业取消）。
pub struct Wait<'a> {
    budget: Duration,
    cancel: Option<&'a dyn Fn() -> bool>,
}

impl<'a> Wait<'a> {
    /// 目的：给一个有界预算。
    pub fn new(budget: Duration) -> Wait<'a> {
        Wait {
            budget,
            cancel: None,
        }
    }

    /// 目的：接一个取消判据：等待期间每 50ms 问一次，置位即按「已停止」收场。
    pub fn cancel_with(mut self, cancel: &'a dyn Fn() -> bool) -> Wait<'a> {
        self.cancel = Some(cancel);
        self
    }

    fn cancelled(&self) -> bool {
        self.cancel.is_some_and(|f| f())
    }
}

/// 目的：拒绝的原因——文案与事件都按它分支，不靠字符串猜。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// 队列已满（等待者到上限）。
    QueueFull,
    /// 等到预算用尽仍没有空位。
    Timeout,
    /// 这个 owner 自己已经占满预算。
    OwnerBudget,
    /// 调用方在等待中被停止。
    Cancelled,
    /// 回环同时在飞请求到上限（回环不排队）。
    LoopbackFull,
}

/// 目的：结构化拒绝——资源、车道、owner、上限与当前值都在里面，调用方不必自己拼。
#[derive(Debug, Clone)]
pub struct LimitError {
    pub resource: &'static str,
    pub lane: Lane,
    pub owner: String,
    pub limit: usize,
    pub active: usize,
    pub queued: usize,
    pub reason: Reason,
    pub waited: Duration,
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.reason {
            Reason::OwnerBudget => write!(
                f,
                "{}预算已满：{} 已占 {}/{}，本次未执行",
                self.resource, self.owner, self.active, self.limit
            ),
            Reason::QueueFull => write!(
                f,
                "{}并发已满（上限 {}，{} 排队 {}）：等待队列已满，{} 本次未执行",
                self.resource,
                self.limit,
                lane_label(self.lane),
                self.queued,
                self.owner
            ),
            Reason::Timeout => write!(
                f,
                "{}并发已满（上限 {}，当前 {}，{} 排队 {}）：{} 等待 {} 秒仍无空位",
                self.resource,
                self.limit,
                self.active,
                lane_label(self.lane),
                self.queued,
                self.owner,
                self.waited.as_secs()
            ),
            Reason::Cancelled => write!(f, "已停止等待{}名额：{}", self.resource, self.owner),
            Reason::LoopbackFull => write!(
                f,
                "{}请求过多（上限 {}，当前 {}）：{} 本次未处理",
                self.resource, self.limit, self.active, self.owner
            ),
        }
    }
}

impl std::error::Error for LimitError {}

/// 目的：一条拒绝事件——设置页与诊断的「最近发生了什么」。
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub at_ms: u64,
    pub resource: &'static str,
    pub lane: Lane,
    pub owner: String,
    pub reason: Reason,
    pub limit: usize,
    pub active: usize,
    pub queued: usize,
}

#[derive(Debug)]
struct GateState {
    limit: usize,
    background_limit: usize,
    owner_limit: usize,
    active: usize,
    active_background: usize,
    waiting_interactive: usize,
    waiting_background: usize,
    owners: BTreeMap<String, usize>,
    peak: usize,
    refused: u64,
    recent: VecDeque<Event>,
}

impl GateState {
    fn queued(&self) -> usize {
        self.waiting_interactive + self.waiting_background
    }
}

/// 目的：一道闸——出站 / 进程 / 回环各自一份状态；计数与等待都在这把锁里。
struct Gate {
    resource: &'static str,
    counts_owners: bool,
    state: Mutex<GateState>,
    wake: Condvar,
}

enum Decision {
    Grant,
    OwnerFull(usize),
    Wait,
}

impl Gate {
    fn new(
        resource: &'static str,
        limit: usize,
        background_limit: usize,
        owner_limit: usize,
        counts_owners: bool,
    ) -> Gate {
        Gate {
            resource,
            counts_owners,
            state: Mutex::new(GateState {
                limit,
                background_limit,
                owner_limit,
                active: 0,
                active_background: 0,
                waiting_interactive: 0,
                waiting_background: 0,
                owners: BTreeMap::new(),
                peak: 0,
                refused: 0,
                recent: VecDeque::new(),
            }),
            wake: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 目的：能不能立刻放行——先看 owner 自己的预算（超了立刻拒绝），再看总量与后台份额。
    fn decide(&self, st: &GateState, lane: Lane, owner: &str) -> Decision {
        if self.counts_owners && st.owner_limit > 0 && !owner.is_empty() {
            let used = st.owners.get(owner).copied().unwrap_or(0);
            if used >= st.owner_limit {
                return Decision::OwnerFull(used);
            }
        }
        if st.limit > 0 && st.active >= st.limit {
            return Decision::Wait;
        }
        if lane == Lane::Background {
            if st.background_limit > 0 && st.active_background >= st.background_limit {
                return Decision::Wait;
            }
            // 交互已经在等：后台不再拿新名额（已在跑的不抢占）。
            if st.waiting_interactive > 0 {
                return Decision::Wait;
            }
        }
        Decision::Grant
    }

    fn grant(&self, st: &mut GateState, lane: Lane, owner: &str) {
        st.active += 1;
        if lane == Lane::Background {
            st.active_background += 1;
        }
        if self.counts_owners && !owner.is_empty() {
            *st.owners.entry(owner.to_string()).or_insert(0) += 1;
        }
        st.peak = st.peak.max(st.active);
    }

    fn release(&self, lane: Lane, owner: &str) {
        let mut st = self.lock();
        st.active = st.active.saturating_sub(1);
        if lane == Lane::Background {
            st.active_background = st.active_background.saturating_sub(1);
        }
        if self.counts_owners && !owner.is_empty() {
            let empty = match st.owners.get_mut(owner) {
                Some(used) => {
                    *used = used.saturating_sub(1);
                    *used == 0
                }
                None => false,
            };
            if empty {
                st.owners.remove(owner);
            }
        }
        drop(st);
        self.wake.notify_all();
    }

    fn record(&self, st: &mut GateState, lane: Lane, owner: &str, reason: Reason, limit: usize) {
        st.refused += 1;
        let event = Event {
            at_ms: now_ms(),
            resource: self.resource,
            lane,
            owner: owner.to_string(),
            reason,
            limit,
            active: st.active,
            queued: st.queued(),
        };
        st.recent.push_back(event);
        while st.recent.len() > RECENT_EVENTS {
            st.recent.pop_front();
        }
    }

    fn acquire(
        self: &Arc<Self>,
        lane: Lane,
        owner: &str,
        wait: &Wait<'_>,
    ) -> Result<Permit, LimitError> {
        let started = Instant::now();
        let deadline = started + wait.budget;
        let mut queued = false;
        loop {
            if wait.cancelled() {
                let mut st = self.lock();
                if queued {
                    self.leave_queue(&mut st, lane);
                }
                let error = LimitError {
                    resource: self.resource,
                    lane,
                    owner: owner.to_string(),
                    limit: st.limit,
                    active: st.active,
                    queued: st.queued(),
                    reason: Reason::Cancelled,
                    waited: started.elapsed(),
                };
                drop(st);
                return Err(error);
            }

            let mut st = self.lock();
            match self.decide(&st, lane, owner) {
                Decision::Grant => {
                    if queued {
                        self.leave_queue(&mut st, lane);
                    }
                    self.grant(&mut st, lane, owner);
                    drop(st);
                    return Ok(Permit {
                        gate: Arc::clone(self),
                        lane,
                        owner: owner.to_string(),
                    });
                }
                Decision::OwnerFull(used) => {
                    if queued {
                        self.leave_queue(&mut st, lane);
                    }
                    let limit = st.owner_limit;
                    self.record(&mut st, lane, owner, Reason::OwnerBudget, limit);
                    drop(st);
                    return Err(LimitError {
                        resource: self.resource,
                        lane,
                        owner: owner.to_string(),
                        limit,
                        active: used,
                        queued: 0,
                        reason: Reason::OwnerBudget,
                        waited: started.elapsed(),
                    });
                }
                Decision::Wait => {
                    if !queued {
                        if st.queued() >= MAX_WAITERS {
                            let limit = st.limit;
                            self.record(&mut st, lane, owner, Reason::QueueFull, limit);
                            let active = st.active;
                            let queued = st.queued();
                            drop(st);
                            return Err(LimitError {
                                resource: self.resource,
                                lane,
                                owner: owner.to_string(),
                                limit,
                                active,
                                queued,
                                reason: Reason::QueueFull,
                                waited: started.elapsed(),
                            });
                        }
                        self.join_queue(&mut st, lane);
                        queued = true;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        let limit = st.limit;
                        self.leave_queue(&mut st, lane);
                        self.record(&mut st, lane, owner, Reason::Timeout, limit);
                        let active = st.active;
                        let queued = st.queued();
                        drop(st);
                        return Err(LimitError {
                            resource: self.resource,
                            lane,
                            owner: owner.to_string(),
                            limit,
                            active,
                            queued,
                            reason: Reason::Timeout,
                            waited: started.elapsed(),
                        });
                    }
                    // 等一小段就回来重查取消位与截止时间：通知到达也走同一条重查路径。
                    let nap = deadline.saturating_duration_since(now).min(WAIT_TICK);
                    let (guard, _) = self
                        .wake
                        .wait_timeout(st, nap)
                        .unwrap_or_else(|e| e.into_inner());
                    drop(guard);
                }
            }
        }
    }

    fn join_queue(&self, st: &mut GateState, lane: Lane) {
        match lane {
            Lane::Interactive => st.waiting_interactive += 1,
            Lane::Background => st.waiting_background += 1,
        }
    }

    fn leave_queue(&self, st: &mut GateState, lane: Lane) {
        match lane {
            Lane::Interactive => st.waiting_interactive = st.waiting_interactive.saturating_sub(1),
            Lane::Background => st.waiting_background = st.waiting_background.saturating_sub(1),
        }
    }

    fn try_enter(self: &Arc<Self>, owner: &str) -> Result<LoopGuard, LimitError> {
        let mut st = self.lock();
        if st.limit > 0 && st.active >= st.limit {
            let limit = st.limit;
            let active = st.active;
            self.record(
                &mut st,
                Lane::Interactive,
                owner,
                Reason::LoopbackFull,
                limit,
            );
            let queued = st.queued();
            drop(st);
            return Err(LimitError {
                resource: self.resource,
                lane: Lane::Interactive,
                owner: owner.to_string(),
                limit,
                active,
                queued,
                reason: Reason::LoopbackFull,
                waited: Duration::ZERO,
            });
        }
        st.active += 1;
        st.peak = st.peak.max(st.active);
        drop(st);
        Ok(LoopGuard {
            gate: Arc::clone(self),
        })
    }

    fn leave_loopback(&self) {
        let mut st = self.lock();
        st.active = st.active.saturating_sub(1);
        drop(st);
        self.wake.notify_all();
    }

    fn update(&self, limit: usize, background_limit: usize, owner_limit: usize) {
        let mut st = self.lock();
        st.limit = limit;
        st.background_limit = background_limit;
        st.owner_limit = owner_limit;
        drop(st);
        self.wake.notify_all();
    }

    fn snapshot(&self) -> GateSnapshot {
        let st = self.lock();
        GateSnapshot {
            resource: self.resource,
            limit: st.limit,
            background_limit: st.background_limit,
            owner_limit: st.owner_limit,
            active: st.active,
            active_background: st.active_background,
            queued: st.queued(),
            peak: st.peak,
            refused: st.refused,
        }
    }

    fn recent(&self) -> Vec<Event> {
        self.lock().recent.iter().cloned().collect()
    }
}

/// 目的：一道闸的只读快照。
#[derive(Debug, Clone, Serialize)]
pub struct GateSnapshot {
    pub resource: &'static str,
    pub limit: usize,
    pub background_limit: usize,
    pub owner_limit: usize,
    pub active: usize,
    pub active_background: usize,
    pub queued: usize,
    pub peak: usize,
    pub refused: u64,
}

/// 目的：整个准入面的只读快照：三条闸 + 最近的拒绝事件。
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub limits: Limits,
    pub outbound: GateSnapshot,
    pub processes: GateSnapshot,
    pub loopback: GateSnapshot,
    pub recent: Vec<Event>,
}

/// 目的：一个已拿到的名额——丢掉就还回去（错误、取消、panic 展开都不漏）。
pub struct Permit {
    gate: Arc<Gate>,
    lane: Lane,
    owner: String,
}

impl Permit {
    /// 目的：这条名额属于哪条车道（诊断与用例按它断言）。
    pub fn lane(&self) -> Lane {
        self.lane
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.gate.release(self.lane, &self.owner);
    }
}

/// 目的：回环请求的一个在飞名额——处理线程丢掉它就减一。
pub struct LoopGuard {
    gate: Arc<Gate>,
}

impl Drop for LoopGuard {
    fn drop(&mut self) {
        self.gate.leave_loopback();
    }
}

/// 目的：三道闸的装配——出站 / 进程 / 回环。
pub struct Admission {
    limits: Mutex<Limits>,
    outbound: Arc<Gate>,
    processes: Arc<Gate>,
    loopback: Arc<Gate>,
}

impl Admission {
    /// 目的：按一份配额建三道闸；`Limits::default()` 全是 0（不限制），只给未装配的场合。
    pub fn new(limits: Limits) -> Admission {
        let admission = Admission {
            limits: Mutex::new(limits),
            outbound: Arc::new(Gate::new(
                "出站",
                limits.outbound,
                limits.outbound_background,
                0,
                false,
            )),
            processes: Arc::new(Gate::new(
                "子进程",
                limits.processes,
                process_background(limits.processes),
                limits.processes_per_owner,
                true,
            )),
            loopback: Arc::new(Gate::new("回环", limits.loopback, 0, 0, false)),
        };
        admission
    }

    /// 目的：热更新配额——已在跑的不打断；新请求按新值重新判定，等待者被唤醒重查。
    pub fn set_limits(&self, limits: Limits) {
        {
            let mut cur = self.limits.lock().unwrap_or_else(|e| e.into_inner());
            *cur = limits;
        }
        self.outbound
            .update(limits.outbound, limits.outbound_background, 0);
        self.processes.update(
            limits.processes,
            process_background(limits.processes),
            limits.processes_per_owner,
        );
        self.loopback.update(limits.loopback, 0, 0);
    }

    /// 目的：当前配额（设置页与用例读它）。
    pub fn limits(&self) -> Limits {
        *self.limits.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 目的：取一个出站名额；车道由调用方声明，等待有界且可取消。
    pub fn acquire_outbound(
        &self,
        lane: Lane,
        owner: &str,
        wait: &Wait<'_>,
    ) -> Result<Permit, LimitError> {
        self.outbound.acquire(lane, owner, wait)
    }

    /// 目的：取一个子进程名额；owner 预算按 `processes_per_owner` 判。
    pub fn acquire_process(
        &self,
        lane: Lane,
        owner: &str,
        wait: &Wait<'_>,
    ) -> Result<Permit, LimitError> {
        self.processes.acquire(lane, owner, wait)
    }

    /// 目的：回环请求入场——不排队，到上限直接拒绝（由调用方回 503）。
    pub fn try_loopback(&self, purpose: &str) -> Result<LoopGuard, LimitError> {
        self.loopback.try_enter(purpose)
    }

    /// 目的：只读快照。
    pub fn snapshot(&self) -> Snapshot {
        let mut recent = self.outbound.recent();
        recent.extend(self.processes.recent());
        recent.extend(self.loopback.recent());
        recent.sort_by_key(|e| e.at_ms);
        if recent.len() > RECENT_EVENTS {
            recent.drain(..recent.len() - RECENT_EVENTS);
        }
        Snapshot {
            limits: self.limits(),
            outbound: self.outbound.snapshot(),
            processes: self.processes.snapshot(),
            loopback: self.loopback.snapshot(),
            recent,
        }
    }
}

fn process_background(total: usize) -> usize {
    if total == 0 { 0 } else { (total / 2).max(1) }
}

fn lane_label(lane: Lane) -> &'static str {
    match lane {
        Lane::Interactive => "交互",
        Lane::Background => "后台",
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

static GLOBAL: OnceLock<Admission> = OnceLock::new();

/// 目的：进程级唯一的那一份准入面；装配前按不限制处理（只用于单测与早期启动）。
pub fn global() -> &'static Admission {
    GLOBAL.get_or_init(|| Admission::new(Limits::default()))
}

/// 目的：组合根装一次产品配额；保存设置时再次调用即热更新。
pub fn install(limits: Limits) {
    global().set_limits(limits);
}

/// 目的：给单元与设置页的只读快照。
pub fn snapshot() -> Snapshot {
    global().snapshot()
}

/// 目的：取一个出站名额（全局那一份）。
pub fn acquire_outbound(lane: Lane, owner: &str, wait: &Wait<'_>) -> Result<Permit, LimitError> {
    global().acquire_outbound(lane, owner, wait)
}

/// 目的：取一个子进程名额（全局那一份）。
pub fn acquire_process(lane: Lane, owner: &str, wait: &Wait<'_>) -> Result<Permit, LimitError> {
    global().acquire_process(lane, owner, wait)
}

/// 目的：回环请求入场（全局那一份），到上限直接拒绝。
pub fn try_loopback(purpose: &str) -> Result<LoopGuard, LimitError> {
    global().try_loopback(purpose)
}

#[cfg(test)]
mod tests;
