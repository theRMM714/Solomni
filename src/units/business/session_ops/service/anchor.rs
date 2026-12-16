//! 目的：生成收尾后的消息锚点：把当前会话工作副本与暂存区拍进版本库。
//! 管：`anchor_session`（仅顶层独立工作树单会话）。
//! 不管：转录行号生成（`turn` 传入会话已落盘的最后一行）、分支推送（`versions`）与界面。
//! 联动：`runtime` 的 `after_generation` 转调本方法；锚点提交与原分支提交都只增不删。

use super::*;
use crate::units::business::conversation::session::api::work_root;

impl SessionOpsService {
    /// 目的：生成完成后给顶层独立工作树会话记一条消息锚点；不适用的会话直接跳过，失败只记日志。
    pub(crate) fn anchor_session(&self, sid: &str) {
        if let Err(e) = self.try_anchor_session(sid) {
            self.log.warn("session_ops::anchor_session", &e);
        }
    }

    /// 目的：fork 源信息：源元信息与该行锚点提交（无工作树 = None）；只允许顶层单 agent 会话。
    pub(crate) fn fork_source(
        &self,
        sid: &str,
        line: u64,
    ) -> Result<(SessionMeta, Option<u64>), String> {
        let meta = self.history.meta(sid)?;
        if meta.parent.is_some() || meta.spec.driven() || meta.spec.auto {
            return Err("只能 fork 顶层单 agent 会话（子会话与流程型会话不参与）".to_string());
        }
        let anchor = if meta.worktree {
            let work = work_root(self.history.as_ref(), sid)?;
            let Some(commit) = self.versions.work_anchor_at(&work, sid, line)? else {
                return Err(format!(
                    "这条消息（行 {}）还没有锚点；等这一轮生成完成后再 fork",
                    line
                ));
            };
            Some(commit)
        } else {
            None
        };
        Ok((meta, anchor))
    }

    /// 目的：把源会话到 `line` 的转录复制进新会话，并在有工作树时铺开锚点分支/检出/暂存。
    pub(crate) fn finish_fork(
        &self,
        new_sid: &str,
        source_sid: &str,
        line: u64,
    ) -> Result<Vec<serde_json::Value>, String> {
        let (source_meta, raw) = self.history.load(source_sid)?;
        if source_meta.parent.is_some() || source_meta.spec.driven() || source_meta.spec.auto {
            return Err("只能 fork 顶层单 agent 会话（子会话与流程型会话不参与）".to_string());
        }
        if line >= raw.next_id() {
            return Err(format!("fork 目标行 {} 不在当前转录里", line));
        }
        let prefix = raw.cut_before(line + 1);
        self.history.replace(new_sid, &prefix)?;
        let (new_meta, _) = self.history.load(new_sid)?;
        if new_meta.worktree {
            let agent = new_meta
                .agents
                .first()
                .map(|a| a.name.clone())
                .ok_or_else(|| "新会话没有 agent，无法 fork 工作树".to_string())?;
            let work = work_root(self.history.as_ref(), new_sid)?;
            self.versions
                .work_fork(&work, &agent, new_sid, source_sid, line)?;
        }
        Ok(prefix.folded_away().to_events())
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
        let lines: Vec<u64> = raw.lines().map(|line| line.id).collect();
        if lines.is_empty() {
            return Ok(());
        }
        let work = work_root(self.history.as_ref(), sid)?;
        self.versions
            .work_anchor_lines(&work, &agent, sid, &lines)
            .map(|_| ())
    }
}
