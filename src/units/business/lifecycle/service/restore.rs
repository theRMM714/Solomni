//! 目的：按锚点前缀重建会话并放回核心表（改需求后的状态重放；回档已移除）。
//! 管：`restore_session`。
//! 不管：转录变换（`transcript`）、会话重建细节（`turn`）。
//! 联动：`runtime` 改需求后经 `lifecycle::api` 调用；`turn` 负责 `rebuild_session` 的实际重建。

use super::*;
use crate::units::business::lifecycle::api::RebuildDeps;
use crate::units::business::session_model::api::SessionMeta;
use crate::units::business::transcript::api::Content;

impl Lifecycle {
    /// 目的：重建并放回会话（恢复后状态全部派生）。
    /// 参数：next = 新行续号（全量最大 id + 1，永不回退）。
    /// 返回：这次重建采用的活动视图（重置事件的载荷）。
    pub(crate) fn restore_session(
        &self,
        turn: &mut Turn,
        deps: RebuildDeps,
        sid: &str,
        meta: &SessionMeta,
        raw: &Content,
        next: u64,
    ) -> Result<Vec<serde_json::Value>, String> {
        let active = raw.folded_away().to_events();
        let mut rebuilt = turn.rebuild_session(meta, &active, deps.registry, deps.probe)?;
        match &mut rebuilt {
            Session::Single(s) => s.next_line = next,
            Session::Flow(m) => m.set_next_line(next),
        }
        turn.put(sid.to_string(), rebuilt);
        Ok(active)
    }
}
