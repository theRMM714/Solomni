//! 目的：工作区的**出站端口**——工作区台账（`workspace.yaml`）与它目录内的布局（机制在适配层）。
//! 管：`WorkspaceStore`（工作区记录的读写与清点、目录骨架、会话树的铺设 / 撤销、寻址根、文件清单与用量）。
//! 不管：路径拼接与越界判定的纯规则（在 `workbench` 的 `bench.rs`）；版本化落盘（在 `versions` 单元）；
//!   策略语义（在 `workbench`：适配层只被告知这一局要不要版本库）。
//! 联动：本端口只由 `service.rs` 持有（R12）；实现见 `detail/fs_workspace.rs`。

use crate::units::business::workbench::api::{WorkFiles, WorkRoots, WorkUsage};
use crate::units::business::workspace::domain::entity::{
    WorkSnip, WorkspaceSnapshot, WorkspaceTop,
};
use std::path::PathBuf;
use std::sync::Arc;

/// 目的：工作区**台账与目录**端口——一个工作区的记录、共享区、版本库与挂在它下面的会话树。
/// 约束：本单元只说"哪个工作区、哪棵树、哪些 agent"，不碰路径拼接细节；**只有 `service.rs` 持有它**（R12）。
///   共享区与版本库属于工作区（建工作区时铺、删工作区时清），会话树只铺自己的 `trees/<树>/`。
pub trait WorkspaceStore {
    /// 目的：布局是否落在真实文件系统上；内存替身不承载 work 实例。
    fn persistent(&self) -> bool {
        false
    }
    /// 目的：清点全部工作区（按标识稳定排序；坏记录如实报错）。
    fn list(&self) -> Result<Vec<WorkspaceTop>, String>;
    /// 目的：版本化共享不可变快照（记录 / 树名目录索引 / 根失联 / 损坏记录与版本）；读侧复用，扫描由实现合并。
    fn snapshot(&self) -> Result<Arc<WorkspaceSnapshot>, String>;
    /// 目的：读一个工作区的记录。
    /// 错误：不存在时如实报错（调用方据此区分"新建"与"加入已有"）。
    fn read(&self, workspace: &str) -> Result<WorkspaceTop, String>;
    /// 目的：这个工作区的记录在不在（建 / 加入时判重名用；不解析内容）。
    fn exists(&self, workspace: &str) -> bool;
    /// 目的：写一个工作区的记录（建工作区与将来的改名都走它）。
    fn write(&self, top: &WorkspaceTop) -> Result<(), String>;
    /// 目的：铺工作区骨架——目录、产品内 `work/`（绑了外部根时不建）、`trees/` 与版本库 `.work`。
    /// 约束：`store` 由本工作区的工作台策略给出，适配层不得自己猜这一局要不要版本库。
    fn prepare(&self, top: &WorkspaceTop, store: bool) -> Result<(), String>;
    /// 目的：删掉一个工作区的整个目录（调用方已确认它上面没有会话树）。
    /// 约束：绝不删除外部根（那是用户的目录）。
    fn remove(&self, workspace: &str) -> Result<(), String>;
    /// 目的：工作区下已有的会话树名（`trees/` 下的目录名，稳定排序）。
    fn trees(&self, workspace: &str) -> Result<Vec<String>, String>;
    /// 目的：铺一棵会话树：`trees/<树>/` 与每个 agent 的私有沙箱目录。
    /// 约束：共享区、版本库与过滤规则属于工作区，这里不重复建。
    fn ensure_tree(&self, top: &WorkspaceTop, tree: &str, agents: &[String]) -> Result<(), String>;
    /// 目的：撤掉一棵会话树的全部树级落点：`trees/<树>/`、`.works/<树>/` 与会话锚点 `.anchors/<树>.json`。
    /// 约束：用于删除会话根或回滚未完成的铺树；共享区、主 work 与工作区记录绝不在这里删。
    fn discard_tree(&self, top: &WorkspaceTop, tree: &str, agents: &[String])
    -> Result<(), String>;
    /// 目的：这棵树的寻址根（共享区 / 树根 / 各 agent 私沙 / 版本库）：布局机制在适配层。
    fn tree_roots(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkRoots, String>;
    /// 目的：列出这棵树可引用的文件（共享区与各 agent 沙箱；相对路径、/ 分隔、排序稳定）。
    fn tree_files(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkFiles, String>;
    /// 目的：统计这棵树的用量（共享区 + 各 agent 沙箱的文件数与总字节）：删除前如实交代用。
    fn tree_usage(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkUsage, String>;
    /// 目的：界面投喂：把文件写进共享区（文件名由调用方净化）。
    #[allow(dead_code)]
    fn write_work(&self, top: &WorkspaceTop, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// 目的：把磁盘上的文件流式写进共享区（上传完成；不整份读进内存）。
    fn write_work_from(
        &self,
        top: &WorkspaceTop,
        name: &str,
        source: &std::path::Path,
    ) -> Result<(), String>;
    /// 目的：共享区下是否已有同名文件（上传同名冲突判定）。
    fn work_has(&self, top: &WorkspaceTop, name: &str) -> bool;
    /// 目的：读共享区（主副本）里一个斜杠相对路径的正文，最多 `cap` 字节（约定文档注入用它）。
    /// 约束：只读普通文件；不在或不是普通文件 = `Ok(None)`；路径写法不合法或读不动 = `Err`。
    fn read_work(
        &self,
        top: &WorkspaceTop,
        rel: &str,
        cap: u64,
    ) -> Result<Option<WorkSnip>, String>;
    /// 目的：拿住该工作区共享区的**跨会话写闸**；`None` = 产品内共享区（已有按工作区 / 版本库的锁）。
    /// 约束：同一工作区的多棵树共用同一把锁；guard 要活到这次操作结束。
    #[allow(dead_code)]
    fn shared_lock_path(&self, top: &WorkspaceTop) -> Result<Option<PathBuf>, String>;
    /// 目的：外部根是否失联（记录还在，但目录被移走 / 删除 / 不再是目录）：清单据此标记失联态。
    /// 约束：产品内共享区与记录不存在都回 false（后者是会话级的 workspace_missing，另一回事）。
    #[allow(dead_code)]
    fn root_missing(&self, workspace: &str) -> bool;
    /// 目的：共享区的本机落点路径（外部根 = 根本身且要判存在；产品内 = `<工作区>/work`）。
    /// 约束：外部根被移走 / 删除时如实报错（与共享区操作同一判据）；调用方拿它寻址（如「在文件夹显示」）。
    fn shared_root(&self, top: &WorkspaceTop) -> Result<PathBuf, String>;
}
