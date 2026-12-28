//! 目的：工作台 IO 面的可克隆实现——生成收尾锚点、受控 work CLI 与只读工作台查询。
//! 管：`WorkOpsService` 与 `session_ops::api::{AnchorOps, WorkOps}` 的实现；工作树寻址、agent 解析与只读版本查询在这里。
//! 不管：生成态拒绝（`SessionOpsService::refuse_running`）、写工作台动作的编排（`views.rs`）与工具声明。
//! 联动：`runtime` 的 `Handle` 在调用/生成线程直接持这两个面；`SessionOpsService` 用同一批 Arc 造它。

use super::*;
use crate::units::business::conversation::session::api::work_root;
use crate::units::business::session_ops::api::{AnchorOps, WorkOps};
use crate::units::business::versions::api as dw;
use crate::units::pure::permission::api::SharedScope;

/// 目的：工作台 IO 的实现：与 `SessionOpsService` 共享同一批入站面，不另建状态。
pub(crate) struct WorkOpsService {
    history: Arc<dyn History + Send + Sync>,
    versions: Arc<dyn dw::Versions + Send + Sync>,
    bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
    log: Arc<dyn Log + Send + Sync>,
}

impl WorkOpsService {
    /// 目的：组合根专用：取会话历史、版本、工作台策略与日志的同一批入站面。
    pub(crate) fn new(
        history: Arc<dyn History + Send + Sync>,
        versions: Arc<dyn dw::Versions + Send + Sync>,
        bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
        log: Arc<dyn Log + Send + Sync>,
    ) -> WorkOpsService {
        WorkOpsService {
            history,
            versions,
            bench_policies,
            log,
        }
    }

    /// 目的：版本写动作与工作区版本状态的前提——这条会话要有独立工作树。
    /// 约束：只读提交历史不走这里（见 `work_history_root`）：plain 共享区的自动提交 main 同样有历史。
    pub(super) fn versioned_work_root(&self, sid: &str) -> Result<String, String> {
        let meta = self.history.meta(sid)?;
        let policy = crate::units::business::workbench::api::policy_for_worktree(meta.worktree);
        if !crate::units::business::workbench::api::supports_versions(
            self.bench_policies.as_ref(),
            policy,
        ) {
            return Err(format!(
                "这个会话没有独立工作树（{}）：版本写动作与工作区版本状态不成立；共享区直接改文件即可（提交历史可只读查看）",
                policy
            ));
        }
        work_root(self.history.as_ref(), sid)
    }

    /// 目的：提交历史（只读）的根：不要求独立工作树；plain 的共享区自动提交 main 也能读。
    fn work_history_root(&self, sid: &str) -> Result<String, String> {
        work_root(self.history.as_ref(), sid)
    }

    /// 目的：解析要操作的 agent：点名必须在名单里；省略 = 名单第一个。
    pub(super) fn session_agent(&self, sid: &str, agent: Option<&str>) -> Result<String, String> {
        let meta = self.history.meta(sid)?;
        match agent {
            Some(a) if meta.agents.iter().any(|m| m.name == a) => Ok(a.to_string()),
            Some(a) => Err(format!(
                "agent {} 不在这条会话的名单里（{}）",
                a,
                meta.agents
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            )),
            None => meta
                .agents
                .first()
                .map(|m| m.name.clone())
                .ok_or_else(|| "这条会话没有 agent：无法寻址沙箱".to_string()),
        }
    }

    /// 目的：生成完成后给顶层独立工作树会话记一条消息锚点；不适用的会话直接跳过，失败只记日志。
    pub(crate) fn anchor_session(&self, sid: &str) {
        if let Err(e) = self.try_anchor_session(sid) {
            self.log.warn("session_ops::anchor_session", &e);
        }
    }

    fn try_anchor_session(&self, sid: &str) -> Result<(), String> {
        let (meta, raw) = self.history.load(sid)?;
        if !meta.worktree || meta.parent.is_some() {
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

    /// 目的：受控端点执行 work CLI（权限由调用方算好的该席共享区归属给出）。
    pub(crate) fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String> {
        self.versions.work_cli(work, agent, scope, args)
    }

    /// 目的：提交历史（只读）：工作根从会话的 meta 上溯；列表与当前 head 一起给。
    pub(crate) fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<dw::WorkLog, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_log(&work, limit, before)
    }

    /// 目的：提交历史的目标清单（只读）。
    pub(crate) fn work_history_targets(
        &self,
        sid: &str,
    ) -> Result<Vec<dw::WorkHistoryTarget>, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_history_targets(&work)
    }

    /// 目的：提交历史的页码页；不带 view 建立所选工作树的新快照，之后在同一视图里翻页。
    pub(crate) fn work_history_page(
        &self,
        sid: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<dw::WorkHistoryPage, String> {
        let work = self.work_history_root(sid)?;
        self.versions
            .work_history_page(&work, target, page, page_size, view)
    }

    /// 目的：一条提交的详情（只读）。
    pub(crate) fn work_commit_view(
        &self,
        sid: &str,
        commit: u64,
    ) -> Result<dw::CommitDetail, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_commit_view(&work, commit)
    }

    /// 目的：一条提交里某个文件的内容预览（只读）。
    pub(crate) fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<dw::CommitFileView, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_commit_file(&work, commit, path)
    }

    /// 目的：work_status（只读）：会话工作副本的四参照状态。
    pub(crate) fn work_status(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<dw::WorkStatus, String> {
        let work = self.versioned_work_root(sid)?;
        let agent = self.session_agent(sid, agent)?;
        self.versions.work_status(&work, &agent, sid)
    }

    /// 目的：work_diff（只读）：四个范围的文件级差异。
    pub(crate) fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &dw::DiffRequest,
    ) -> Result<dw::DiffReport, String> {
        let work = self.versioned_work_root(sid)?;
        let agent = self.session_agent(sid, agent)?;
        self.versions.work_diff(&work, &agent, sid, req)
    }
}

impl AnchorOps for WorkOpsService {
    fn anchor_session(&self, sid: &str) {
        WorkOpsService::anchor_session(self, sid);
    }
}

impl WorkOps for WorkOpsService {
    fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String> {
        WorkOpsService::work_cli(self, work, agent, scope, args)
    }

    fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<dw::WorkLog, String> {
        WorkOpsService::work_log(self, sid, limit, before)
    }

    fn work_history_targets(&self, sid: &str) -> Result<Vec<dw::WorkHistoryTarget>, String> {
        WorkOpsService::work_history_targets(self, sid)
    }

    fn work_history_page(
        &self,
        sid: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<dw::WorkHistoryPage, String> {
        WorkOpsService::work_history_page(self, sid, target, page, page_size, view)
    }

    fn work_commit_view(&self, sid: &str, commit: u64) -> Result<dw::CommitDetail, String> {
        WorkOpsService::work_commit_view(self, sid, commit)
    }

    fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<dw::CommitFileView, String> {
        WorkOpsService::work_commit_file(self, sid, commit, path)
    }

    fn work_status(&self, sid: &str, agent: Option<&str>) -> Result<dw::WorkStatus, String> {
        WorkOpsService::work_status(self, sid, agent)
    }

    fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &dw::DiffRequest,
    ) -> Result<dw::DiffReport, String> {
        WorkOpsService::work_diff(self, sid, agent, req)
    }
}
