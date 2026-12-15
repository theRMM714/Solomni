//! 目的：暂存区、锚点以及各版本工具（提交 / 推送 / 拉取 / 同步 / 状态 / 差异 / 恢复）的请求与回执形状。
//! 管：`Stage` / `RebaseState` / `Anchor` / 各 `*Request` / `*Report` / `WorkStatus` / `DiffRequest` / `DiffReport` 与状态纯推导。
//! 不管：三方合并与冲突（`merge.rs`）；回执渲染在 `domain::work_tools`。
//! 联动：`work_*` 工具的入参与回执（docs/versions/README.md）。

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 目的：一个会话工作副本的暂存区：基于哪条会话分支头、整棵暂存树（路径 → 内容指纹）。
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
    /// 目的：暂停时 main 的头；期间 main 前进按冲突文件判——未被主线改动则携带手解从新头重放，被改动才失效。
    #[serde(default)]
    pub main: Option<u64>,
    /// 目的：还要重放的原始提交（从旧到新，包含当前冲突提交）。
    #[serde(default)]
    pub remaining: Vec<u64>,
    /// 目的：当前提交的冲突路径集合；rebase 期间 `work_add` 只接受这些路径。
    #[serde(default)]
    pub conflicts: BTreeSet<String>,
    /// 目的：按原始提交号携带的手解（尚未重放到的冲突提交）；当前冲突提交的解决在 Stage 里。
    #[serde(default)]
    pub resolutions: BTreeMap<u64, Resolution>,
}

/// 目的：一条原始冲突提交的手解结果——已解决路径与这些路径的内容指纹（缺路径 = 解决为删除）。
/// 约束：只含冲突路径的解决内容；重放到达该提交时按它覆盖三方比较，并照跑主线保留校验。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    /// 目的：显式 `work_add` 点过的已解决路径。
    #[serde(default)]
    pub resolved: BTreeSet<String>,
    /// 目的：已解决路径的内容指纹。
    #[serde(default)]
    pub tree: Tree,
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
    /// 目的：本次推送之后会话分支还领先主线几条提交（成功推送 = 0；空结果时如实给出，
    ///   用来说明"没有可推送的改动"是内容已收敛，而不是提交丢了）。
    pub unpushed: usize,
}

/// 目的：共享工作树自动提交（`work_auto_commit`）、外部采纳（`work_sync`）与外部根首次导入（`work_import_root`）的结果——把工作区磁盘相对主线 head 的差异记成一条主线提交。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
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

/// 目的：两棵树的差异（含增删）：逐路径给改动种类与新指纹，按字典序。
pub fn tree_changes(before: &Tree, after: &Tree) -> Vec<Change> {
    let mut paths: BTreeSet<&String> = BTreeSet::new();
    paths.extend(before.keys());
    paths.extend(after.keys());
    let mut out = Vec::new();
    for path in paths {
        let b = before.get(path);
        let a = after.get(path);
        if b == a {
            continue;
        }
        out.push(Change {
            path: path.clone(),
            kind: match (b, a) {
                (None, Some(_)) => ChangeKind::Add,
                (Some(_), None) => ChangeKind::Delete,
                _ => ChangeKind::Modify,
            },
            hash: a.cloned().unwrap_or_default(),
        });
    }
    out
}

/// 目的：工作副本差异：只看参照树（暂存区或分支头）里的路径对沙箱内容（路径 → 指纹）；
///   参照有而沙箱没有 = 删除，内容不同 = 修改。未跟踪文件不在这里（同 git diff，归 status 的 untracked）。
pub fn working_changes(reference: &Tree, disk: &BTreeMap<String, String>) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, r) in reference {
        let d = disk.get(path);
        if Some(r) == d {
            continue;
        }
        out.push(Change {
            path: path.clone(),
            kind: match d {
                None => ChangeKind::Delete,
                _ => ChangeKind::Modify,
            },
            hash: d.cloned().unwrap_or_default(),
        });
    }
    out
}

/// 目的：状态三段的纯推导：staged = 暂存树对分支头；unstaged = 沙箱对参照（有暂存用暂存树，否则分支头）；
///   untracked = 沙箱**可见**文件里分支与暂存都没有的。冲突态（rebase）的暂存树是合并态，照同一口径算。
///   disk 给沙箱全部文件（参照路径被忽略名单遮住时不误报删除）；visible 只决定 untracked 的发现面。
pub fn status_parts(
    branch: &Tree,
    staged_tree: Option<&Tree>,
    disk: &BTreeMap<String, String>,
    visible: &BTreeSet<String>,
) -> (Vec<Change>, Vec<Change>, Vec<String>) {
    let staged = match staged_tree {
        Some(t) => tree_changes(branch, t),
        None => Vec::new(),
    };
    let reference = staged_tree.unwrap_or(branch);
    let unstaged = working_changes(reference, disk);
    let untracked = visible
        .iter()
        .filter(|p| !branch.contains_key(*p) && !staged_tree.is_some_and(|t| t.contains_key(*p)))
        .cloned()
        .collect();
    (staged, unstaged, untracked)
}

/// 目的：状态里的 rebase 冲突态摘要：还剩几条提交要重放、当前冲突路径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RebaseView {
    pub remaining: usize,
    pub conflicts: Vec<String>,
}

/// 目的：work_status 的结果——会话工作副本相对「沙箱 / 暂存 / 分支头 / main 头」的四参照状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkStatus {
    /// 目的：主线 head；空仓库 = None。
    pub head: Option<u64>,
    /// 目的：会话分支 head；还没建分支 = None。
    pub branch: Option<u64>,
    /// 目的：分支领先 main 的提交数（未推送）。
    pub ahead: usize,
    /// 目的：main 领先分支的提交数（未拉取）。
    pub behind: usize,
    /// 目的：已暂存未提交（暂存树对分支头）。
    pub staged: Vec<Change>,
    /// 目的：工作副本未暂存改动（沙箱对参照树）。
    pub unstaged: Vec<Change>,
    /// 目的：沙箱可见文件里分支与暂存都没有的（遵守 .workignore）。
    pub untracked: Vec<String>,
    /// 目的：暂停中的逐提交 rebase 冲突态；None = 没有。
    pub rebase: Option<RebaseView>,
    /// 目的：外部工作区里受管路径磁盘与 main head 不一致的清单（推送会被它拒绝，先 work_sync 采纳）。
    pub external_dirty: Vec<String>,
}

/// 目的：work_pull 的请求：重放生成新提交时沿用的说明缺省与时间/行锚。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequest {
    pub message: String,
    /// 目的：提交时间（由调用方给：本单元不持时钟）。
    pub time: i64,
    /// 目的：提交锚的行号（这一席下一条转录行的 id）。
    pub line: u64,
}

/// 目的：work_pull 的结果：分支重放到 main 头后的新头；aligned = 分支已含 main 最新内容，无需重放。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PullReport {
    /// 目的：拉取后的会话分支 head；还没建分支 = None。
    pub branch: Option<u64>,
    /// 目的：这次重放的分支提交条数。
    pub replayed: usize,
    /// 目的：分支已含主线最新内容（没重放）。
    pub aligned: bool,
}

/// 目的：work_restore 的结果：从分支头恢复的路径与内容已一致的条数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RestoreReport {
    pub restored: Vec<String>,
    pub unchanged: usize,
}

/// 目的：work_diff 的比较范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffScope {
    /// 工作副本对参照（有暂存对暂存树，否则对分支头）——同 git diff。
    Working,
    /// 暂存树对分支头——同 git diff --cached。
    Staged,
    /// 分支头对 main 头——推送将重放的净差异。
    Branch,
    /// 一条提交对它父提交——同 git show。
    Commit,
}

impl DiffScope {
    /// 目的：从工具参数解析范围；缺省 working。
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

/// 目的：work_diff 的请求：范围 + 可选路径过滤 + commit 范围点名的提交号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRequest {
    pub scope: DiffScope,
    /// 目的：只看这些路径（文件或文件夹前缀）；空 = 全部差异。
    pub paths: Vec<String>,
    /// 目的：scope=commit 时必填。
    pub commit: Option<u64>,
}

/// 目的：work_diff 里一条路径的差异：文本给渲染后的 hunks；二进制 / 过大只给元信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffEntry {
    pub path: String,
    pub kind: ChangeKind,
    /// 目的：新侧字节数（删除 = 0）。
    pub size: u64,
    pub binary: bool,
    /// 目的：任一侧超过文本上限，不做行级比较。
    pub too_large: bool,
    /// 目的：渲染后的 diff 超字符上限被截断。
    pub truncated: bool,
    pub diff: Option<String>,
}

/// 目的：work_diff 的结果：条目有上限，超出只计数（total / truncated）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffReport {
    pub scope: DiffScope,
    pub entries: Vec<DiffEntry>,
    /// 目的：过滤后的差异路径总数。
    pub total: usize,
    /// 目的：还有更多差异路径没列出。
    pub truncated: bool,
}
