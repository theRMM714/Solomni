//! 目的：暂存区、锚点以及提交、推送、同步的回执形状。
//! 管：`Stage` / `RebaseState` / `Anchor` / `AddReport` / `CommitRequest` / `CommitReport` / `PushRequest` / `PushReport` / `SyncReport`。
//! 不管：判定本身（提交侧在 `merge.rs`）；回执渲染在呈现层。
//! 联动：`work_add` / `work_commit` / `work_push` / `work_anchor` 的入参与回执（docs/workspace/README.md）。

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// 目的：一个会话工作副本的暂存区：基于哪条工作线头、整棵暂存树（路径 → 内容指纹）。
/// 约束：基准头变了（推送 / 回退）旧暂存就不再生效，下一次 `work_add` 按当前头重新开始。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    #[serde(default)]
    pub base: Option<u64>,
    #[serde(default)]
    pub tree: Tree,
    /// 目的：本次显式 `work_add` 点过的路径（含内容未变与暂存删除），供推送冲突按手动解决结果覆盖。
    #[serde(default)]
    pub resolved: BTreeSet<String>,
    /// 目的：本会话正在进行的逐提交 rebase 冲突状态；None = 没有暂停中的 rebase。
    #[serde(default)]
    pub rebase: Option<RebaseState>,
    /// 目的：已通过自动校验、等待核心/验收席复核的合并结果；None = 没有待复核结果。
    #[serde(default)]
    pub review: Option<MergeReview>,
}

/// 目的：一次待复核的冲突合并结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeReview {
    /// 目的：重放完成后的最终分支提交（复核通过前主干与会话分支都不动）。
    pub final_id: u64,
    /// 目的：请求复核时的主线头；复核时主线前进则该结果失效。
    pub main_head: Option<u64>,
    /// 目的：请求复核时的会话分支头；复核时分支被改动则该结果失效。
    pub original_head: Option<u64>,
    /// 目的：进入复核前的工作副本基线树，批准后用它把工作副本快进到最终树。
    pub checkout_base: Tree,
    /// 目的：主线到合并结果的全部改动路径（供复核摘要）。
    pub changed_paths: Vec<String>,
}

/// 目的：逐提交 rebase 的暂停状态——已重放的会话分支前缀与还要重放的原始提交。
/// 约束：`remaining` 按从旧到新排列，第一个是当前产生冲突、待手动解决的提交。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebaseState {
    /// 目的：已经重放成功的分支前缀（当前提交的新父）。
    #[serde(default)]
    pub new_head: Option<u64>,
    /// 目的：暂停前的会话分支头；分支引用在完成前保持指向它。
    #[serde(default)]
    pub original_head: Option<u64>,
    /// 目的：暂停时 main 的头；期间 main 前进则该状态失效。
    #[serde(default)]
    pub main: Option<u64>,
    /// 目的：还要重放的原始提交（从旧到新，包含当前冲突提交）。
    #[serde(default)]
    pub remaining: Vec<u64>,
    /// 目的：当前提交的冲突路径集合；rebase 期间 `work_add` 只接受这些路径。
    #[serde(default)]
    pub conflicts: BTreeSet<String>,
}

/// 目的：消息锚点——不可变的会话工作状态快照：一个工作树提交 + 当时暂存区。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    /// 目的：工作树快照提交（不移动分支；fork 以它为起点）。
    pub commit: u64,
    /// 目的：锚点时刻的暂存区；fork 时复制到新会话分支。
    #[serde(default)]
    pub stage: Option<Stage>,
}

/// 目的：一次暂存的回执：新加入 / 内容更新的路径与暂存删除的路径。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AddReport {
    pub staged: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: usize,
}

/// 目的：一次提交的请求（收口成对象：路径 + 显式删除 + 说明 + 时间）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitRequest {
    pub paths: Vec<String>,
    pub deletes: Vec<String>,
    pub message: String,
    /// 目的：提交时间（由调用方给：本单元不持时钟）。
    pub time: i64,
    /// 目的：提交锚的行号（调用方给：这一席下一条转录行的 id）。
    pub line: u64,
}

/// 目的：work_commit 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitReport {
    pub id: u64,
    pub changes: Vec<Change>,
}

/// 目的：work_push 的请求：squash 进主线的那条提交的说明与转录行。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushRequest {
    pub message: String,
    /// 目的：提交时间（由调用方给：本单元不持时钟）。
    pub time: i64,
    /// 目的：提交锚的行号（这一席下一条转录行的 id）。
    pub line: u64,
    /// 目的：明确接受主线内容丢失的冲突路径（正常应为空；用于人工确认过的特殊解决）。
    pub accept_main_loss: Vec<String>,
}

/// 目的：work_push 的结果：`commit` 为空 = 没有可推送的改动。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushReport {
    pub commit: Option<u64>,
    /// 目的：这次落到主线的改动。
    pub changes: Vec<Change>,
    /// 目的：本次推送之后工作线还领先主线几条提交（成功推送 = 0；空结果时如实给出，
    ///   用来说明"没有可推送的改动"是内容已收敛，而不是提交丢了）。
    pub unpushed: usize,
    /// 目的：冲突合并结果已生成但尚未更新主线，等待核心/验收席复核。
    pub review_pending: bool,
}

/// 目的：`work_sync` 的结果——把工作区当前内容采纳成一条 author=external 的提交。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// 目的：采纳后的新 head；没有可同步的改动 = None。
    pub commit: Option<u64>,
    /// 目的：采纳的变更（新增 / 修改 / 删除）。
    pub changes: Vec<Change>,
    /// 目的：磁盘与 head 一致、无需变更的路径。
    pub unchanged: Vec<String>,
    /// 目的：请求里工作区与版本库都没有的路径。
    pub missing: Vec<String>,
}
