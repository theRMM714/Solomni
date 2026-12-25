//! 目的：work 用例门面——CLI 与产品都只经 WorkService 使用 work，后端由构造时注入。
//! 管：WorkService（委托 Backend）与默认的本地后端装配。
//! 不管：后端实现（local.rs）、CLI 渲染（cli.rs）、产品会话/工作区映射。
//! 联动：backend.rs 是契约；crates/work 外的调用方不接触具体后端。

use crate::api::*;
use crate::backend::Backend;
use crate::local::LocalBackend;
use std::path::Path;
use std::sync::Arc;

pub struct WorkService {
    backend: Arc<dyn Backend>,
}

impl WorkService {
    /// 目的：用内置本地后端装配（CLI 默认）。
    pub fn local() -> Self {
        WorkService {
            backend: Arc::new(LocalBackend::new()),
        }
    }

    /// 目的：注入任意后端（未来 Git 后端或测试替身）。
    pub fn with_backend(backend: Arc<dyn Backend>) -> Self {
        WorkService { backend }
    }

    pub fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }

    pub fn init(&self, home: &Path, root: &Path) -> Result<WorkMeta, String> {
        self.backend.init(home, root)
    }

    pub fn load(&self, home: &Path) -> Result<WorkMeta, String> {
        self.backend.load(home)
    }

    pub fn set_upstream(&self, home: &Path, upstream: Option<&str>) -> Result<WorkMeta, String> {
        self.backend.set_upstream(home, upstream)
    }

    pub fn info(&self, home: &Path) -> Result<WorkInfo, String> {
        self.backend.info(home)
    }

    pub fn status(&self, home: &Path) -> Result<WorkStatus, String> {
        self.backend.status(home)
    }

    pub fn add(&self, home: &Path, paths: &[String]) -> Result<AddReport, String> {
        self.backend.add(home, paths)
    }

    pub fn commit(&self, home: &Path, req: &CommitRequest) -> Result<CommitReport, String> {
        self.backend.commit(home, req)
    }

    pub fn snapshot(&self, home: &Path, req: &CommitRequest) -> Result<CommitReport, String> {
        self.backend.snapshot(home, req)
    }

    pub fn fork_from(
        &self,
        source_home: &Path,
        dest_home: &Path,
        dest_root: &Path,
        commit: u64,
    ) -> Result<(), String> {
        self.backend
            .fork_from(source_home, dest_home, dest_root, commit)
    }

    pub fn commit_working(
        &self,
        home: &Path,
        paths: &[String],
        deletes: &[String],
        req: &CommitRequest,
    ) -> Result<SyncReport, String> {
        self.backend.commit_working(home, paths, deletes, req)
    }

    pub fn import_root(&self, home: &Path, time: i64) -> Result<SyncReport, String> {
        self.backend.import_root(home, time)
    }

    pub fn push(&self, home: &Path, req: &PushRequest) -> Result<PushReport, String> {
        self.backend.push(home, req)
    }

    pub fn pull(&self, home: &Path) -> Result<PullReport, String> {
        self.backend.pull(home)
    }

    pub fn push_squash(
        &self,
        home: &Path,
        req: &SquashPushRequest,
    ) -> Result<SquashPushReport, String> {
        self.backend.push_squash(home, req)
    }

    pub fn squash_history(
        &self,
        home: &Path,
        req: &HistorySquashRequest,
    ) -> Result<HistorySquashReport, String> {
        self.backend.squash_history(home, req)
    }

    pub fn log(&self, home: &Path, limit: usize, before: Option<u64>) -> Result<WorkLog, String> {
        self.backend.log(home, limit, before)
    }

    pub fn log_full(&self, home: &Path) -> Result<WorkLog, String> {
        self.backend.log_full(home)
    }

    pub fn commit_view(&self, home: &Path, id: u64) -> Result<CommitDetail, String> {
        self.backend.commit_view(home, id)
    }

    pub fn commit_file(&self, home: &Path, id: u64, path: &str) -> Result<CommitFileView, String> {
        self.backend.commit_file(home, id, path)
    }

    pub fn diff(&self, home: &Path, req: &DiffRequest) -> Result<DiffReport, String> {
        self.backend.diff(home, req)
    }

    pub fn restore(&self, home: &Path, paths: &[String]) -> Result<RestoreReport, String> {
        self.backend.restore(home, paths)
    }

    pub fn ignore(
        &self,
        home: &Path,
        op: &str,
        patterns: &[String],
    ) -> Result<IgnoreReport, String> {
        self.backend.ignore(home, op, patterns)
    }

    pub fn recover(&self, home: &Path) -> Result<(), String> {
        self.backend.recover(home)
    }
}
