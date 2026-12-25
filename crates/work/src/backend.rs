//! 目的：work 后端的语义契约——公开用例只经这里落到具体实现（内置本地后端；以后可接 Git 等）。
//! 管：Backend trait（init / 状态 / 暂存 / 提交 / 推送 / 拉取 / 历史 / 差异 / 恢复 / 过滤 / 同步）。
//! 不管：产品会话与工作区、目录在哪、CLI 渲染。
//! 联动：local.rs 的 LocalBackend 是当前唯一实现；lib.rs 的 WorkService 把用例转给这里。

use crate::api::*;
use std::path::Path;

/// 目的：一个 work 后端的全部语义。每个方法以 `.work` 实例目录定位，根与上游由实例配置给出。
/// 约束：实现不得依赖 Solomni 产品；所有返回值是 backend-neutral DTO；冲突等失败以 Err 文本如实说明。
pub trait Backend: Send + Sync {
    /// 目的：创建空 work；root 为本分支根目录，home 为实例目录。重复 init 已存在实例 = 幂等校验。
    fn init(&self, home: &Path, root: &Path) -> Result<WorkMeta, String>;
    /// 目的：读取实例配置并校验它仍可用。
    fn load(&self, home: &Path) -> Result<WorkMeta, String>;
    /// 目的：改上游地址；None = 清除上游。
    fn set_upstream(&self, home: &Path, upstream: Option<&str>) -> Result<WorkMeta, String>;
    fn info(&self, home: &Path) -> Result<WorkInfo, String>;
    fn status(&self, home: &Path) -> Result<WorkStatus, String>;
    fn add(&self, home: &Path, paths: &[String]) -> Result<AddReport, String>;
    fn commit(&self, home: &Path, req: &CommitRequest) -> Result<CommitReport, String>;
    /// 目的：把当前工作树拍成一个不移动本分支头的快照提交（消息锚点用）。
    fn snapshot(&self, home: &Path, req: &CommitRequest) -> Result<CommitReport, String>;
    /// 目的：把源实例某个提交复制到一个新实例并检出到新根（子分支 / fork 用）；不设置上游。
    fn fork_from(
        &self,
        source_home: &Path,
        dest_home: &Path,
        dest_root: &Path,
        commit: u64,
    ) -> Result<(), String>;
    /// 目的：把点名路径（或整树）按当前磁盘内容直接记成一条提交；用于外部采纳与共享树自动提交。
    fn commit_working(
        &self,
        home: &Path,
        paths: &[String],
        deletes: &[String],
        req: &CommitRequest,
    ) -> Result<SyncReport, String>;
    /// 目的：首次把工作根现有文件导入成初始提交（有上限，忽略 .workignore）。
    fn import_root(&self, home: &Path, time: i64) -> Result<SyncReport, String>;
    fn push(&self, home: &Path, req: &PushRequest) -> Result<PushReport, String>;
    fn pull(&self, home: &Path) -> Result<PullReport, String>;
    /// 目的：把会话相对同步基线的净改动合成当前主线上的一个新提交并同步两边。
    fn push_squash(&self, home: &Path, req: &SquashPushRequest)
    -> Result<SquashPushReport, String>;
    /// 目的：把当前 work 的连续祖先范围折叠成一个新提交；仅用户入口调用。
    fn squash_history(
        &self,
        home: &Path,
        req: &HistorySquashRequest,
    ) -> Result<HistorySquashReport, String>;
    fn log(&self, home: &Path, limit: usize, before: Option<u64>) -> Result<WorkLog, String>;
    /// 目的：一次取回该 work 的全部当前日志，供产品侧建立只读分页视图。
    fn log_full(&self, home: &Path) -> Result<WorkLog, String>;
    fn commit_view(&self, home: &Path, id: u64) -> Result<CommitDetail, String>;
    fn commit_file(&self, home: &Path, id: u64, path: &str) -> Result<CommitFileView, String>;
    fn diff(&self, home: &Path, req: &DiffRequest) -> Result<DiffReport, String>;
    fn restore(&self, home: &Path, paths: &[String]) -> Result<RestoreReport, String>;
    fn ignore(&self, home: &Path, op: &str, patterns: &[String]) -> Result<IgnoreReport, String>;
    fn recover(&self, home: &Path) -> Result<(), String>;
}
