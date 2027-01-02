//! 目的：registry 子业务的入站面——其它单元、runtime 与呈现层只准用这里。
//! 管：DTO 重导出（供应商 / 模型 / agent / 设置）与 Registry / RegistryOps 入站面（视图 / 只读事实 / 写三类方法）。
//! 不管：四份 yaml 的内存形态与写路径（在 domain 与 service.rs）；持久化机制（在 ports / detail）。
//! 联动：runtime 只持 Box<dyn Registry>；实现见 service.rs；消费方是 runtime 与呈现层。

pub use crate::units::business::catalog::registry::domain::picks::unique_instance_name;
pub use crate::units::business::catalog::registry::domain::providers::{
    AppSettings, LimitSettings, Settings, validate_context_list,
};
pub use crate::units::pure::registry_model::api::{
    AgentDraft, AgentToolView, AgentView, ModelDraft, ModelView, ProviderView, ToolMode,
};

#[allow(unused_imports)]
pub use crate::units::business::catalog::registry::service::{save_agent, save_model};

use crate::units::business::catalog::modules::api::Roster;
use crate::units::business::llm::api::{Channel, ProbeOutcome, ShapeReport};

/// 目的：登记处领域状态——同一份快照版本下的供应商 / 模型 / 核心默认 / agent / 设置与错误态。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RegistryStateView {
    pub version: u64,
    pub providers: Vec<ProviderView>,
    pub models: Vec<ModelView>,
    pub core: Option<String>,
    pub agents: Vec<AgentView>,
    pub settings: AppSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 目的：登记处的**队列面**：呈现层经 `Handle`（核心自己的线程 + 命令队列）调它。
///    与 `Registry`（入站面）的分工是**有意的不对称**，不是重复：
///    - `Registry` 的写方法取 `&mut self`——只有那样"单写者"才是**编译期事实**（R4/R5）；
///    - 本 trait 全取 `&self`——呈现层持有的是可克隆的句柄（多连接共用），队列独占在**线程那一侧**，
///      不是靠类型系统在调用点表达。
///      两者因此**不能收成一个 trait**（接收者不同）；收口判据见 rules/architecture/boundaries.md 的 R12。
pub trait RegistryOps: Send + Sync {
    fn providers(&self) -> Result<Vec<ProviderView>, String>;
    fn upsert_provider(
        &self,
        expected_version: u64,
        id: &str,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), String>;
    fn remove_provider(&self, expected_version: u64, id: &str) -> Result<bool, String>;
    fn models(&self) -> Result<Vec<ModelView>, String>;
    fn core_model(&self) -> Result<Option<String>, String>;
    fn upsert_model(&self, expected_version: u64, draft: ModelDraft) -> Result<(), String>;
    fn remove_model(&self, expected_version: u64, id: &str) -> Result<bool, String>;
    fn set_core_model(&self, expected_version: u64, id: &str) -> Result<bool, String>;
    fn agents(&self) -> Result<Vec<AgentView>, String>;
    /// 用户 agent 可自由组合的系统工具目录（命令声明中的 `agent: true`）。
    fn agent_tools(&self) -> Result<Vec<AgentToolView>, String>;
    /// 点名：按名字取 agent 视图；**不猜、不代选**——名字不在登记处就如实报错。
    fn pick_agents(&self, names: &[String]) -> Result<Vec<AgentView>, String>;
    #[allow(clippy::too_many_arguments)]
    fn upsert_agent(
        &self,
        expected_version: u64,
        name: &str,
        modules: &[String],
        model: &str,
        note: &str,
        chara: &str,
        tools: &[String],
    ) -> Result<(), String>;
    /// 目的：带 MCP 连接成员的 agent 保存（连接可选清单由核心从 `residents::connections()` 取）。
    ///   默认实现保留旧行为：连接为空委托 `upsert_agent`，非空如实报不支持（测试替身不必实现连接）。
    #[allow(clippy::too_many_arguments)]
    fn upsert_agent_with_connections(
        &self,
        expected_version: u64,
        name: &str,
        modules: &[String],
        connections: &[String],
        model: &str,
        note: &str,
        chara: &str,
        tools: &[String],
    ) -> Result<(), String> {
        if connections.is_empty() {
            self.upsert_agent(expected_version, name, modules, model, note, chara, tools)
        } else {
            Err("此登记处实现不支持 MCP 连接成员".to_string())
        }
    }
    fn remove_agent(&self, expected_version: u64, name: &str) -> Result<bool, String>;
    fn settings(&self) -> Result<AppSettings, String>;
    fn set_settings(&self, expected_version: u64, app: AppSettings) -> Result<(), String>;
    fn discover_models(&self, provider_id: &str) -> Result<Vec<String>, String>;
    /// 实测一条通道支不支持原生工具调用（要真实网络；三种结论都如实回报，
    /// 只把**确定**的结论写回登记处 —— 这条规则在单元里，不在呈现层）。
    fn probe_model_tools(&self, expected_version: u64, id: &str) -> Result<ProbeOutcome, String>;
    /// 实测这条通道的发送形状（要真实网络；**不改登记处**）：逐项报供应商收了没有，第二判据按形状的判据组给
    /// （回放历史类看有没有读懂、声明类看拿不拿得到结构化调用、配对类只报收不收）。
    fn probe_request_shape(&self, id: &str) -> Result<ShapeReport, String>;
    /// 目的：登记处当前快照版本（调用方写动作的 expected_version 基准）。
    fn version(&self) -> u64 {
        0
    }
    /// 目的：登记处稳定窗口后的错误态（没有错误 = None）。
    fn load_error(&self) -> Option<String> {
        None
    }
    /// 目的：同一快照版本下的领域状态；默认实现供测试替身组合现有读方法。
    fn state(&self) -> Result<RegistryStateView, String> {
        Ok(RegistryStateView {
            version: self.version(),
            providers: self.providers()?,
            models: self.models()?,
            core: self.core_model()?,
            agents: self.agents()?,
            settings: self.settings()?,
            error: self.load_error(),
        })
    }
}

/// 目的：登记处入站面：供应商 / 模型 / agent / 基本设置，以及通道上的模型发现与探测。
///    两类方法对应两类调用方：
///    - **呈现层要的**（`provider_views` / `model_views` / `agent_views` / `app_settings` …）——
///      它经 `RegistryOps`（本文件）走命令队列进来（见 `runtime/api.rs`）；
///    - **其它单元与 runtime 要的只读事实**（`resolve` / `tool_mode` / `context_of` / `snapshot` …）——
///      谁是登记处的主人就由谁答，调用方不自己维护一份镜像。
///      实现者是 `service.rs` 的 `RegistryService`（**状态在它里面**，runtime 只持 `Box<dyn Registry>`）。
pub trait Registry: Send + Sync {
    // ---- 视图：给呈现层与别的单元看的登记处（**永不携带密钥**） ----
    /// 供应商视图（不含密钥）。
    fn provider_views(&self) -> Vec<ProviderView>;
    /// 模型视图（含「是否核心默认」与形态）。
    fn model_views(&self) -> Vec<ModelView>;
    /// agent 视图（内置预设 + 用户 agent）。
    fn agent_views(&self) -> Vec<AgentView>;
    /// 内联临时 agent 的基座工具面（用户 agent 的 tools 不继承它）。
    fn base_agent_tools(&self) -> Vec<String>;
    /// 点名：按名字取 agent 视图；不猜、不代选，名字不在册就如实报错。
    fn pick_agents(&self, names: &[String]) -> Result<Vec<AgentView>, String>;
    /// 基本设置（自持一份：登记处状态可被外部修改刷新，借用会悬在旧快照上）。
    fn app(&self) -> AppSettings;
    /// 基本设置（**自持一份**：经命令队列回给呈现层时必须拥有所有权）。
    fn app_settings(&self) -> AppSettings;
    /// 核心 AI 默认模型 id。
    fn core_model(&self) -> Option<String>;
    /// 目的：登记处快照版本（仅内容 / 错误状态变化时提升）。
    fn version(&self) -> u64 {
        0
    }
    /// 目的：稳定窗口后的非法内容错误态。
    fn load_error(&self) -> Option<String> {
        None
    }
    /// 目的：同一快照版本下的全部登记处视图（版本与数据必须同源）。
    fn state_view(&self) -> RegistryStateView {
        RegistryStateView {
            version: self.version(),
            providers: self.provider_views(),
            models: self.model_views(),
            core: self.core_model(),
            agents: self.agent_views(),
            settings: self.app_settings(),
            error: self.load_error(),
        }
    }

    // ---- 只读事实：别的单元问「通道怎么发 / 有没有它 / 窗口多大」 ----
    /// 模型 id → 成品通道；模型或供应商缺失 = 报错（不猜测回退）。
    fn resolve(&self, model: &str) -> Result<Channel, String>;
    /// 本次调用要用的通道：给了模型用它，否则用核心默认；失败带具体原因。
    fn channel(&self, model: Option<&str>) -> Result<Channel, String>;
    /// 这个模型登记在册吗。
    fn has_model(&self, id: &str) -> bool;
    /// 登记处里一个模型都没有吗（推荐与代拟的前置判据）。
    /// 这个名字在册吗；不在 = 临时组合的实例（界面按此区分）。
    fn has_agent(&self, name: &str) -> bool;
    /// 该模型的工具调用形态：它自己的优先，其次核心默认，都没有 = envelope。
    fn tool_mode(&self, model: Option<&str>) -> ToolMode;
    /// 该模型（缺省用核心默认）的上下文窗口（tokens）；未登记 = 保守缺省。
    fn context_of(&self, model: Option<&str>) -> u64;
    /// 该模型（缺省用核心默认）在给定会话档位下要并入请求体的片段；None = 不发。
    fn thinking_fragment(
        &self,
        model: Option<&str>,
        level: Option<&str>,
    ) -> Result<Option<serde_json::Value>, String>;
    /// 该模型（缺省用核心默认）是否登记了这一档（会话切换前的可用性判据）。
    fn thinking_supports(&self, model: Option<&str>, level: &str) -> bool;
    /// 目的：按 draft 的供应商 + api_model 实测原生工具调用（要真实网络；不落盘）。
    /// 约束：保存闸门在 runtime 的模型保存用例里用它——原生态只有明确支持才允许落盘。
    fn probe_channel_tools(&self, provider: &str, api_model: &str) -> Result<ProbeOutcome, String>;
    /// 目的：按 draft 的供应商 + api_model 实测发送形状（要真实网络；不落盘）。
    fn probe_channel_shapes(&self, provider: &str, api_model: &str) -> Result<ShapeReport, String>;
    /// 登记处**快照**：协作会话自持一份（与今日 `settings.clone()` 同义，语义不变）。
    // ---- 写：只有这里改登记处，改完就落盘 ----
    /// 新建/更新供应商。更新时 `api_key` 留空 = 保留原密钥（界面从不回显密钥）。
    fn provider_upsert(
        &mut self,
        expected_version: u64,
        id: &str,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), String>;
    /// 删除供应商；仍被模型引用时拒绝（不静默级联删除）。
    fn provider_remove(&mut self, expected_version: u64, id: &str) -> Result<bool, String>;
    /// 新建/更新模型。`draft.context` 为 0 = 用户不填（自动压缩按 128K 兜底）；工具形态保留原值。
    fn model_upsert(&mut self, expected_version: u64, draft: ModelDraft) -> Result<(), String>;
    /// 删除模型；是核心默认模型时拒绝（先改默认再删）。
    fn model_remove(&mut self, expected_version: u64, id: &str) -> Result<bool, String>;
    /// 设定核心默认模型；模型不存在 = false（不改动）。
    fn core_set_model(&mut self, expected_version: u64, id: &str) -> Result<bool, String>;
    /// 新建/覆盖一个 agent（模块按**调用方给的清单**校验，模型必须真实存在；工具按**调用方给的 agent 工具目录**校验）。
    fn agent_upsert(
        &mut self,
        expected_version: u64,
        draft: &AgentDraft,
        allowed_tools: &[String],
        roster: &Roster,
    ) -> Result<(), String>;
    /// 删除 agent。
    fn agent_remove(&mut self, expected_version: u64, name: &str) -> Result<bool, String>;
    /// 保存基本设置。
    fn set_app_settings(&mut self, expected_version: u64, app: AppSettings) -> Result<(), String>;
    /// 实测一条通道支不支持原生工具调用，并把**确定**的结论写回登记处。
    fn probe_model_tools(
        &mut self,
        expected_version: u64,
        id: &str,
    ) -> Result<ProbeOutcome, String>;
    /// 实测一条通道的**发送形状**；只报事实、**不写登记处**。
    fn probe_request_shape(&self, id: &str) -> Result<ShapeReport, String>;
    /// 用已存的供应商去拉取它的可用模型名（发现机制在适配层）。
    fn discover_models(&self, provider_id: &str) -> Result<Vec<String>, String>;
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("catalog/registry 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
