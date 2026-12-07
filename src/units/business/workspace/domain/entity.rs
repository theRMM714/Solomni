//! 目的：工作区实体——一棵或多棵会话树共用的文件面（共享区 + 版本历史）的记录形状。
//! 管：`WorkspaceTop`（`workspace.yaml` 的唯一形状）：标识、名字、工作台策略、外部根与创建时刻。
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
