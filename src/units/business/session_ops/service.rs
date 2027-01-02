//! 目的：会话用例的方法族入口——`SessionOpsService` 的门面（字段、构造）与跨子模块共用的形状与判据。
//! 管：`SessionOpsService` 的字段与构造、建工作的两段结果、改配的准备结果、模块声明的能力表、运行包重建判据。
//! 不管：报告与档位（`report.rs`）、配置读写（`config.rs`）、调用参数（`model.rs`）、宿主工具路径（`host.rs`）、视图（`views.rs`）、建工作与 guest 启动（`create.rs`）、启用（`activation.rs`）、guest 任务本身（`guest_job.rs`）。
//! 联动：runtime 与呈现层经这里的方法名调用；各子模块 impl 同一个 `SessionOpsService`。
//!   `Turn` / `Registry` / `HostProbe` 都是方法形参、不是字段：本单元不持第二份 `Turn`。

mod activation;
mod anchor;
mod config;
mod create;
pub(crate) mod guest_job;
mod host;
mod model;
mod place;
mod report;
mod views;
mod work_ops;

pub(crate) use work_ops::WorkOpsService;

use crate::kernel::ports::{HostProbe, Log};
use crate::units::business::catalog::modules::api::{Module, Modules};
use crate::units::business::catalog::packages::api as pkgs;
use crate::units::business::catalog::packages::api::Packages;
use crate::units::business::catalog::registry::api::Registry;

use crate::units::business::llm::api::Channel;
use crate::units::business::provision::api::Provision;
use crate::units::business::sandbox::api::Executor;
use crate::units::business::session_model::api::{
    HistorySnapshot, HistoryView, RunState, ServiceSpec, SessionMeta,
};
use crate::units::business::session_ops::api::{
    ConfigAgent, ContinueView, EditGuest, FilesAgentRootView, FilesAgentView, FilesRootsView,
    FilesView, GuestBoot, PermissionSharedView, PermissionView, PreparedActivation,
    ReadyActivation, RuntimeDiagnosis, RuntimeReport, SandboxChoice, SandboxChoices, SessionConfig,
    SessionEdit, SessionListRow, SessionListView, SessionOpened, SessionSpec, SessionTreeRow,
    SessionTreeView, SessionView, ThinkingView, WorkspaceView,
};
use crate::units::business::session_ops::domain::{session_started, validate_work_name};
use crate::units::business::transcript::api::{OptionView, SessionEvent};
use crate::units::business::turn_state::api::History;
use crate::units::business::turn_state::api::{Session, Turn};
use crate::units::business::vm::api::Vm;
use crate::units::business::workspace::api::Workspace;
use crate::units::pure::registry_model::api::AgentMeta;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// 目的：联网档的策略前置条件——所选执行环境没有「出站网络」能力时，不允许联网档。
/// 约束：只拒绝 `Online`；断网档永远放行。调用方在落盘 / 建工作区 / 起 guest 之前调用。
pub(crate) fn ensure_online_allowed(
    policies: &crate::units::business::sandbox::api::SandboxPolicies,
    decl: &crate::units::business::sandbox::api::SandboxDecl,
    profile: crate::units::pure::permission::api::ProfileId,
) -> Result<(), String> {
    if profile == crate::units::pure::permission::api::ProfileId::Online {
        let supports = policies
            .of(&decl.policy)
            .map(|p| {
                crate::units::business::sandbox::api::has(
                    &p.decl().capabilities,
                    crate::units::business::sandbox::api::PolicyCapability::NetPublic,
                )
            })
            .unwrap_or(false);
        if !supports {
            return Err(format!(
                "这个执行环境（{}）不支持出站网络：请改选断网档位，或换一个执行环境。",
                decl.policy
            ));
        }
    }
    Ok(())
}

/// 目的：**工作与会话配置的用例面**：建工作 / 改配 / 视图 / 报告 / guest 起停都经它。
///  与 `Core` 分开：这里只管"一场工作怎么被建立、改配、看、报"，
///  不看命令队列、不看协作链推进、不看回档——那些留在 runtime（`usecase`）。
///  组合根在 `Core::new` 里造一份，与 runtime 共享同一批入站面。
pub struct SessionOpsService {
    /// 产品根：虚拟根这类"装在项目内"的东西按它解析成绝对路径（`vmstore::api::resolve_guest`）。
    root: PathBuf,
    /// 会话历史直连面（**不持它的端口**，R12）：造/读/写/删会话都走它。
    history: Arc<dyn History + Send + Sync>,
    /// 工作区用例面（**不持它的端口**，R12）：目录布局、沙箱寻址与文件寻址走它。
    workspace: Arc<dyn Workspace + Send + Sync>,
    /// 版本库用例面（**不持它的端口**，R12）：提交、推送、拉取、状态、差异、采纳、恢复与版本视图走它。
    versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync>,
    /// 虚拟机档用例面（**不持它的端口**，R12）：guest 生命周期与就绪检测走它。
    vm: Arc<dyn Vm + Send + Sync>,
    /// 执行环境策略注册表（**值不是端口**）：声明解析成事实、就绪判定与选型派生都经它。
    policies: crate::units::business::sandbox::api::SandboxPolicies,
    /// 工作台策略表（**值不是端口**）：视图里的能力位按会话声明的策略 id 查它。
    bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
    /// 运行包能力（**不持它的端口**，R12）：包库、选型诊断与计划走它。
    packages: Arc<dyn Packages + Send + Sync>,
    /// 依赖补齐面（**不持它的端口**，R12）：虚拟根清单与装没装齐从它读。
    provision: Arc<dyn Provision + Send + Sync>,
    /// 目的：模块子业务（**不持它的端口**，R12）——模块清单事实的唯一上游。
    modules: Arc<dyn Modules + Send + Sync>,
    /// 工具执行面（**不持它的端口**，R12）：跑外部/内置工具、释放围栏授权都走它。
    tools: Arc<dyn Executor + Send + Sync>,
    /// agent 实例名的保留名：布局所有者归还、运行时装配期合成。
    reserved_agents: Vec<String>,
    log: Arc<dyn Log + Send + Sync>,
    /// 目的：已知上传会话所在的暂存目录（upload_id → `.uploads`）；盘上的 meta + part 是持久事实。
    uploads: std::sync::Mutex<BTreeMap<String, PathBuf>>,
    /// 目的：工作台 IO 面的可克隆实现：锚点、受控 work CLI 与只读版本查询在调用线程执行。
    works: Arc<WorkOpsService>,
}

impl SessionOpsService {
    /// 组合根专用：与 `Core` 共享同一批入站面（不新建任何实现）。
    // 组合根注入的构造函数：参数天然多，收口成参数对象只是把参数挪个地方、并让装配更难读。
    // 这是有意的设计取舍（见 rules/testing/quality-isolation.md 的 allow 清单），不是没修。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        root: PathBuf,
        history: Arc<dyn History + Send + Sync>,
        workspace: Arc<dyn Workspace + Send + Sync>,
        versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync>,
        vm: Arc<dyn Vm + Send + Sync>,
        policies: crate::units::business::sandbox::api::SandboxPolicies,
        bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
        packages: Arc<dyn Packages + Send + Sync>,
        provision: Arc<dyn Provision + Send + Sync>,
        modules: Arc<dyn Modules + Send + Sync>,
        tools: Arc<dyn Executor + Send + Sync>,
        reserved_agents: Vec<String>,
        log: Arc<dyn Log + Send + Sync>,
    ) -> SessionOpsService {
        let works = Arc::new(WorkOpsService::new(
            Arc::clone(&history),
            Arc::clone(&workspace),
            Arc::clone(&versions),
            Arc::clone(&bench_policies),
            Arc::clone(&log),
        ));
        SessionOpsService {
            root,
            history,
            workspace,
            versions,
            vm,
            policies,
            bench_policies,
            packages,
            provision,
            modules,
            tools,
            reserved_agents,
            log,
            uploads: std::sync::Mutex::new(BTreeMap::new()),
            works,
        }
    }
}

impl SessionOpsService {
    /// 目的：生成收尾锚点与只读工作台面的可克隆句柄（调用线程直接用，不占核心队列）。
    pub(crate) fn anchor_ops(
        &self,
    ) -> Arc<dyn crate::units::business::session_ops::api::AnchorOps> {
        self.works.clone()
    }

    /// 目的：受控 work CLI 与只读工作台面的可克隆句柄（调用线程直接用，不占核心队列）。
    pub(crate) fn work_ops(&self) -> Arc<dyn crate::units::business::session_ops::api::WorkOps> {
        self.works.clone()
    }
}

/// 目的：一次创建的准备结果——"已经建完"或"待提交"（后者等调用方线程把 guest 起起来）。
pub(crate) enum PreparedSession {
    /// 目的：待提交——核心已占名并备好工作区与计划，慢的那一段由调用方跑；装箱避免枚举被最大变体撑大。
    Pending(Box<PendingSession>),
}

/// 目的：一次创建的"待提交"准备结果。
pub(crate) struct PendingSession {
    meta: Box<SessionMeta>,
    metas: Vec<AgentMeta>,
    name: String,
    agent_names: Vec<String>,
    sandboxes: crate::units::business::workbench::api::Benches,
    /// 每个 agent 已解析好的通道（提交段直接装配，不再可能因"没模型"失败）。
    channels: BTreeMap<String, Channel>,
    /// 失败时要撤掉的会话树（只对顶层会话给：子会话与父共用一棵树与一个工作区）。
    /// 撤的顺序是"树目录 → 本次新建的空工作区"，由 create 模块的 Discard 自己保证。
    discard: Option<place::Discard>,
}

/// 目的：一次改配的准备结果——新的 meta 与要同步的子树（落盘用）。
/// 约束：围栏授权是按次的（调用结束即撤），改配不再按旧配置撤权，所以这里不留旧值。
pub(crate) struct PreparedEdit {
    pub(crate) sid: String,
    pub(crate) new_meta: SessionMeta,
    pub(crate) new_children: Vec<SessionMeta>,
}
/// 目的：模块声明的能力（模块 id → 能力名，升序；去重）——报告 metadata。
fn declared(modules: &[Module]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in modules {
        if m.manifest.runtimes.is_empty() {
            continue;
        }
        let mut caps = m.manifest.runtimes.clone();
        caps.sort();
        caps.dedup();
        out.insert(m.manifest.id.clone(), caps);
    }
    out
}

/// 目的：新子会话要不要为运行包重建共享 guest——只有活 guest 且它缺其中某个包时才要。
pub(crate) fn needs_guest_packages_rebuild(
    active: bool,
    want: &[String],
    have: Option<&[String]>,
) -> bool {
    if !active {
        return false;
    }
    match have {
        Some(have) => want.iter().any(|p| !have.contains(p)),
        None => !want.is_empty(),
    }
}

/// 目的：guest 装配只认"agent → 模块集合"与环境；模型 / 权限变化不该触发重建。
fn agent_modules(meta: &SessionMeta) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for a in &meta.agents {
        let mut modules = a.modules.clone();
        modules.sort();
        modules.dedup();
        out.insert(a.name.clone(), modules);
    }
    out
}

/// 目的：这次改配要不要重建共享 guest——模块集合或 TargetSpec（档位 / 虚拟根 / 定版）变了才要。
/// 网络按会话 `AccessPlan` 每次下发，不进入重建判定。
fn guest_assembly_changed(old: &SessionMeta, new: &SessionMeta) -> bool {
    old.sandbox.policy != new.sandbox.policy
        || old.facts.guest != new.facts.guest
        || old.sandbox.pins != new.sandbox.pins
        || agent_modules(old) != agent_modules(new)
}

/// 目的：在共享快照里沿 `meta.parent` 定位工作根；缺记录或父子成环 = None。
pub(super) fn snapshot_work_root(snapshot: &HistorySnapshot, sid: &str) -> Option<String> {
    let mut cur = snapshot.meta(sid)?;
    let mut guard = 0usize;
    while let Some(parent) = cur.parent.as_deref() {
        guard += 1;
        if guard > 64 {
            return None;
        }
        cur = snapshot.meta(parent)?;
    }
    Some(cur.name.clone())
}

/// 目的：在共享快照里枚举以 `root` 为根的子树（含根），父子关系只认 `meta.parent`。
pub(super) fn snapshot_subtree(snapshot: &HistorySnapshot, root: &str) -> Vec<String> {
    let mut out = vec![root.to_string()];
    let mut i = 0;
    while i < out.len() {
        let cur = out[i].clone();
        for record in snapshot.records.values() {
            if record.meta.parent.as_deref() == Some(cur.as_str())
                && !out.iter().any(|x| x == &record.meta.name)
            {
                out.push(record.meta.name.clone());
            }
        }
        i += 1;
    }
    out
}

/// 目的：在共享快照里按父链合成会话的生效权限（不再经 `turn.permissions_for` 逐个重读父 meta）。
pub(super) fn snapshot_permissions(
    snapshot: &HistorySnapshot,
    meta: &SessionMeta,
) -> Result<crate::units::pure::permission::api::PermissionSet, String> {
    let mut chain = vec![meta.clone()];
    let mut cur = meta.clone();
    let mut guard = 0usize;
    while let Some(parent) = cur.parent.clone() {
        guard += 1;
        if guard > 64 {
            return Err(format!("会话父子关系成环：{}", meta.name));
        }
        let pm = snapshot
            .meta(&parent)
            .ok_or_else(|| format!("无此会话：{}", parent))?;
        chain.push(pm.clone());
        cur = pm.clone();
    }
    chain.reverse();
    crate::units::business::session_model::api::permissions(
        &chain,
        &crate::units::pure::permission::api::PermissionDefaults::default(),
    )
}
