//! 目的：事件发布台：核心是唯一生产者，任何数量的消费者按 `since` 增量取。
//! 管：入箱与裁剪、回档重置水印、按序号取批、历史合流窗口的实时尾巴。
//! 不管：事件形状（归 `session`）、谁能写（写面只在 `turn::api::Events`）。
//! 联动：组合根造一份，写面交 `runtime`，读面交呈现层（`turn::api::EventFeed`）。

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use crate::units::business::transcript::api::SessionEvent;
use crate::units::business::turn::turn::api::{EventFeed, EventLine, Events};

/// 目的：事件上限与保留量：本地单机足够，防无界增长。
const BUS_MAX: usize = 10_000;
const BUS_KEEP: usize = 5_000;

/// 目的：事件发布台：核心是唯一生产者（`push` 只由本单元调用）；
///   任何数量的消费者按 `since` 增量取——多端并用、断线重连都不用额外机制。
pub(crate) struct EventBus {
    inner: Mutex<BusInner>,
    /// 目的：新事实入箱即唤醒所有等待者（长轮询与 WS 推送共用），取代节拍轮询。
    wake: Condvar,
}

#[derive(Default)]
struct BusInner {
    seq: u64,
    lines: Vec<EventLine>,
    /// 目的：每个会话最近一次回档的重置点（事件台序号）：该序号及之前的事实已被盘上转录取代，
    /// 历史合流不得再把它当实时尾巴；客户端自己的 since 游标不受影响（它们仍需看到
    /// 重置事件本身来清空视图，见 push_snapshot）。
    reset_at: BTreeMap<String, u64>,
}

impl EventBus {
    /// 目的：造一个事件台：组合根装配一次，写面给运行时与核心，读面给呈现层。
    pub(crate) fn shared() -> Arc<dyn Events> {
        Arc::new(EventBus {
            inner: Mutex::new(BusInner::default()),
            wake: Condvar::new(),
        })
    }

    /// 目的：入箱一批事实并裁剪，返回它的全局序号（调用方已持锁）。
    fn append_locked(g: &mut BusInner, sid: &str, events: &[SessionEvent]) -> u64 {
        g.seq += 1;
        let seq = g.seq;
        g.lines.push(EventLine {
            seq,
            sid: sid.to_string(),
            events: events.to_vec(),
        });
        if g.lines.len() > BUS_MAX {
            let drop = g.lines.len() - BUS_KEEP;
            g.lines.drain(..drop);
        }
        seq
    }

    /// 目的：历史合流窗口：只取该会话**最近一次回档之后**的事件批 + 当前头部（同一把锁内）。
    /// 回档水印之前的批次已被盘上转录取代，不能再拼回历史视图；客户端的长轮询仍用
    /// `snapshot`（它需要看到重置事件本身来清空视图）。
    fn snapshot_since_reset(&self, sid: &str) -> (Vec<EventLine>, u64) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let cut = g.reset_at.get(sid).copied().unwrap_or(0);
        let lines = g
            .lines
            .iter()
            .filter(|l| l.sid == sid && l.seq > cut)
            .cloned()
            .collect();
        (lines, g.seq)
    }
}

/// 目的：同一把锁内取 `since` 之后的批 + 头部 + 最老序号（snapshot 与 wait_snapshot 共用一份判据）。
fn snapshot_locked(g: &BusInner, sid: Option<&str>, since: u64) -> (Vec<EventLine>, u64, u64) {
    let lines = g
        .lines
        .iter()
        .filter(|l| l.seq > since && sid.is_none_or(|x| l.sid == x))
        .cloned()
        .collect();
    let oldest = g.lines.first().map(|l| l.seq).unwrap_or(g.seq + 1);
    (lines, g.seq, oldest)
}

impl EventFeed for EventBus {
    fn head(&self) -> u64 {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.seq
    }

    fn snapshot(&self, sid: Option<&str>, since: u64) -> (Vec<EventLine>, u64, u64) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        snapshot_locked(&g, sid, since)
    }

    fn wait_snapshot(
        &self,
        sid: Option<&str>,
        since: u64,
        deadline: Instant,
    ) -> (Vec<EventLine>, u64, u64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let snap = snapshot_locked(&g, sid, since);
            if !snap.0.is_empty() || Instant::now() >= deadline {
                return snap;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let (guard, _) = self
                .wake
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner());
            g = guard;
        }
    }

    fn tail_excluding(
        &self,
        sid: &str,
        transcript: &[serde_json::Value],
    ) -> (Vec<serde_json::Value>, u64) {
        // 盘上 `Content::to_events` 会把相邻行合成一条 transcript 事件，事件台上常是一行一条：
        // 合流去重按**条目**比较，不能按「整条事件的 JSON 字符串」比较（两边的分组可以不同）。
        let transcript = transcript_atoms(transcript);
        let mut left: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for ev in &transcript {
            if let Ok(k) = serde_json::to_string(ev) {
                *left.entry(k).or_insert(0) += 1;
            }
        }
        let (lines, head) = self.snapshot_since_reset(sid);
        let on_bus: Vec<serde_json::Value> = lines
            .into_iter()
            .flat_map(|l| l.events.into_iter().map(|e| e.to_json()))
            .collect();
        let mut on_bus = transcript_atoms(&on_bus);
        let mut start = 0usize;
        for (i, v) in on_bus.iter().enumerate() {
            if let Ok(k) = serde_json::to_string(v)
                && let Some(n) = left.get_mut(&k)
                && *n > 0
            {
                *n -= 1;
                start = i + 1;
            }
        }
        let mut tail = Vec::new();
        for v in on_bus.drain(..).skip(start) {
            if let Ok(k) = serde_json::to_string(&v)
                && let Some(n) = left.get_mut(&k)
                && *n > 0
            {
                *n -= 1;
                continue;
            }
            tail.push(v);
        }
        (tail, head)
    }
}

/// 目的：把 transcript 事件拆成条目级原子：一行一条单行 transcript，其它事件原样。
/// 约束：只改比较粒度，不改前端吸收的语义；空 lines 的异常事件原样保留。
fn transcript_atoms(events: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut atoms = Vec::new();
    for ev in events {
        let lines = ev
            .get("type")
            .and_then(|t| t.as_str())
            .is_some_and(|t| t == "transcript")
            .then(|| ev.get("lines").and_then(|l| l.as_array()))
            .flatten();
        match lines {
            Some(lines) if !lines.is_empty() => {
                for line in lines {
                    atoms.push(serde_json::json!({ "type": "transcript", "lines": [line] }));
                }
            }
            _ => atoms.push(ev.clone()),
        }
    }
    atoms
}

impl Events for EventBus {
    fn push(&self, sid: &str, events: &[SessionEvent]) -> u64 {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = Self::append_locked(&mut g, sid, events);
        self.wake.notify_all();
        seq
    }

    fn push_snapshot(&self, sid: &str, events: Vec<serde_json::Value>) -> u64 {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ev = SessionEvent::Rewound { events };
        let seq = Self::append_locked(&mut g, sid, std::slice::from_ref(&ev));
        g.reset_at.insert(sid.to_string(), seq);
        self.wake.notify_all();
        seq
    }

    #[cfg(test)]
    fn seed_for_test(&self, sid: &str) -> u64 {
        Events::push(self, sid, &[])
    }
    /// 目的：会话删除后清掉该 sid 的事件；同名新会话的历史合流不再看见已删除的旧尾巴。
    fn forget(&self, sid: &str) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.lines.retain(|l| l.sid != sid);
        g.reset_at.remove(sid);
        drop(g);
        self.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forget_removes_deleted_session_events_so_same_name_recreate_gets_no_stale_tail() {
        let bus = EventBus::shared();
        bus.push(
            "t2",
            &[crate::units::business::transcript::api::SessionEvent::Notice("旧消息".to_string())],
        );
        bus.push(
            "other",
            &[crate::units::business::transcript::api::SessionEvent::Notice("别人的".to_string())],
        );
        assert!(!bus.tail_excluding("t2", &[]).0.is_empty());
        bus.forget("t2");
        assert!(
            bus.tail_excluding("t2", &[]).0.is_empty(),
            "删除后同名新会话不能把旧事件当实时尾巴"
        );
        assert!(
            !bus.tail_excluding("other", &[]).0.is_empty(),
            "不能误删别的会话的事件"
        );
    }
}
