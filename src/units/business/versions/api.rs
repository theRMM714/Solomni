//! 目的：版本库单元的入站面——其它单元与呈现层要版本化只准用这里（不许碰 `domain` / `ports`）。
//! 管：`Versions` 用例 trait 与它的视图类型（提交 / 拉取 / 推送 / 状态 / 差异 / 回退 / 留档 / 回收），并重导出领域共享类型。
//! 不管：用例实现（在 `service/`）；三方比较与提交记录的纯规则（在 `domain/`）；落盘机制（在 `detail/`）；目录在哪（问 `workspace`）。
//! 联动：实现见 `service.rs`；`tools` / `turn` / `work` 经本面取版本化。

pub use crate::units::business::versions::domain::asset::{
    MAX_ASSET_BYTES, VERSION_TEXT_LIMIT, media_hint,
};

pub use crate::units::business::workbench::api::VersionRef;

/// 目的：`work_*` 工具的名字、取参与回执拼装——`tools` 与 `turn` 只从这里取，不碰 domain。
#[allow(unused_imports)]
pub use crate::units::business::versions::domain::work_tools::{
    ADD, COMMIT, IGNORE, IgnoreReport, PUSH, is_work_tool, render_add, render_commit,
    render_ignore, render_push, str_arg, str_list,
};

#[allow(unused_imports)]
pub use crate::units::business::versions::domain::workstore::{
    AddReport, Change, ChangeKind, CommitReport, CommitRequest, CommitSummary, MergeReview,
    PushReport, PushRequest, SyncReport,
};

/// 目的：`work_*` 工具执行者——`turn` 装配工具面时按席的面发放的工具 id 现取。
#[allow(unused_imports)]
pub use crate::units::business::versions::service::work_tools::{WorkHandler, work_handlers};

/// 目的：独立工作树与共享工作树的策略——组合根接策略表时成对接。
#[allow(unused_imports)]
pub use crate::units::business::versions::service::policies::{shared_policy, versioned_policy};

/// 目的：一次写入门禁查询的结果：路径是否受管、当前内容与基线版本各是什么。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct PathGateInfo {
    /// 目的：工作树内的相对路径（斜杠分隔）。
    pub path: String,
    /// 目的：主线 head 树或该 agent 工作线 head 树里有这个路径（受管）。
    /// 约束：受管才要求观察；新建 / 构建产物 / scratch 不受门禁。
    pub tracked: bool,
    /// 目的：沙箱当前内容的版本；文件不存在（含已删除）= None。
    pub current: Option<VersionRef>,
    /// 目的：受管版本的基线：优先该 agent 工作线 head，其次主线 head；都没有 = None。
    pub base: Option<VersionRef>,
}

/// 目的：提交历史的一条（不含整棵树，列表可安全分页）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WorkLogEntry {
    pub id: u64,
    pub parent: Option<u64>,
    pub author: String,
    pub session: String,
    pub time: i64,
    pub message: String,
    /// 目的：这次提交改了几条路径。
    pub changes: usize,
    /// 目的：这条提交在**当前 head 的祖先链**上吗？用户回滚离开过的提交仍保留，但会标 false。
    pub on_head: bool,
    /// 目的：这条提交已经在主线里了吗（工作线提交未推送时 false）。
    pub pushed: bool,
}

/// 目的：某个工作的提交历史视图（分页；当前 head 单独给出）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WorkLog {
    pub head: Option<CommitSummary>,
    pub commits: Vec<WorkLogEntry>,
    /// 目的：该工作现存提交总数（含已离开当前线的）。
    pub total: usize,
    /// 目的：还有更早的提交没放进这一页。
    pub truncated: bool,
}

/// 目的：提交详情里的一条改动（带对象大小与媒体提示）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChangeView {
    pub path: String,
    pub kind: ChangeKind,
    pub hash: String,
    /// 目的：删除 = 0；新增/修改 = 该对象字节数。
    pub size: u64,
    pub media_type: Option<String>,
}

/// 目的：一条提交的详情（改动清单有上限，超出如实标注）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CommitDetail {
    pub id: u64,
    pub parent: Option<u64>,
    pub author: String,
    pub session: String,
    pub time: i64,
    pub message: String,
    pub changes: Vec<ChangeView>,
    pub changes_truncated: bool,
}

/// 目的：一条提交里某个文件的内容预览（文本最多 VERSION_TEXT_LIMIT；二进制只给元信息）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CommitFileView {
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub media_type: Option<String>,
    pub text: Option<String>,
    pub truncated: bool,
    pub too_large: bool,
}

/// 目的：版本库的**用例面**（`service.rs` 实现）：一次工作的共享区怎么变，走这里。
/// 约束：出站端口（`WorkStore`）**只由它持有**（R12）；"在哪儿"由 `workspace::api::Workspace` 回答。
pub trait Versions: Send + Sync {
    /// **暂存**：把沙箱里点名的路径放进该会话的暂存区（不存在 = 暂存删除）；不写提交。
    /// 约束：`.workignore` 只限制目录展开；显式点名的单文件仍可暂存（同 git add -f）。
    fn work_add(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<AddReport, String>;
    /// **暂存提交**：把暂存区相对工作线头的差异记成该工作线的一条提交；没有暂存改动就拒绝。
    fn work_commit_staged(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<CommitReport, String>;
    /// 目的：给一批消息行共用一次工作状态快照；已有锚点的行不覆盖。
    fn work_anchor_lines(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        lines: &[u64],
    ) -> Result<Option<u64>, String>;
    /// 目的：查某行消息的锚点提交号；没有该行锚点 = None。
    #[allow(dead_code)]
    fn work_anchor_at(&self, work: &str, session: &str, line: u64) -> Result<Option<u64>, String>;
    /// **fork 检出**：用源会话某行锚点的快照提交建立新会话分支、铺开新沙箱并复制锚点暂存区。
    /// 约束：只动新会话的分支/检出/暂存；原会话与 main 不动。
    fn work_fork(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        source_session: &str,
        line: u64,
    ) -> Result<u64, String>;
    /// **会话分支推送**：把会话分支 `refs/heads/<session>` 的净改动 rebase 到 main 后快进；冲突时 main 与分支不动。
    /// 约束：冲突路径可由暂存区按 `work_add` 手动解决结果覆盖；非冲突路径有未提交暂存则拒绝。
    fn work_push_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PushRequest,
    ) -> Result<PushReport, String>;
    /// **自动提交**：共享工作树会话的改动直接记成主线提交。
    /// 约束：`paths` 与 `deletes` 非空时只提交这些路径；都空时扫描整棵共享树。一次调用一条提交。
    fn work_auto_commit(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<SyncReport, String>;
    /// 目的：首次绑定外部工作区时把工作区现有文件导入成初始提交（有上限、忽略 VCS / 依赖目录）。
    /// 约束：已有 head 时无操作；单文件超限 / 总上限截断时只导入可导入的部分。
    fn work_import_root(&self, work: &str, time: i64) -> Result<SyncReport, String>;
    /// **过滤名单**：读写本工作的 `.workignore`（`op` = list / add / remove）。
    /// 约束：规则只决定**哪些路径算工作区内容**（首次导入、状态里的未跟踪清单、提交展开与 grep）；
    ///   显式点名的单个文件照样可读写，已跟踪的文件不会因为新规则消失。只动版本库目录，不碰 `.gitignore`。
    fn work_ignore(
        &self,
        work: &str,
        op: &str,
        patterns: &[String],
    ) -> Result<IgnoreReport, String>;
    /// 目的：把该工作未完成的版本库事务重放到一致状态；没有待恢复事务 = 无操作。
    fn work_recover(&self, work: &str) -> Result<(), String>;
    /// **用户投喂**：一次权威提交（作者 = user），不做冲突拦截；返回提交号。
    fn work_commit_user(
        &self,
        work: &str,
        path: &str,
        bytes: &[u8],
        time: i64,
        line: u64,
    ) -> Result<u64, String>;
    /// 目的：提交历史（新→旧，可按 id 分页）+ 当前 head + 每条是否在当前祖先链上。
    /// 约束：只读；不返回整棵树或文件内容。
    fn work_log(&self, work: &str, limit: usize, before: Option<u64>) -> Result<WorkLog, String>;
    /// 目的：一条提交的详情（改动清单、对象大小与媒体提示）。
    fn work_commit_view(&self, work: &str, commit: u64) -> Result<CommitDetail, String>;
    /// 目的：该提交里某个文件的内容预览；路径必须真在这条提交的树里。
    fn work_commit_file(
        &self,
        work: &str,
        commit: u64,
        path: &str,
    ) -> Result<CommitFileView, String>;
    /// 目的：读取、批准或拒绝一次待核心/验收席复核的冲突合并结果。
    fn work_merge_review(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        approve: Option<bool>,
        note: &str,
        reviewer: &str,
    ) -> Result<String, String>;
    /// 共享区当前提交点。
    #[allow(dead_code)]
    fn work_head(&self, work: &str) -> Result<Option<u64>, String>;
}
