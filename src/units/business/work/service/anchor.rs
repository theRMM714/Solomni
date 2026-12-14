//! 目的：生成收尾后的消息锚点：把当前会话工作副本与暂存区拍进版本库。
//! 管：`anchor_session`（仅顶层独立工作树单会话）。
//! 不管：转录行号生成（`turn` 传入会话已落盘的最后一行）、分支推送（`versions`）与界面。
//! 联动：`runtime` 的 `after_generation` 转调本方法；锚点提交与原分支提交都只增不删。

use super::*;
use crate::units::business::conversation::session::api::work_root;

impl Work {
    /// 目的：生成完成后给顶层独立工作树会话记一条消息锚点；不适用的会话直接跳过，失败只记日志。
    pub(crate) fn anchor_session(&self, sid: &str) {
        if let Err(e) = self.try_anchor_session(sid) {
            self.log.warn("work::anchor_session", &e);
        }
    }

    /// 目的：查某行消息的锚点提交号；没有 = None。
    pub(crate) fn anchor_at(&self, sid: &str, line: u64) -> Result<Option<u64>, String> {
        let work = work_root(self.history.as_ref(), sid)?;
        self.versions.work_anchor_at(&work, sid, line)
    }

    fn try_anchor_session(&self, sid: &str) -> Result<(), String> {
        let (meta, raw) = self.history.load(sid)?;
        if !meta.worktree || meta.parent.is_some() || meta.spec.driven() {
            return Ok(());
        }
        let Some(agent) = meta.agents.first().map(|a| a.name.clone()) else {
            return Ok(());
        };
        let next = raw.next_id();
        if next == 0 {
            return Ok(());
        }
        let work = work_root(self.history.as_ref(), sid)?;
        self.versions
            .work_anchor(&work, &agent, sid, next - 1)
            .map(|_| ())
    }
}
