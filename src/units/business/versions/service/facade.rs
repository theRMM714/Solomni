//! 目的：`Versions` 用例面的唯一 trait 实现——逐条转发到同级子模块。
//! 管：入站版本化用例到实现的映射。
//! 不管：具体用例逻辑（commit / sync / history / resolve / lifecycle 各子模块）、端口适配（detail）。
//! 联动：Rust 不允许 trait impl 分块，故用例实现都在子模块里做成 pub(super) 方法，本文件只做转发。

use super::*;
use crate::units::business::versions::api::{
    CommitDetail, CommitFileView, CommitReport, CommitRequest, DiffReport, DiffRequest,
    IgnoreReport, PullReport, PullRequest, PushReport, PushRequest, RestoreReport, SyncReport,
    Versions, WorkLog, WorkStatus,
};

impl Versions for VersionService {
    fn work_add(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::AddReport, String> {
        VersionService::work_add(self, work, agent, session, paths)
    }
    fn work_anchor_lines(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        lines: &[u64],
    ) -> Result<Option<u64>, String> {
        VersionService::work_anchor_lines(self, work, agent, session, lines)
    }
    fn work_anchor_at(&self, work: &str, session: &str, line: u64) -> Result<Option<u64>, String> {
        VersionService::work_anchor_at(self, work, session, line)
    }
    fn work_fork(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        source_session: &str,
        line: u64,
    ) -> Result<u64, String> {
        VersionService::work_fork(self, work, agent, session, source_session, line)
    }
    fn work_push_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PushRequest,
    ) -> Result<PushReport, String> {
        VersionService::work_push_branch(self, work, agent, session, req)
    }
    fn work_commit_staged(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<CommitReport, String> {
        VersionService::work_commit_staged(self, work, agent, session, req)
    }
    fn work_status(&self, work: &str, agent: &str, session: &str) -> Result<WorkStatus, String> {
        VersionService::work_status(self, work, agent, session)
    }
    fn work_diff(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &DiffRequest,
    ) -> Result<DiffReport, String> {
        VersionService::work_diff(self, work, agent, session, req)
    }
    fn work_pull_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PullRequest,
    ) -> Result<PullReport, String> {
        VersionService::work_pull_branch(self, work, agent, session, req)
    }
    fn work_sync(&self, work: &str, paths: &[String], time: i64) -> Result<SyncReport, String> {
        VersionService::work_sync(self, work, paths, time)
    }
    fn work_restore(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<RestoreReport, String> {
        VersionService::work_restore(self, work, agent, session, paths)
    }
    fn work_commit_user(
        &self,
        work: &str,
        path: &str,
        bytes: &[u8],
        time: i64,
        line: u64,
    ) -> Result<u64, String> {
        VersionService::work_commit_user(self, work, path, bytes, time, line)
    }
    fn work_import_root(&self, work: &str, time: i64) -> Result<SyncReport, String> {
        VersionService::work_import_root(self, work, time)
    }
    fn work_auto_commit(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<SyncReport, String> {
        VersionService::work_auto_commit(self, work, agent, session, req)
    }
    fn work_log(&self, work: &str, limit: usize, before: Option<u64>) -> Result<WorkLog, String> {
        VersionService::work_log(self, work, limit, before)
    }
    fn work_commit_view(&self, work: &str, commit: u64) -> Result<CommitDetail, String> {
        VersionService::work_commit_view(self, work, commit)
    }
    fn work_commit_file(
        &self,
        work: &str,
        commit: u64,
        path: &str,
    ) -> Result<CommitFileView, String> {
        VersionService::work_commit_file(self, work, commit, path)
    }
    fn work_ignore(
        &self,
        work: &str,
        op: &str,
        patterns: &[String],
    ) -> Result<IgnoreReport, String> {
        VersionService::work_ignore(self, work, op, patterns)
    }
    fn work_recover(&self, work: &str) -> Result<(), String> {
        VersionService::work_recover(self, work)
    }
    fn work_head(&self, work: &str) -> Result<Option<u64>, String> {
        VersionService::work_head(self, work)
    }
}
