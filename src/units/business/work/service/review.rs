//! 目的：冲突合并结果的复核入口——核心/验收席读取、批准或拒绝待复核合并。
//! 管：`review_merge`（按会话解析工作根，再转版本库复核）。
//! 不管：复核摘要与状态机（`versions`）；消息前缀与分支复制（`anchor.rs`）。
//! 联动：`runtime` 的 `review_merge` 动作与代理宿主转调本方法。

use super::*;
use crate::units::business::conversation::session::api::work_root;

impl Work {
    /// 目的：读取（approve=None）、批准或拒绝某会话待复核的冲突合并结果。
    pub(crate) fn review_merge(
        &self,
        sid: &str,
        approve: Option<bool>,
        note: &str,
        reviewer: &str,
    ) -> Result<String, String> {
        let meta = self.history.meta(sid)?;
        let agent = meta
            .agents
            .first()
            .map(|a| a.name.clone())
            .ok_or_else(|| "会话没有 agent，无法复核合并".to_string())?;
        let work = work_root(self.history.as_ref(), sid)?;
        self.versions
            .work_merge_review(&work, &agent, sid, approve, note, reviewer)
    }
}
