//! 目的：工作区实体——一棵或多棵会话树共用的文件面（共享区 + 版本历史）的记录形状。
//! 管：`WorkspaceTop`（`workspace.yaml` 的唯一形状）：标识、名字、工作台策略、外部根与创建时刻；
//!   以及 `WorkSnip`（共享区一次读取的结果形状：正文 + 完整大小 + 是否截断）。
//! 不管：目录怎么拼（`topology`）；策略语义与铺局（`workbench`）；落盘（`detail/`）。
//! 联动：适配层读写 `workspace.yaml`；`service` 与呈现层只经 `WorkspaceTop` 认识一个工作区。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 目的：一个工作区——会话树挂在它下面，共享区与版本历史属于它，不随某一棵树的删除而消失。
/// 约束：`id` 是内部存储键（目录名），也是会话 meta 里引用它的键，建好不再改、不给人看；
///   `name` 是给人看的显示名，可改、允许重名（重名靠 `id` 区分）；工作区恒有仓库，
///   是否用独立工作树由会话自己的 `worktree` 决定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTop {
    /// 目的：工作区标识（= `data/workspaces/` 下的目录名；建好不再改；会话按它引用，改名不牵动引用）。
    pub id: String,
    /// 目的：给人看的显示名（外部根默认取根目录名，产品内由用户给；可重命名、允许重名）。
    pub name: String,
    /// 目的：绑定的外部根；`None` = 共享区落在产品内（`<工作区>/work`）。
    /// 约束：写在这里就是唯一真相——会话侧不再有布局投影。
    #[serde(default)]
    pub root: Option<PathBuf>,
    /// 目的：建绑时外部根的落点身份（`kernel::api::locus` 的键）：路径别名（联接 / 符号链接 / 短名）与
    ///   换绑复核靠它认出"同一个目录"；取不到身份时为 `None`（只按路径文本认）。
    #[serde(default)]
    pub root_locus: Option<String>,
    /// 目的：创建时刻（Unix 秒）。
    pub created_at: i64,
}

impl WorkspaceTop {
    /// 目的：共享区是不是一个外部目录（不是产品自己建的 `work/`）。
    pub fn external(&self) -> bool {
        self.root.is_some()
    }
}

/// 目的：工作区读模型的不可变共享快照——记录、树名目录索引、外部根失联事实、损坏记录与版本。
/// 约束：不包含树内文件清单 / 用量等按需大 IO；读侧对同版本复用同一份数据。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    /// 目的：公共快照版本：记录、树名目录索引、根失联或损坏记录任一变化时提升。
    pub version: u64,
    /// 目的：id → 已解析工作区记录（稳定按 id 排序）。
    pub records: BTreeMap<String, WorkspaceTop>,
    /// 目的：id → `trees/` 下的树名列表（只缓存目录名，不缓存树内文件）。
    pub trees: BTreeMap<String, Vec<String>>,
    /// 目的：id → 外部根是否失联（产品内工作区恒 false）。
    pub root_missing: BTreeMap<String, bool>,
    /// 目的：id → 记录解析 / 校验失败的原因（损坏记录不混进有效清单）。
    pub damaged: BTreeMap<String, String>,
    /// 目的：目录整体清点失败的错误态（last-good 快照仍可读其他事实；从未成功则构造失败）。
    pub error: Option<String>,
}

impl WorkspaceSnapshot {
    /// 目的：稳定清点全部有效记录；有损坏记录时按既有语义如实报错（不静默跳过）。
    pub fn list(&self) -> Result<Vec<WorkspaceTop>, String> {
        if let Some(error) = self.damaged.values().next() {
            return Err(error.clone());
        }
        Ok(self.records.values().cloned().collect())
    }

    /// 目的：按 id 读一条已解析记录；不存在 / 损坏都如实报错。
    pub fn read(&self, id: &str) -> Result<WorkspaceTop, String> {
        if let Some(error) = self.damaged.get(id) {
            return Err(error.clone());
        }
        self.records
            .get(id)
            .cloned()
            .ok_or_else(|| format!("没有这个工作区：{}", id))
    }

    /// 目的：该工作区的树名目录索引；不存在 / 损坏如实报错。
    pub fn trees_of(&self, id: &str) -> Result<Vec<String>, String> {
        self.read(id)?;
        Ok(self.trees.get(id).cloned().unwrap_or_default())
    }

    /// 目的：该工作区外部根当前是否失联（同一快照内与记录同版本）。
    pub fn root_missing_of(&self, id: &str) -> bool {
        self.root_missing.get(id).copied().unwrap_or(false)
    }

    /// 目的：按外部根反查——路径文本或落点身份任一相同即命中（一根一工作区的复用键）。
    pub fn by_root(&self, root: &Path, locus: Option<&str>) -> Option<WorkspaceTop> {
        for top in self.records.values() {
            if top.root.as_deref() == Some(root) {
                return Some(top.clone());
            }
            if let (Some(want), Some(have)) = (locus, top.root_locus.as_deref())
                && want == have
            {
                return Some(top.clone());
            }
        }
        None
    }
}

/// 目的：从共享区（主副本）读出的一段正文 + **整份文件**的指纹：约定文档注入与变化判定都按它算。
/// 约束：`sha256` 覆盖整个文件（流式摘要，不受读取上限影响）——注入被截断了也照样判得出"盘上还是不是这一份"；
///   `bytes` 是实际拿到的内容（可能只是开头），`size` 是完整字节数，`truncated` = `bytes` 比 `size` 短；
///   文件不在时调用方拿到 `None`，不构造这个值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkSnip {
    /// 目的：读到的字节（按 UTF-8 解码由调用方负责——解不出就当二进制不注入）。
    pub bytes: Vec<u8>,
    /// 目的：文件完整大小（字节）。
    pub size: u64,
    /// 目的：是否只读到开头（`bytes.len() < size`）。
    pub truncated: bool,
    /// 目的：整份文件的 SHA-256 十六进制串（与 `Change.hash` 同算法，两路可对照）。
    pub sha256: String,
}
