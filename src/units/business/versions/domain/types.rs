//! 目的：产品版本入站面的共享 DTO 形状——版本工具、呈现层与测试只经 api 重导出使用。
//! 管：变更 / 提交 / 状态 / 差异 / 推送 / 拉取 / 同步 / 恢复的请求与回执，以及提交摘要。
//! 不管：落盘、合并与用例实现（都在 solomni-work crate 或本单元 service 适配层）。
//! 联动：api.rs 重导出这些类型；work_tools.rs 按它们渲染回执。

use serde::{Deserialize, Serialize};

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

/// 目的：提交点摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitSummary {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize")]
    pub id: u64,
    pub author: String,
    pub time: i64,
    pub message: String,
}

/// 目的：一次暂存的回执。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AddReport {
    pub staged: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: usize,
}

/// 目的：一次提交的请求。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitRequest {
    pub paths: Vec<String>,
    pub deletes: Vec<String>,
    pub message: String,
    pub time: i64,
    pub line: u64,
}

/// 目的：提交结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitReport {
    pub id: u64,
    pub changes: Vec<Change>,
}

/// 目的：推送请求。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushRequest {
    pub message: String,
    pub time: i64,
    pub line: u64,
    pub accept_main_loss: Vec<String>,
}

/// 目的：推送结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushReport {
    pub commit: Option<u64>,
    pub changes: Vec<Change>,
    pub unpushed: usize,
}

/// 目的：会话把净改动 squash 推送到主线后的回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SquashPushReport {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub commit: Option<u64>,
    pub folded: usize,
    pub changes: Vec<Change>,
}

/// 目的：同步 / 自动提交 / 初始导入的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub commit: Option<u64>,
    pub changes: Vec<Change>,
    pub unchanged: Vec<String>,
    pub missing: Vec<String>,
}

/// 目的：拉取请求。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequest {
    pub message: String,
    pub time: i64,
    pub line: u64,
}

/// 目的：拉取结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PullReport {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub branch: Option<u64>,
    pub replayed: usize,
    pub aligned: bool,
}

/// 目的：恢复结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    pub restored: Vec<String>,
    pub unchanged: usize,
}

/// 目的：差异范围。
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
            "branch" => Ok(Self::Branch),
            "commit" => Ok(Self::Commit),
            other => Err(format!(
                "scope 只认 working / staged / branch / commit，收到：{}",
                other
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Staged => "staged",
            Self::Branch => "branch",
            Self::Commit => "commit",
        }
    }
}

/// 目的：差异请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRequest {
    pub scope: DiffScope,
    pub paths: Vec<String>,
    pub commit: Option<u64>,
}

/// 目的：差异条目。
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

/// 目的：差异结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffReport {
    pub scope: DiffScope,
    pub entries: Vec<DiffEntry>,
    pub total: usize,
    pub truncated: bool,
}

/// 目的：暂停中的冲突摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RebaseView {
    pub remaining: usize,
    pub conflicts: Vec<String>,
}

/// 目的：状态结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkStatus {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub head: Option<u64>,
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub branch: Option<u64>,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<Change>,
    pub unstaged: Vec<Change>,
    pub untracked: Vec<String>,
    pub rebase: Option<RebaseView>,
    pub external_dirty: Vec<String>,
}
