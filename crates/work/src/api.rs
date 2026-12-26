//! 目的：work 一级资源的公开形状——配置、状态、提交、差异与同步的回执；不含产品概念。
//! 管：WorkInfo / WorkStatus / 提交与差异 DTO / WorkMeta（`.work/config.yaml` 的形状）。
//! 不管：落盘与执行（backend / local）；产品会话或工作区（调用方）。
//! 联动：backend.rs 的 Backend 契约以这些类型为输入输出；cli.rs 把回执渲染成文本。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 目的：单文件进入 work 内容面的上限（超出整次拒绝）；超过阈值的大文件走分块清单。
pub const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// 目的：超过它就改用分块清单存储的阈值（字节）。
pub const CHUNK_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;
/// 目的：分块清单里每块的目标字节数（最后一块可以更短）。
pub const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
/// 目的：文本预览上限。
pub const VERSION_TEXT_LIMIT: usize = 16 * 1024;
/// 目的：一次历史页 / 提交详情最多列出的条数。
pub const MAX_LOG_LIMIT: usize = 200;
pub const MAX_COMMIT_CHANGES: usize = 500;
pub const MAX_DIFF_FILES: usize = 50;
pub const MAX_DIFF_TEXT_BYTES: usize = 256 * 1024;
pub const MAX_DIFF_RENDER_CHARS: usize = 16 * 1024;

/// 目的：提交号在 JSON 边界统一用十进制字符串，避免 JavaScript 在 2^53 以上丢精度。
pub mod commit_id {
    use serde::Serializer;

    /// 目的：把提交号序列化成十进制字符串。
    pub fn serialize<S>(id: &u64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&id.to_string())
    }

    /// 目的：把可选提交号序列化成十进制字符串或 null。
    pub fn serialize_opt<S>(id: &Option<u64>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match id {
            Some(id) => serializer.serialize_some(&id.to_string()),
            None => serializer.serialize_none(),
        }
    }

    /// 目的：解析入站提交号；JSON 边界只认十进制字符串。
    pub fn parse(value: &serde_json::Value) -> Result<u64, String> {
        let serde_json::Value::String(raw) = value else {
            return Err("提交号必须是十进制字符串".to_string());
        };
        raw.parse::<u64>()
            .map_err(|_| format!("提交号必须是十进制字符串：{raw}"))
    }
}

/// 目的：`.work/config.yaml` 的唯一形状：本分支的根、稳定 id 与上游地址。
/// 约束：root 是本分支工作树；config 自身在 `.work/` 里，两者可以分离。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkMeta {
    /// 目的：配置格式版本；当前唯一取值 1。
    #[serde(default = "one")]
    pub version: u32,
    /// 目的：本 work 实例的稳定 id（由创建时的根、时间与随机量派生）。
    pub id: String,
    /// 目的：本分支根目录（绝对路径）。
    pub root: String,
    /// 目的：上游分支地址（本地后端为上游 `.work` 目录）；无上游 = None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
}

fn one() -> u32 {
    1
}

/// 目的：一次 work 操作看到的实例信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkInfo {
    pub home: String,
    pub id: String,
    pub root: String,
    pub upstream: Option<String>,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub head: Option<u64>,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub upstream_head: Option<u64>,
}

/// 目的：一次改动是新增、修改还是删除。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Add,
    Modify,
    Delete,
}

/// 目的：一条路径的改动（新内容指纹；删除为空串）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
    pub hash: String,
}

/// 目的：暂存与提交的报告。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AddReport {
    pub staged: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: usize,
}

/// 目的：暂存提交.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    #[serde(default)]
    pub base: Option<u64>,
    #[serde(default)]
    pub tree: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitRequest {
    pub message: String,
    pub author: String,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitReport {
    #[serde(serialize_with = "crate::api::commit_id::serialize")]
    pub id: u64,
    pub changes: Vec<Change>,
}

/// 目的：推送请求；`accept_upstream_loss` 是人工确认后允许丢弃的上游改动路径。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushRequest {
    pub accept_upstream_loss: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushReport {
    /// 目的：推送后上游分支 head（成功且无新改动时为当前上游 head）。
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub upstream_head: Option<u64>,
    /// 目的：本次重放到上游的提交条数。
    pub replayed: usize,
    /// 目的：本次落到上游的净改动。
    pub changes: Vec<Change>,
    /// 目的：本地仍领先上游的提交条数；成功 = 0。
    pub unpushed: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequest {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullReport {
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub local_head: Option<u64>,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub upstream_head: Option<u64>,
    pub replayed: usize,
    pub aligned: bool,
}

/// 目的：work 状态：本分支相对工作树 / 暂存 / 上游的观察。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkStatus {
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub local_head: Option<u64>,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub upstream_head: Option<u64>,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<Change>,
    pub unstaged: Vec<Change>,
    pub untracked: Vec<String>,
    /// 目的：外部根里受管路径与本地 head 不一致的清单（同步前推送会拒绝）。
    pub external_dirty: Vec<String>,
    /// 目的：暂停中的推送/拉取冲突；None = 没有。
    pub replay: Option<ReplayView>,
}

/// 目的：暂停中的重放冲突摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplayView {
    /// 目的：`push` 或 `pull`。
    pub direction: String,
    /// 目的：当前提交里需要人工解决的冲突路径。
    pub conflicts: Vec<String>,
    /// 目的：已经 `work add` 过的冲突路径。
    pub resolved: Vec<String>,
    /// 目的：还剩几条提交要重放（含当前）。
    pub remaining: usize,
}

/// 目的：历史列表行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkLogEntry {
    #[serde(serialize_with = "crate::api::commit_id::serialize")]
    pub id: u64,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub parent: Option<u64>,
    pub author: String,
    pub time: i64,
    pub message: String,
    pub changes: usize,
    pub on_head: bool,
    pub in_upstream: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitSummary {
    #[serde(serialize_with = "crate::api::commit_id::serialize")]
    pub id: u64,
    pub author: String,
    pub time: i64,
    pub message: String,
}

impl From<&Commit> for CommitSummary {
    fn from(c: &Commit) -> Self {
        CommitSummary {
            id: c.id,
            author: c.author.clone(),
            time: c.time,
            message: c.message.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkLog {
    pub head: Option<CommitSummary>,
    pub commits: Vec<WorkLogEntry>,
    pub total: usize,
    pub truncated: bool,
}

/// 目的：`work history squash` 要折叠的连续范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistorySquashRange {
    All,
    Last(usize),
    Range { base: u64, tip: u64 },
}

/// 目的：用户发起的 work 历史重建请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistorySquashRequest {
    pub range: HistorySquashRange,
    pub message: String,
    pub author: String,
    pub time: i64,
}

/// 目的：历史重建回执：旧 head、新提交、父提交与被折叠的提交数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistorySquashReport {
    #[serde(serialize_with = "crate::api::commit_id::serialize")]
    pub previous_head: u64,
    #[serde(serialize_with = "crate::api::commit_id::serialize")]
    pub head: u64,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub parent: Option<u64>,
    pub folded: usize,
}

/// 目的：`work_push_squash` 把会话 work 的净改动合成为主线提交的请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SquashPushRequest {
    pub message: String,
    pub author: String,
    pub time: i64,
}

/// 目的：squash 推送回执：新主线 head、被折叠的本地提交数与净改动。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SquashPushReport {
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub upstream_head: Option<u64>,
    pub folded: usize,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeView {
    pub path: String,
    pub kind: ChangeKind,
    pub hash: String,
    pub size: u64,
    pub media_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitDetail {
    #[serde(serialize_with = "crate::api::commit_id::serialize")]
    pub id: u64,
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub parent: Option<u64>,
    pub author: String,
    pub time: i64,
    pub message: String,
    pub changes: Vec<ChangeView>,
    pub changes_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitFileView {
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub media_type: Option<String>,
    pub text: Option<String>,
    pub truncated: bool,
    pub too_large: bool,
}

/// 目的：差异范围（工作树 / 暂存 / 本分支对上游 / 单提交对父）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffScope {
    Working,
    Staged,
    Branch,
    Commit,
}

impl DiffScope {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "working" => Ok(Self::Working),
            "staged" => Ok(Self::Staged),
            "branch" | "upstream" => Ok(Self::Branch),
            "commit" => Ok(Self::Commit),
            other => Err(format!(
                "scope 只认 working / staged / branch / commit，收到：{}",
                other
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Staged => "staged",
            Self::Branch => "branch",
            Self::Commit => "commit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRequest {
    pub scope: DiffScope,
    pub paths: Vec<String>,
    pub commit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffEntry {
    pub path: String,
    pub kind: ChangeKind,
    pub size: u64,
    pub binary: bool,
    pub too_large: bool,
    pub truncated: bool,
    pub diff: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffReport {
    pub scope: DiffScope,
    pub entries: Vec<DiffEntry>,
    pub total: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    pub restored: Vec<String>,
    pub unchanged: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct IgnoreReport {
    pub rules: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    #[serde(serialize_with = "crate::api::commit_id::serialize_opt")]
    pub commit: Option<u64>,
    pub changes: Vec<Change>,
    pub unchanged: Vec<String>,
    pub missing: Vec<String>,
}

/// 目的：一次提交点在库内的完整形状：哈希 id、父提交、作者时间与整棵树。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub id: u64,
    #[serde(default)]
    pub parent: Option<u64>,
    pub author: String,
    pub time: i64,
    pub message: String,
    #[serde(default)]
    pub tree: BTreeMap<String, String>,
}

/// 目的：一次 CLI 执行的结果（供二进制与测试捕获，不直接打印）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliOutcome {
    /// 目的：成功回执。
    pub fn ok(stdout: String) -> Self {
        CliOutcome {
            code: 0,
            stdout,
            stderr: String::new(),
        }
    }
    pub fn err(code: i32, msg: String) -> Self {
        CliOutcome {
            code,
            stdout: String::new(),
            stderr: msg,
        }
    }
}
