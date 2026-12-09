//! 目的：工作区实体——一棵或多棵会话树共用的文件面（共享区 + 版本历史）的记录形状。
//! 管：`WorkspaceTop`（`workspace.yaml` 的唯一形状）：标识、名字、工作台策略、外部根与创建时刻；
//!   以及 `WorkSnip`（共享区一次读取的结果形状：正文 + 完整大小 + 是否截断）。
//! 不管：目录怎么拼（`topology`）；策略语义与铺局（`workbench`）；落盘（`detail/`）。
//! 联动：适配层读写 `workspace.yaml`；`service` 与呈现层只经 `WorkspaceTop` 认识一个工作区。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 目的：一个工作区——会话树挂在它下面，共享区与版本历史属于它，不随某一棵树的删除而消失。
/// 约束：`id` 是内部存储键（目录名），也是会话 meta 里引用它的键，建好不再改、不给人看；
///   `name` 是给人看的显示名，可改、允许重名（重名靠 `id` 区分）；`policy` 决定围栏要求与是否版本化，
///   同一工作区的所有会话共用它（会话不自选策略，改策略只能删掉工作区重建）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTop {
    /// 目的：工作区标识（= `data/workspaces/` 下的目录名；建好不再改；会话按它引用，改名不牵动引用）。
    pub id: String,
    /// 目的：给人看的显示名（外部根默认取根目录名，产品内由用户给；可重命名、允许重名）。
    pub name: String,
    /// 目的：工作台策略 id（`workbench` 登记表里的键）：铺局形状、围栏要求与共享区可写性都由它决定。
    pub policy: String,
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
    /// 目的：整份文件的 SHA-256 十六进制串（与读事实 `ReadFact.blob` 同算法，两路可对照）。
    pub sha256: String,
}
