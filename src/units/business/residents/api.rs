//! 目的：常驻服务与核心级 MCP 连接的入站面——统一管理 API（协议中立：领域只认连接配置、操作与信任）。
//! 管：ResidentOps 与它的 DTO（服务 / 连接视图、操作、操作定义详情、批准状态、状态、回执、连接草稿）；未注入时的空实现 NoResidents。
//! 不管：适配器端口（在 `ports.rs`，不进 api）；具体协议；模块声明的解析（在 workspace）；信任记录的落盘（在 `ports.rs` / `detail/`）。
//! 联动：实现见 `service.rs`；由 `main.rs` 装配进 `presentation::faces::Faces`，呈现层只经 `ResidentOps` 调用。

use crate::kernel::ports::AskUser;
use serde::{Deserialize, Serialize};

/// 目的：一次服务操作的事实回执（ok = 成功；output 由适配器给出）。
#[derive(Debug)]
pub struct Receipt {
    pub ok: bool,
    pub output: String,
}

/// 目的：一个由常驻服务提供的操作（名字 + 说明 + 可选参数契约）。
/// 约束：`parameters` 是服务给的 **JSON Schema 原样**（MCP 的 `inputSchema`）；核心不解释、不校验它——
///   服务是参数的权威，核心只把它声明给模型（原生槽位原样发、信封通道渲染摘要）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub parameters: Option<serde_json::Value>,
}

/// 目的：一个操作连同它完整定义的摘要（落进信任文档、也用于差异展示）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationRecord {
    /// 目的：完整定义（name / description / parameters）规范化 JSON 的 SHA-256。
    pub digest: String,
    pub operation: Operation,
}

/// 目的：一个常驻服务的操作定义批准状态（状态摘要给管理面看，不携带定义正文）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalState {
    /// 还没有经用户确认过的基线（首次启动 / 启用后的待确认）。
    Unconfirmed,
    /// 有已批准基线，且当前发现与它一致（或服务未运行、无法比较）。
    Confirmed,
    /// 当前发现与已批准基线不同，等待用户决定（该候选未被拒绝过）。
    Pending,
    /// 当前发现与基线不同，且这个候选已被用户明确保留旧清单。
    KeptOld,
}

impl ApprovalState {
    /// 目的：给人看的批准状态名。
    pub fn label(&self) -> &'static str {
        match self {
            ApprovalState::Unconfirmed => "待确认（未建立基线）",
            ApprovalState::Confirmed => "已确认",
            ApprovalState::Pending => "待确认（发现变更）",
            ApprovalState::KeptOld => "已保留旧清单",
        }
    }

    /// 目的：稳定的机器可读码（Web 状态与测试按它判定）。
    pub fn code(&self) -> &'static str {
        match self {
            ApprovalState::Unconfirmed => "unconfirmed",
            ApprovalState::Confirmed => "confirmed",
            ApprovalState::Pending => "pending",
            ApprovalState::KeptOld => "kept_old",
        }
    }

    /// 目的：是否处于“用户还没做主”的状态（首次未确认或发现变更待确认）。
    pub fn pending(&self) -> bool {
        matches!(self, ApprovalState::Unconfirmed | ApprovalState::Pending)
    }
}

/// 目的：一个操作相对已批准基线的变化类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
    Unchanged,
}

impl ChangeKind {
    /// 目的：给人看的变化类别名。
    pub fn label(&self) -> &'static str {
        match self {
            ChangeKind::Added => "新增",
            ChangeKind::Removed => "删除",
            ChangeKind::Changed => "变更",
            ChangeKind::Unchanged => "未变",
        }
    }

    /// 目的：稳定的机器可读码（Web 与 CLI 的 JSON 按它判定）。
    pub fn code(&self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Removed => "removed",
            ChangeKind::Changed => "changed",
            ChangeKind::Unchanged => "unchanged",
        }
    }
}

/// 目的：一个操作在已批准基线与当前发现之间的差异（带前后完整定义）。
#[derive(Debug, Clone)]
pub struct OperationChange {
    pub name: String,
    pub kind: ChangeKind,
    /// 目的：说明文字是否变了（仅 Changed 时可能为真）。
    pub description_changed: bool,
    /// 目的：参数契约是否变了（仅 Changed 时可能为真）。
    pub parameters_changed: bool,
    pub before: Option<OperationRecord>,
    pub after: Option<OperationRecord>,
}

/// 目的：一个常驻服务此刻的状态。
#[allow(dead_code)]
// Failed 由启动失败的适配器构造，随真实适配器接入；当前只被契约测试驱动。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    /// 用户关掉了：不启动。
    Disabled,
    /// 已启用但未启动。
    Stopped,
    /// 已拉起、可调用。
    Ready,
    /// 启动 / 握手失败的如实原因。
    Failed(String),
}

impl ServiceState {
    /// 目的：给人看的状态名（失败带原因）。
    pub fn label(&self) -> String {
        match self {
            ServiceState::Disabled => "已禁用".to_string(),
            ServiceState::Stopped => "未启动".to_string(),
            ServiceState::Ready => "运行中".to_string(),
            ServiceState::Failed(why) => format!("失败：{}", why),
        }
    }
}

/// 目的：给呈现层与工具层看的服务视图（不携带任何协议细节）。
#[allow(dead_code)] // 部分字段只被呈现层或工具面读取，逐字段用途随注释。
#[derive(Debug, Clone)]
pub struct ServiceView {
    pub module: String,
    pub name: String,
    pub adapter: String,
    pub state: ServiceState,
    /// 目的：**暴露面**（模型工具面读它）：服务就绪且已有批准基线时是已批准的操作定义；
    ///   未就绪或无基线时是 module.yaml 的静态声明。适配器发现但未获批准的定义绝不在这里。
    pub operations: Vec<Operation>,
    /// 目的：不可用时的如实原因（未知适配器 / 缺声明等）；可用时为空串。
    pub reason: String,
    /// 目的：运行档——`fenced`（经模块作用域本机围栏）或 `full`（显式宿主权限）。
    pub run: String,
    /// 目的：操作定义的批准状态摘要。
    pub approval: ApprovalState,
    /// 目的：操作定义刷新 / 验证失败的如实原因（非 None = 该服务的调用已冻结）；正常时 None。
    pub refresh_problem: Option<String>,
}

/// 目的：一个常驻服务操作定义的完整按需视图（管理面查看完整定义 / 差异用；不进状态快照）。
#[derive(Debug, Clone)]
pub struct ServiceDetail {
    pub module: String,
    pub name: String,
    pub adapter: String,
    pub definition_changed: bool,
    pub state: ServiceState,
    pub reason: String,
    pub approval: ApprovalState,
    pub refresh_problem: Option<String>,
    /// 目的：已批准基线（空 = 未确认过，或用户明确保留的旧清单为空）。
    pub approved: Vec<OperationRecord>,
    /// 目的：当前发现（服务运行中才有；否则为空）。
    pub discovered: Vec<OperationRecord>,
    /// 目的：module.yaml 的静态声明操作。
    pub declared: Vec<Operation>,
    /// 目的：已批准基线 ↔ 当前发现的差异（服务未运行时为空）。
    pub changes: Vec<OperationChange>,
    /// 目的：当前发现的候选摘要（服务运行中才有）。
    pub candidate_digest: Option<String>,
    /// 目的：用户明确保留过旧清单的候选摘要（同一候选不再重复弹卡）。
    pub rejected: Vec<String>,
}

impl ServiceDetail {
    /// 目的：详情视图的 JSON 形态（管理面按需读取的线格式；不进状态快照）。
    /// 约束：完整定义、差异与前后摘要都给出；这是人看的接口，不能拿来当模型回执。
    pub fn to_json(&self) -> serde_json::Value {
        let changes: Vec<serde_json::Value> = self
            .changes
            .iter()
            .map(|c| {
                serde_json::json!({
                    "name": c.name,
                    "kind": c.kind.label(),
                    "kind_code": c.kind.code(),
                    "description_changed": c.description_changed,
                    "parameters_changed": c.parameters_changed,
                    "before": c.before,
                    "after": c.after,
                })
            })
            .collect();
        serde_json::json!({
            "module": self.module,
            "name": self.name,
            "adapter": self.adapter,
            "definition_changed": self.definition_changed,
            "state": self.state.label(),
            "reason": self.reason,
            "approval": self.approval.label(),
            "approval_code": self.approval.code(),
            "pending": self.approval.pending(),
            "refresh_problem": self.refresh_problem,
            "approved": self.approved,
            "discovered": self.discovered,
            "declared": self.declared,
            "changes": changes,
            "candidate_digest": self.candidate_digest,
            "rejected": self.rejected,
        })
    }
}

/// 目的：一条核心级 MCP 连接的保存入参（用户给的定义；`api_key` 留空 = 保留原密钥）。
#[derive(Debug, Clone, Default)]
pub struct ConnectionDraft {
    pub id: String,
    /// 目的：`stdio` / `http`。
    pub transport: String,
    pub url: String,
    pub command: String,
    /// 目的：`none` / `bearer` / `header`。
    pub auth: String,
    pub header: String,
    /// 目的：None = 新建缺省 60 秒，更新保留原值。
    pub timeout_secs: Option<u64>,
    /// 目的：None = 新建缺省启用，更新保留原值。
    pub enabled: Option<bool>,
    /// 目的：静态 API key；只进加密 vault，永不回显。
    pub api_key: String,
}

/// 目的：一条核心级 MCP 连接的状态 / 暴露面视图（给管理面与工具面看；永不携带密钥）。
#[derive(Debug, Clone)]
pub struct ConnectionView {
    pub id: String,
    /// 目的：当前定义相对运行中实例已变化（待用户显式重启应用）；外部定义变化不自动停/重启。
    pub definition_changed: bool,
    /// 目的：`stdio` / `http`。
    pub transport: String,
    /// 目的：展示用目标：http 为 url，stdio 为 command（不展示密钥）。
    pub target: String,
    pub enabled: bool,
    /// 目的：密钥是否已在 vault 里配置（值不回显）。
    pub key_configured: bool,
    /// 目的：鉴权方式（`none` / `bearer` / `header`）；配置回显用，不含密钥值。
    pub auth: String,
    /// 目的：自定义鉴权头名（auth=header 时）；不含密钥值。
    pub header: String,
    /// 目的：单次请求超时秒数。
    pub timeout_secs: u64,
    pub state: ServiceState,
    pub reason: String,
    /// 目的：暴露面：只有已批准基线里的操作才进入模型工具面；无基线时为空。
    pub operations: Vec<Operation>,
    pub approval: ApprovalState,
    pub refresh_problem: Option<String>,
}

impl ConnectionView {
    /// 目的：状态摘要的 JSON 形态（不含完整操作定义；完整详情节按需读取 `/api/mcp-connections/{id}`）。
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "definition_changed": self.definition_changed,
            "transport": self.transport,
            "target": self.target,
            "enabled": self.enabled,
            "key_configured": self.key_configured,
            "auth": self.auth,
            "header": self.header,
            "timeout_secs": self.timeout_secs,
            "state": self.state.label(),
            "reason": self.reason,
            "approval": self.approval.label(),
            "approval_code": self.approval.code(),
            "pending": self.approval.pending(),
            "refresh_problem": self.refresh_problem,
            "operations": self.operations.iter().map(|o| o.name.clone()).collect::<Vec<_>>(),
        })
    }
}

/// 目的：一条核心级 MCP 连接操作定义的完整按需视图（管理面查看完整定义 / 差异 / 批准状态用）。
#[derive(Debug, Clone)]
pub struct ConnectionDetail {
    pub id: String,
    /// 目的：当前定义相对运行中实例已变化（待显式重启）。
    pub definition_changed: bool,
    pub transport: String,
    pub target: String,
    pub enabled: bool,
    pub key_configured: bool,
    pub auth: String,
    pub header: String,
    pub timeout_secs: u64,
    pub state: ServiceState,
    pub reason: String,
    pub approval: ApprovalState,
    pub refresh_problem: Option<String>,
    /// 目的：已批准基线（空 = 未确认过）。
    pub approved: Vec<OperationRecord>,
    /// 目的：当前发现（连接运行中才有；否则为空）。
    pub discovered: Vec<OperationRecord>,
    /// 目的：已批准基线 ↔ 当前发现的差异（未运行时为空）。
    pub changes: Vec<OperationChange>,
    /// 目的：当前发现的候选摘要（运行中才有）。
    pub candidate_digest: Option<String>,
    /// 目的：用户明确保留过旧清单的候选摘要。
    pub rejected: Vec<String>,
}

impl ConnectionDetail {
    /// 目的：详情视图的 JSON 形态（人看的接口，不能拿来当模型回执）。
    pub fn to_json(&self) -> serde_json::Value {
        let changes: Vec<serde_json::Value> = self
            .changes
            .iter()
            .map(|c| {
                serde_json::json!({
                    "name": c.name,
                    "kind": c.kind.label(),
                    "kind_code": c.kind.code(),
                    "description_changed": c.description_changed,
                    "parameters_changed": c.parameters_changed,
                    "before": c.before,
                    "after": c.after,
                })
            })
            .collect();
        serde_json::json!({
            "id": self.id,
            "definition_changed": self.definition_changed,
            "transport": self.transport,
            "target": self.target,
            "enabled": self.enabled,
            "key_configured": self.key_configured,
            "auth": self.auth,
            "header": self.header,
            "timeout_secs": self.timeout_secs,
            "state": self.state.label(),
            "reason": self.reason,
            "approval": self.approval.label(),
            "approval_code": self.approval.code(),
            "pending": self.approval.pending(),
            "refresh_problem": self.refresh_problem,
            "approved": self.approved,
            "discovered": self.discovered,
            "changes": changes,
            "candidate_digest": self.candidate_digest,
            "rejected": self.rejected,
        })
    }
}

/// 目的：一次同快照读取的常驻服务 / MCP 连接定义视图（版本 / 错误 / 服务 / 连接同源）。
#[derive(Debug, Clone)]
pub struct ResidentsStateView {
    pub version: u64,
    pub error: Option<String>,
    pub services: Vec<ServiceView>,
    pub connections: Vec<ConnectionView>,
}

/// 目的：常驻服务的**唯一管理 API**——整个项目只从这里调用。
/// 参数：module + name 定位声明；start 的 lease 是本次实例的会话租约（空 = 无会话，进程级）。
/// 返回：start 给出发现到的操作；call 给出事实回执；其余给出成没成 / 视图 / 详情。
/// 约束：协议语义全在适配器；本 API 只表达「服务、操作、状态、租约、批准」，不出现任何协议词。
pub trait ResidentOps: Send + Sync {
    /// 目的：常驻服务信任 / MCP 连接登记定义快照版本（写动作 expected_version 基准；独立于模块与登记处版本）。
    fn residents_version(&self) -> u64 {
        0
    }
    /// 目的：定义快照稳定窗口后的错误态（不含密钥）。
    fn residents_error(&self) -> Option<String> {
        None
    }
    /// 目的：一次取得同一不可变定义快照的版本 / 错误 / 服务 / 连接；默认实现兼容测试替身。
    fn residents_state(&self) -> Result<ResidentsStateView, String> {
        Ok(ResidentsStateView {
            version: self.residents_version(),
            error: self.residents_error(),
            services: self.services()?,
            connections: self.connections()?,
        })
    }
    /// 目的：复用调用方已取得的 vault 状态视图构建连接视图，避免同一请求重复读盘/校验摘要；默认实现兼容测试替身。
    fn residents_state_with_vault(
        &self,
        _vault: &crate::units::business::catalog::secrets::api::VaultStateView,
    ) -> Result<ResidentsStateView, String> {
        self.residents_state()
    }
    fn services(&self) -> Result<Vec<ServiceView>, String>;
    fn start(&self, module: &str, name: &str, lease: &str) -> Result<Vec<Operation>, String>;
    fn stop(&self, module: &str, name: &str) -> Result<(), String>;
    /// 目的：按有效启停把应开的服务都拉起（产品启动时调一次）；返回如实的结果行；默认空实现。
    /// 约束：开机自动拉起绝不建立或更新操作基线——发现结果与基线不一致时保持待确认。
    fn start_enabled(&self) -> Vec<String> {
        Vec::new()
    }
    /// 目的：调用一个服务操作；`ask` = 发起方（会话内工具层）的提问端口，用于待确认候选的差异卡。
    /// 约束：待确认 / 未批准 / 刷新验证失败一律拒绝；`ask` 为 None（管理面 / CLI）时不做裁决、只如实拒绝。
    fn call(
        &self,
        module: &str,
        name: &str,
        op: &str,
        args: &serde_json::Value,
        ask: Option<&dyn AskUser>,
    ) -> Result<Receipt, String>;
    fn reap(&self, lease: &str) -> Result<(), String>;
    /// 目的：按需读取一个服务的完整操作定义 / 差异 / 批准状态（管理面用；不进状态快照）。
    fn service_detail(&self, module: &str, name: &str) -> Result<ServiceDetail, String>;
    /// 目的：用户显式确认当前发现的操作定义，写入基线并落盘；返回更新后的详情。
    /// 错误：服务未运行、刷新验证失败、发现含重复操作名或落盘失败。
    fn approve_operations(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
    ) -> Result<ServiceDetail, String>;
    /// 目的：用户显式保留旧清单：把当前候选摘要记为已拒绝并落盘（同一候选不再重复弹卡）；返回更新后的详情。
    /// 错误：服务未运行、刷新验证失败或落盘失败。
    fn keep_old_operations(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
    ) -> Result<ServiceDetail, String>;
    /// 目的：撤销模块信任前权威预检常驻服务定义并返回最新版本；失败则不进入模块撤销。
    fn prepare_module_cleanup(&self) -> Result<u64, String> {
        Ok(self.residents_version())
    }
    /// 目的：清掉一个模块的全部服务信任记录（撤销模块信任时调用；幂等）。
    fn forget_module(&self, expected_version: u64, module: &str) -> Result<(), String> {
        let _ = (expected_version, module);
        Ok(())
    }

    // ---- 核心级 MCP 连接（配置登记、密钥边界、生命周期与操作信任基线复用常驻服务） ----
    /// 目的：连接清单与状态摘要（不含密钥与完整操作定义）。
    fn connections(&self) -> Result<Vec<ConnectionView>, String> {
        Ok(Vec::new())
    }
    /// 目的：新建 / 更新一条连接；`api_key` 留空 = 保留原密钥，更新不会静默清掉。
    fn upsert_connection(
        &self,
        _expected_version: u64,
        _draft: ConnectionDraft,
    ) -> Result<(), String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：删除一条连接；被 agent 引用时拒绝；删除成功后清掉 vault 密钥。
    fn remove_connection(&self, _expected_version: u64, _id: &str) -> Result<bool, String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：落盘启用 / 停用；停用会立即停止正在运行的实例。
    fn set_connection_enabled(
        &self,
        _expected_version: u64,
        _id: &str,
        _enabled: bool,
    ) -> Result<(), String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：拉起连接并发现工具（不建立基线）；已运行则返回当前发现。
    fn connection_start(&self, _id: &str, _lease: &str) -> Result<Vec<Operation>, String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：停止连接实例（配置保留）。
    fn connection_stop(&self, _id: &str) -> Result<(), String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：调用连接的一个工具；操作信任、刷新与统一裁决通道与常驻服务同一条判据。
    fn connection_call(
        &self,
        _id: &str,
        _tool: &str,
        _args: &serde_json::Value,
        _ask: Option<&dyn AskUser>,
    ) -> Result<Receipt, String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：按需读取一条连接的完整操作定义 / 差异 / 批准状态。
    fn connection_detail(&self, _id: &str) -> Result<ConnectionDetail, String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：用户显式确认当前发现的连接操作定义，写入基线并落盘。
    fn connection_approve_operations(
        &self,
        _expected_version: u64,
        _id: &str,
    ) -> Result<ConnectionDetail, String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：用户显式保留旧清单：把当前候选摘要记为已拒绝并落盘。
    fn connection_keep_old_operations(
        &self,
        _expected_version: u64,
        _id: &str,
    ) -> Result<ConnectionDetail, String> {
        Err("未配置 MCP 连接登记处".to_string())
    }
    /// 目的：清掉一条连接的全部信任记录（删除连接时调用；幂等）。
    #[allow(dead_code)]
    fn forget_connection(&self, _expected_version: u64, _id: &str) -> Result<(), String> {
        Ok(())
    }
}

/// 目的：没有配置任何常驻服务时的空实现（组合根总是注入真实实现，它供测试装配与未注入兜底）。
#[allow(dead_code)] // 生产路径总注入真实实现；空实现只被测试装配使用。
pub struct NoResidents;

impl ResidentOps for NoResidents {
    fn services(&self) -> Result<Vec<ServiceView>, String> {
        Ok(Vec::new())
    }
    fn start(&self, module: &str, name: &str, _lease: &str) -> Result<Vec<Operation>, String> {
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn stop(&self, _module: &str, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn call(
        &self,
        module: &str,
        name: &str,
        _op: &str,
        _args: &serde_json::Value,
        _ask: Option<&dyn AskUser>,
    ) -> Result<Receipt, String> {
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn reap(&self, _lease: &str) -> Result<(), String> {
        Ok(())
    }
    fn service_detail(&self, module: &str, name: &str) -> Result<ServiceDetail, String> {
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn approve_operations(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
    ) -> Result<ServiceDetail, String> {
        let _ = expected_version;
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn keep_old_operations(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
    ) -> Result<ServiceDetail, String> {
        let _ = expected_version;
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn forget_module(&self, _expected_version: u64, _module: &str) -> Result<(), String> {
        Ok(())
    }
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("residents 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
