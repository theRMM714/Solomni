//! 目的：工作区单元的 service 门面——`WorkspaceService` 的字段与构造（工作区台账与工作台策略表）。
//! 管：`WorkspaceStore` 端口只在这里（R12），`WorkspaceService` 的构造与转发。
//! 不管：版本库用例（在 `versions` 单元）；落盘实现（detail）。
//! 联动：`api::Workspace` 的唯一实现在 facade.rs，`api::WorkspaceOps` 在 ops.rs；组合根注入 `FsWorkspace` 与策略表。

use crate::units::business::workspace::ports::WorkspaceStore;
use std::sync::Arc;

mod facade;
pub(crate) mod ops;
pub(crate) mod plain;
pub(crate) mod roots;

/// 目的：工作区单元——持目录台账端口，按工作区用例答话。
pub struct WorkspaceService {
    /// 目的：工作区记录与目录（机制在 detail）。
    dirs: Arc<dyn WorkspaceStore + Send + Sync>,
}

impl WorkspaceService {
    /// 目的：组合根专用构造。
    /// 约束：策略表不在字段里：建工作区时由调用方传（见 `api::Workspace::create` 的说明）。
    pub fn new(dirs: Arc<dyn WorkspaceStore + Send + Sync>) -> WorkspaceService {
        WorkspaceService { dirs }
    }
}
