//! 目的：运行时对整棵会话子树的控制动作：停止、作废裁决队。
//! 管：`stop_tree`（级联停止）与 `void_gates`（停止时作废等待中的裁决）。
//! 不管：回档（已移除）、会话重建（`lifecycle`）与事件台（`turn`）。
//! 联动：`contracts.rs` 的停止/中断契约调 `stop_tree` / `void_gates`；事件台在 `handle.rs`。

use super::*;

impl Handle {
    /// 目的：**级联停止**：把 root 及其整棵子树（按 `meta.parent`）里正在生成的会话都停下来。 返回实际停下的会话 id——不假装“停止了一个本来就没在跑的会话”。 代理核心的 `stop` 走这条：主会话停 = 所有相关工作一起停（用户看得见的那一下）。
    pub(crate) fn stop_tree(&self, root: &str) -> Result<Vec<String>, String> {
        let root_owned = root.to_string();
        let tree = self.call(move |core| {
            let history = core.history_handle();
            Ok(
                crate::units::business::conversation::session::api::subtree_of(
                    history.as_ref(),
                    &root_owned,
                ),
            )
        })?;
        let mut stopped = Vec::new();
        for sid in tree {
            if self.jobs.stop(&sid) {
                stopped.push(sid);
            }
        }
        Ok(stopped)
    }

    /// 目的：把 root 及其整棵子树里等用户裁决的队**一律作废**（停止 = 拒绝），并落盘 + 外送。
    /// 约束：作废是会话的事实——与回答同一条路（落进转录），重启后按它重建，作废过的卡不再挂起。
    pub(crate) fn void_gates(&self, root: &str) {
        let root_owned = root.to_string();
        let Ok(voids) = self.call(move |core| Ok(core.turn.void_gates_in_subtree(&root_owned)))
        else {
            return;
        };
        for (sid, events) in voids {
            let warn = self
                .call({
                    let sid = sid.clone();
                    let events = events.clone();
                    move |core| Ok(core.turn.persister(&sid).persist(&events))
                })
                .ok()
                .flatten();
            self.bus.push(&sid, &events);
            if let Some(w) = warn {
                self.bus
                    .push(&sid, std::slice::from_ref(&SessionEvent::Notice(w)));
            }
        }
    }
}
