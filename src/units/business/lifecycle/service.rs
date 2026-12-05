//! 目的：lifecycle 单元的方法族入口——`Lifecycle` 的门面（字段、构造）与两段的公共形状。
//! 管：`Lifecycle` 的字段与构造。
//! 不管：回档三模式（`rewind.rs`）、列表 / 打开 / 删除收尾（`history.rs`）。
//! 联动：runtime 经 `api` 调用本单元；`Turn` / `RebuildDeps` 都是方法形参，本单元不持第二份 `Turn`。

mod history;
mod rewind;

/// 目的：删除收尾对象与撤权回调定义在 `history.rs`，测试经 `api` 取（生产路径按返回值用，不按名字取）。
#[cfg(test)]
pub(crate) use history::{ReleaseByLease, SessionDelete};

use crate::kernel::ports::Log;

use crate::units::business::conversation::session::api::{guest_scope, subtree_of, tree_order};
use crate::units::business::residents::api::ResidentOps;
use crate::units::business::session_model::api::{HistoryView, SessionMeta};
use crate::units::business::tools::api::ToolExec;
use crate::units::business::turn_state::api::History;
use crate::units::business::turn_state::api::{Session, Turn};
use crate::units::business::vm::api::Vm;
use std::sync::Arc;

/// 目的：**会话历史生命周期的用例面**：回档三模式、历史列表与只读打开、删除的报账与收尾。
///  与 `Core` 分开：这里只读会话与工作区的既有真相，不推进协作链、不发事件——时机归 runtime。
///  组合根在 `Core::new` 里造一份，与 runtime 共享同一批入站面（Arc 克隆，不新建实现）。
pub struct Lifecycle {
    /// 会话历史直连面（**不持它的端口**，R12）：读 / 写 / 删会话都走它。
    history: Arc<dyn History + Send + Sync>,
    /// 版本库用例面（**不持它的端口**，R12）：留档、删除与恢复走它。
    versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync>,
    /// 工具执行面（**不持它的端口**，R12）：删除后按会话释放围栏授权走它。
    tools: Arc<dyn ToolExec + Send + Sync>,
    /// 虚拟机档用例面（**不持它的端口**，R12）：删除前停 guest 走它。
    vm: Arc<dyn Vm + Send + Sync>,
    /// 常驻服务的统一管理面（**不持它的端口**）：删除前回收常驻服务租约经它。
    residents: Arc<dyn ResidentOps + Send + Sync>,
    /// 工作区用例面（**不持它的端口**，R12）：删会话时撤它的会话树，没有树了回收工作区。
    workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
    /// 工作台策略表：**回档三模式只在版本化的会话里成立**——按会话声明里的策略 id 问它的能力位。
    bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
    log: Arc<dyn Log + Send + Sync>,
}

/// 目的：组合根交给 `Lifecycle` 的入站面集合——入站面已有八个，收成结构体让调用点按名给，不再靠位置。
/// 约束：只由 `Core` 构造；本单元不新建任何实现，全部 Arc 克隆自 runtime 的同一批入站面。
pub struct LifecycleDeps {
    pub history: Arc<dyn History + Send + Sync>,
    pub versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync>,
    pub tools: Arc<dyn ToolExec + Send + Sync>,
    pub vm: Arc<dyn Vm + Send + Sync>,
    pub residents: Arc<dyn ResidentOps + Send + Sync>,
    pub workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
    pub bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
    pub log: Arc<dyn Log + Send + Sync>,
}

impl Lifecycle {
    /// 目的：组合根专用——与 `Core` 共享同一批入站面，不新建任何实现。
    pub fn new(deps: LifecycleDeps) -> Lifecycle {
        Lifecycle {
            history: deps.history,
            versions: deps.versions,
            tools: deps.tools,
            vm: deps.vm,
            residents: deps.residents,
            workspace: deps.workspace,
            bench_policies: deps.bench_policies,
            log: deps.log,
        }
    }
}
