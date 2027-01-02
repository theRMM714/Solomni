//! 目的：登记处的状态与用例——四份 yaml 的内存形态只由这里写。
//! 管：实现 api::Registry 的视图 / 只读事实 / 写三类方法；共享快照（registry_model）与写前版本冲突。
//! 不管：yaml 解析与落盘（在 detail/yaml_settings.rs）；DTO 与校验规则（在 domain）；适配器装配（在组合根）。
//! 联动：组合根 new 时注入 SettingsStore 与 llm::api::Llm；对外只经 registry::api::Registry。

pub(crate) mod registry_model;
use registry_model::{RegistryModel, RegistryTiming};

use crate::kernel::ports::Log;
use crate::units::business::catalog::modules::api::Roster;
use crate::units::business::catalog::registry::api::{Registry, RegistryStateView};
use crate::units::business::catalog::registry::domain::providers::{self, AppSettings, Settings};
use crate::units::business::catalog::registry::ports::SettingsStore;
use crate::units::business::catalog::secrets::api::{SecretOps, SecretOwner};
use crate::units::business::llm::api::{Channel, Llm, ProbeOutcome, ShapeReport};
use crate::units::pure::registry_model::api as agents;
use crate::units::pure::registry_model::api::{AgentPresets, AgentView};
use crate::units::pure::registry_model::api::{
    ModelDraft, ModelEntry, ModelView, Provider, ProviderView, ToolMode, validate_thinking_catalog,
};
use std::sync::Arc;

/// 目的：一份 app 设置必须与现有模型登记自洽才能落盘（整份设置与单项授权两个写入口共用）。
/// 约束：不合法就如实拒绝，不把坏的策略（绝对路径 / .. / 未知字段 / 悬空思考档）落进登记处。
fn validate_app(
    app: &AppSettings,
    models: &std::collections::BTreeMap<String, ModelEntry>,
) -> Result<(), String> {
    providers::validate_compact_settings(app, models)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_storage_settings(app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_limit_settings(app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_context_docs(app).map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    // 思考目录：新目录必须自洽，且不能删掉仍被模型引用的档位（否则旧映射悬空）。
    validate_thinking_catalog(&app.thinking)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    for (mid, m) in models {
        for level in m.thinking.levels.keys() {
            if !app.thinking.levels.iter().any(|l| &l.id == level) {
                return Err(format!(
                    "思考档位 {} 仍被模型 {} 使用：先改模型登记再删它",
                    level, mid
                ));
            }
        }
        if let Some(d) = &m.thinking.default
            && !app.thinking.levels.iter().any(|l| &l.id == d)
        {
            return Err(format!("模型 {} 的默认思考档位 {} 不在新目录里", mid, d));
        }
    }
    Ok(())
}

/// 目的：外部重载与启动共用的登记处合法性判据（不改写历史默认值）。
fn validate_loaded(settings: &Settings) -> Result<(), String> {
    providers::validate_compact_percents(&settings.app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_prompt_history(&settings.app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_storage_settings(&settings.app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_limit_settings(&settings.app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_context_docs(&settings.app)
        .map_err(|e| format!("settings.yaml 配置非法：{}", e))?;
    providers::validate_thinking(&settings.models, &settings.app.thinking)
        .map_err(|e| format!("登记处配置非法：{}", e))?;
    Ok(())
}

/// 目的：不经进程内的登记处状态、直接把"允许写 ACL"记进 settings.yaml——`--setup fence` 在装配登记处之前就要落这一笔。
/// 约束：只改这一项；走与整份设置同一套校验与落盘（四份 yaml 一并刷新）。
pub fn grant_write_acl(store: &dyn SettingsStore) -> Result<(), String> {
    let mut settings = store.load()?;
    settings.app.sandbox.machine.windows.write_acl = true;
    validate_app(&settings.app, &settings.models)?;
    store.save(&settings)
}

/// 目的：登记处能力：持四份 yaml 的内存形态，按用例读写、改完即落盘。
pub struct RegistryService {
    /// 版本化共享快照读模型（唯一状态来源；含权威写前校验与落盘）。
    model: RegistryModel,
    /// 内置 agent 预设（随包只读资源）：标准与代理；内联临时 agent 用标准基座。
    presets: AgentPresets,
    /// 通道探测（原生工具调用 / 发送形状）与模型发现：**调 llm 的用例面**，不持它的端口（R12）。
    llm: Arc<dyn Llm + Send + Sync>,
    log: Arc<dyn Log + Send + Sync>,
    /// 供应商通道密钥面；组合根在 secrets 装配后注入（两段式只影响启动顺序，不改依赖方向）。
    secrets: Option<Arc<dyn SecretOps + Send + Sync>>,
}

impl RegistryService {
    /// 目的：按 draft 的供应商 + api_model 造一条通道（模型还没落盘时给保存闸门用）。
    /// 约束：供应商必须已在册；密钥只在本层用，不出视图。
    fn draft_channel(&self, provider: &str, api_model: &str) -> Result<Channel, String> {
        let settings = self.current();
        let p = settings
            .providers
            .get(provider)
            .ok_or_else(|| format!("无此供应商：{}", provider))?;
        if api_model.trim().is_empty() {
            return Err("api_model 不能为空".to_string());
        }
        Ok(Channel {
            base_url: p.base_url.clone(),
            api_key: self.provider_key(provider)?,
            model: api_model.to_string(),
        })
    }

    /// 目的：组合根专用：注入端口，并把四份 yaml 读进内存。
    pub fn new(
        store: Arc<dyn SettingsStore + Send + Sync>,
        llm: Arc<dyn Llm + Send + Sync>,
        log: Arc<dyn Log + Send + Sync>,
        presets: AgentPresets,
    ) -> Result<RegistryService, String> {
        Self::build(store, llm, log, presets, RegistryTiming::default())
    }

    fn build(
        store: Arc<dyn SettingsStore + Send + Sync>,
        llm: Arc<dyn Llm + Send + Sync>,
        log: Arc<dyn Log + Send + Sync>,
        presets: AgentPresets,
        timing: RegistryTiming,
    ) -> Result<RegistryService, String> {
        let settings = store.load()?;
        validate_loaded(&settings)?;
        presets.validate()?;
        let validator: crate::units::business::catalog::registry::service::registry_model::SettingsValidator =
            Arc::new(validate_loaded);
        let model = RegistryModel::new(
            Arc::clone(&store),
            Arc::clone(&log),
            timing,
            validator,
            settings,
        );
        Ok(RegistryService {
            model,
            presets,
            llm,
            log,
            secrets: None,
        })
    }

    /// 目的：测试可缩短稳定窗口 / 对账节拍的构造。
    #[allow(dead_code)]
    pub(crate) fn with_timing(
        store: Arc<dyn SettingsStore + Send + Sync>,
        llm: Arc<dyn Llm + Send + Sync>,
        log: Arc<dyn Log + Send + Sync>,
        presets: AgentPresets,
        timing: RegistryTiming,
    ) -> Result<RegistryService, String> {
        Self::build(store, llm, log, presets, timing)
    }

    /// 目的：组合根把 `.home` 交给读模型做窄过滤订阅（只关心四份登记处 yaml）。
    pub fn watch_home(&mut self, home: std::path::PathBuf) {
        self.model.start_watch(home);
    }

    fn current(&self) -> Arc<Settings> {
        Arc::clone(
            &self
                .model
                .snapshot()
                .expect("登记处初始快照已装载")
                .settings,
        )
    }

    /// 目的：组合根在 secrets 装配后把同一份入站面挂上；此后通道与模型发现都从 vault 取 key。
    pub fn attach_secrets(&mut self, secrets: Arc<dyn SecretOps + Send + Sync>) {
        self.secrets = Some(secrets);
    }

    /// 目的：取供应商通道密钥；vault 未挂、锁定或未配置都如实报错，不回落空 key。
    fn provider_key(&self, provider: &str) -> Result<String, String> {
        if let Some(secrets) = &self.secrets {
            return secrets.provider_key(provider)?.ok_or_else(|| {
                format!(
                    "供应商 {} 没有 API key：在设置里填，或先解锁密钥 vault",
                    provider
                )
            });
        }
        // 未挂 secrets 的组合（测试替身 / 局部装配）沿用登记值；生产装配总会 attach。
        self.current()
            .providers
            .get(provider)
            .map(|p| p.api_key.clone())
            .filter(|key| !key.is_empty())
            .ok_or_else(|| {
                format!(
                    "供应商 {} 没有 API key：在设置里填，或先解锁密钥 vault",
                    provider
                )
            })
    }
}

/// 目的：保存模型草稿：原生工具模式先实测通道（支持原生工具调用 + 至少一种**回放历史**形状被接受）。
/// 参数：`r` 登记处入站面；`draft` 待保存的模型草稿。
/// 返回：写入并落盘成功返回 `()`；信封形态是用户显式选择，不实测、直接保存。
/// 错误：通道不支持原生工具调用 / 无法判定 / 不接受任何回放历史形状——错误文案点明「模型未保存」。
/// 约束：所有写入口共用这一处判据（不只是 Web 表单）。
pub fn save_model(
    r: &mut dyn Registry,
    expected_version: u64,
    draft: ModelDraft,
) -> Result<(), String> {
    if draft.tools.native_surface() {
        let (provider, api_model) = (draft.provider.clone(), draft.api_model.clone());
        match r.probe_channel_tools(&provider, &api_model)? {
            ProbeOutcome::Supported { .. } => {}
            ProbeOutcome::Unsupported { detail } => {
                return Err(format!(
                    "供应商不支持原生工具调用：{}；模型未保存。",
                    detail
                ));
            }
            ProbeOutcome::Unknown { detail } => {
                return Err(format!(
                    "无法判定该通道是否支持原生工具调用：{}；模型未保存，请重试。",
                    detail
                ));
            }
        }
        let report = r.probe_channel_shapes(&provider, &api_model)?;
        // 闸门只看**回放历史**那一组：声明类与配对类候选是取证用的，顶替不了这道判据。
        // 一条对悬挂调用照收不改的通道，未必收得下线上真会发的那份历史。
        let history = crate::units::business::llm::api::ShapeCheck::History;
        if !report
            .shapes
            .iter()
            .any(|s| s.accepted && s.check == history)
        {
            return Err("该通道不接受任何工具调用回放历史；模型未保存。".to_string());
        }
    }
    r.model_upsert(expected_version, draft)
}

/// 目的：保存 agent：目录保留名、模块存在性、系统工具合法性与 MCP 连接成员存在性都在这一处校验，再交给登记处写。
/// 参数：`r` 登记处入站面；`draft` 用户给的定义；`roster` 清单事实（模块校验用）；`reserved` 目录保留名；
///   `allowed_tools` = 当前命令簿声明的 agent 工具目录（`agent: true`）；`allowed_connections` = 当前连接登记处的连接 id。
/// 返回：写入并落盘成功返回 `()`。
/// 错误：名字是保留名、模块不在清单里、模型不存在、工具不在 agent 工具目录——都不写入。
/// 约束：清单归 `modules`、保留名归 `tools`、工具目录归命令声明，本函数只取调用方给的事实，不自己去找。
pub fn save_agent(
    r: &mut dyn Registry,
    expected_version: u64,
    draft: &crate::units::pure::registry_model::api::AgentDraft,
    roster: &Roster,
    reserved: &[String],
    allowed_tools: &[String],
    allowed_connections: &[String],
) -> Result<(), String> {
    agents::check_reserved(&draft.name, reserved)?;
    let connection_choices = if allowed_connections.is_empty() {
        "（还没有登记连接）".to_string()
    } else {
        allowed_connections.join(" · ")
    };
    for raw in &draft.connections {
        let id = raw.trim();
        if id.is_empty() {
            continue;
        }
        if !allowed_connections.iter().any(|a| a == id) {
            return Err(format!(
                "无此 MCP 连接：{}（可选：{}）",
                id, connection_choices
            ));
        }
    }
    r.agent_upsert(expected_version, draft, allowed_tools, roster)
}

impl Registry for RegistryService {
    // ---- 视图 ----
    fn provider_views(&self) -> Vec<ProviderView> {
        self.current().provider_views()
    }

    fn model_views(&self) -> Vec<ModelView> {
        self.current().model_views()
    }

    fn agent_views(&self) -> Vec<AgentView> {
        let settings = self.current();
        let mut out = self.presets.views();
        out.extend(agents::views(&settings.agents));
        out
    }

    fn pick_agents(&self, names: &[String]) -> Result<Vec<AgentView>, String> {
        let all = self.agent_views();
        if names.is_empty() {
            return Err("没有点名任何 agent".to_string());
        }
        let mut out = Vec::new();
        for name in names {
            match all.iter().find(|a| &a.name == name) {
                Some(a) => out.push(a.clone()),
                None => {
                    return Err(format!(
                        "无此 agent：{}（现有：{}）",
                        name,
                        all.iter()
                            .map(|a| a.name.as_str())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    ));
                }
            }
        }
        Ok(out)
    }

    fn base_agent_tools(&self) -> Vec<String> {
        self.presets.base_tools()
    }

    fn app(&self) -> AppSettings {
        self.current().app.clone()
    }

    fn app_settings(&self) -> AppSettings {
        self.current().app.clone()
    }

    fn core_model(&self) -> Option<String> {
        self.current().core.clone()
    }

    fn version(&self) -> u64 {
        self.model.version().unwrap_or(0)
    }

    fn load_error(&self) -> Option<String> {
        self.model.error()
    }

    fn state_view(&self) -> RegistryStateView {
        let (version, snapshot) = self.model.state().expect("登记处初始快照已装载");
        let settings = &snapshot.settings;
        let mut agents = self.presets.views();
        agents.extend(agents::views(&settings.agents));
        RegistryStateView {
            version,
            providers: settings.provider_views(),
            models: settings.model_views(),
            core: settings.core.clone(),
            agents,
            settings: settings.app.clone(),
            error: snapshot.error.clone(),
        }
    }

    // ---- 只读事实 ----
    fn resolve(&self, model: &str) -> Result<Channel, String> {
        let settings = self.current();
        let mut channel = settings.resolve(model)?;
        let provider = settings.provider_of(Some(model))?;
        channel.api_key = self.provider_key(&provider)?;
        Ok(channel)
    }

    fn channel(&self, model: Option<&str>) -> Result<Channel, String> {
        let settings = self.current();
        let mut channel = settings.effective_channel(model)?;
        let provider = settings.provider_of(model)?;
        channel.api_key = self.provider_key(&provider)?;
        Ok(channel)
    }

    fn has_model(&self, id: &str) -> bool {
        self.current().models.contains_key(id)
    }

    fn has_agent(&self, name: &str) -> bool {
        self.current().agents.contains_key(name) || self.presets.get(name).is_some()
    }

    fn tool_mode(&self, model: Option<&str>) -> ToolMode {
        self.current().tool_mode_for(model)
    }

    fn context_of(&self, model: Option<&str>) -> u64 {
        self.current().context_of(model)
    }

    fn thinking_fragment(
        &self,
        model: Option<&str>,
        level: Option<&str>,
    ) -> Result<Option<serde_json::Value>, String> {
        self.current().thinking_fragment(model, level)
    }

    fn thinking_supports(&self, model: Option<&str>, level: &str) -> bool {
        self.current().thinking_supports(model, level)
    }

    // ---- 写 ----
    fn provider_upsert(
        &mut self,
        expected_version: u64,
        id: &str,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), String> {
        if id.is_empty() || base_url.is_empty() {
            return Err("id / base_url 不能为空".to_string());
        }
        let (current, _) = self.model.preflight_write(expected_version)?;
        let existed = current.providers.contains_key(id);
        let configured = match &self.secrets {
            Some(secrets) => secrets.provider_configured(id),
            None => current
                .providers
                .get(id)
                .is_some_and(|provider| !provider.api_key.is_empty()),
        };
        if api_key.is_empty() && (!existed || !configured) {
            return Err("api_key 不能为空".to_string());
        }
        let key = if api_key.is_empty() {
            self.provider_key(id).unwrap_or_default()
        } else {
            api_key.to_string()
        };
        if !api_key.is_empty()
            && let Some(secrets) = &self.secrets
        {
            secrets.set(&SecretOwner::Provider(id.to_string()), "api_key", api_key)?;
        }
        let mut next = current;
        next.providers.insert(
            id.to_string(),
            Provider {
                base_url: base_url.to_string(),
                api_key: key,
            },
        );
        self.model.commit(next, "registry::provider_upsert")
    }

    fn provider_remove(&mut self, expected_version: u64, id: &str) -> Result<bool, String> {
        if let Some(secrets) = &self.secrets
            && secrets.status()
                != crate::units::business::catalog::secrets::api::SecretStatus::Unlocked
        {
            return Err(
                "密钥 vault 已锁定：先解锁再删除供应商（避免留下无法清理的 key）".to_string(),
            );
        }
        let (current, _) = self.model.preflight_write(expected_version)?;
        let referenced: Vec<String> = current
            .models
            .iter()
            .filter(|(_, m)| m.provider == id)
            .map(|(mid, _)| mid.clone())
            .collect();
        if !referenced.is_empty() {
            return Err(format!(
                "供应商 {} 仍被模型引用：{}；请先删除这些模型",
                id,
                referenced.join("、")
            ));
        }
        let mut next = current;
        let removed = next.providers.remove(id).is_some();
        if removed {
            self.model.commit(next, "registry::provider_remove")?;
            if let Some(secrets) = &self.secrets {
                secrets.clear(&SecretOwner::Provider(id.to_string()), "api_key")?;
            }
        }
        Ok(removed)
    }

    fn model_upsert(&mut self, expected_version: u64, draft: ModelDraft) -> Result<(), String> {
        let ModelDraft {
            id,
            name,
            api_model,
            provider,
            note,
            tools,
            context,
            thinking,
        } = draft;
        if id.is_empty() || name.is_empty() || api_model.is_empty() || provider.is_empty() {
            return Err("id / name / api_model / provider 均不能为空".to_string());
        }
        let (current, _) = self.model.preflight_write(expected_version)?;
        if !current.providers.contains_key(&provider) {
            return Err(format!("无此供应商：{}", provider));
        }
        // 工具调用形态随 draft 一起进来（原生形态的实测闸门在 runtime 的保存用例里，落盘前已通过）。
        // 思考强度：档位必须在全局目录里、默认档必须被支持、片段不得覆盖协议字段。
        providers::validate_thinking_spec(&thinking, &current.app.thinking)
            .map_err(|e| format!("模型 {} 的思考强度非法：{}", id, e))?;
        // 上下文窗口：0 = 用户不填（自动压缩按 DEFAULT_CONTEXT_TOKENS 兜底），原样保存。
        let mut next = current;
        next.models.insert(
            id,
            ModelEntry {
                name,
                api_model,
                provider,
                note,
                tools,
                context,
                thinking,
            },
        );
        self.model.commit(next, "registry::model_upsert")
    }

    fn model_remove(&mut self, expected_version: u64, id: &str) -> Result<bool, String> {
        let (current, _) = self.model.preflight_write(expected_version)?;
        if current.core.as_deref() == Some(id) {
            return Err(format!(
                "{} 是核心默认模型；请先把核心默认模型改成别的再删",
                id
            ));
        }
        if current.app.compact_model.trim() == id {
            return Err(format!(
                "{} 是压缩用模型；请先把设置里的压缩模型改成别的再删",
                id
            ));
        }
        let mut next = current;
        let removed = next.models.remove(id).is_some();
        if removed {
            self.model.commit(next, "registry::model_remove")?;
        }
        Ok(removed)
    }

    fn core_set_model(&mut self, expected_version: u64, id: &str) -> Result<bool, String> {
        let (current, _) = self.model.preflight_write(expected_version)?;
        if !current.models.contains_key(id) {
            return Ok(false);
        }
        let mut next = current;
        next.core = Some(id.to_string());
        self.model.commit(next, "registry::core_set_model")?;
        Ok(true)
    }

    fn agent_upsert(
        &mut self,
        expected_version: u64,
        draft: &crate::units::pure::registry_model::api::AgentDraft,
        allowed_tools: &[String],
        roster: &Roster,
    ) -> Result<(), String> {
        agents::validate_name(&draft.name)?;
        if let Some(p) = self.presets.get(&draft.name) {
            return Err(format!(
                "内置 agent 预设不可修改：{}（{}；请换一个名字）",
                p.id, p.name
            ));
        }
        for id in &draft.modules {
            if !roster.modules.iter().any(|m| &m.manifest.id == id) {
                return Err(format!("无此模块：{}", id));
            }
        }
        let (current, _) = self.model.preflight_write(expected_version)?;
        if !draft.model.is_empty() && !current.models.contains_key(&draft.model) {
            return Err(format!("无此模型：{}", draft.model));
        }
        let mut clean_tools: Vec<String> = Vec::new();
        for tool in &draft.tools {
            if !allowed_tools.iter().any(|a| a == tool) {
                return Err(format!(
                    "无此系统工具：{}（可选：{}）",
                    tool,
                    allowed_tools.join(" · ")
                ));
            }
            if !clean_tools.iter().any(|t| t == tool) {
                clean_tools.push(tool.clone());
            }
        }
        let mut clean_connections: Vec<String> = Vec::new();
        for connection in &draft.connections {
            let id = connection.trim().to_string();
            if !id.is_empty() && !clean_connections.contains(&id) {
                clean_connections.push(id);
            }
        }
        let mut next = current;
        next.agents.insert(
            draft.name.clone(),
            agents::Agent {
                modules: draft.modules.clone(),
                connections: clean_connections,
                model: if draft.model.is_empty() {
                    None
                } else {
                    Some(draft.model.clone())
                },
                note: draft.note.clone(),
                chara: draft.chara.trim().to_string(),
                tools: clean_tools,
            },
        );
        self.model.commit(next, "registry::agent_upsert")
    }

    fn agent_remove(&mut self, expected_version: u64, name: &str) -> Result<bool, String> {
        if let Some(p) = self.presets.get(name) {
            return Err(format!("内置 agent 预设不可删除：{}（{}）", p.id, p.name));
        }
        let (current, _) = self.model.preflight_write(expected_version)?;
        let mut next = current;
        let removed = next.agents.remove(name).is_some();
        if removed {
            self.model.commit(next, "registry::agent_remove")?;
        }
        Ok(removed)
    }

    fn set_app_settings(&mut self, expected_version: u64, app: AppSettings) -> Result<(), String> {
        let (current, _) = self.model.preflight_write(expected_version)?;
        validate_app(&app, &current.models)?;
        let mut next = current;
        next.app = app;
        self.model.commit(next, "registry::set_app_settings")
    }

    fn probe_model_tools(
        &mut self,
        expected_version: u64,
        id: &str,
    ) -> Result<ProbeOutcome, String> {
        let (current, preflight_version) = self.model.preflight_write(expected_version)?;
        let channel = {
            let mut channel = current.resolve(id)?;
            let provider = current.provider_of(Some(id))?;
            channel.api_key = self.provider_key(&provider)?;
            channel
        };
        let outcome = self.llm.probe_tools(&channel)?;
        // 只把「显式选了信封、实测又能原生」这一格升级为标准；standard / shell-only 不被探测改回。
        if matches!(outcome, ProbeOutcome::Supported { .. }) {
            let (current, _) = self.model.preflight_write(preflight_version)?;
            let mut next = current;
            let mut upgraded = false;
            if let Some(m) = next.models.get_mut(id)
                && m.tools == ToolMode::Envelope
            {
                m.tools = ToolMode::Standard;
                upgraded = true;
            }
            if upgraded {
                self.model.commit(next, "registry::probe_model_tools")?;
            }
        }
        Ok(outcome)
    }

    fn probe_request_shape(&self, id: &str) -> Result<ShapeReport, String> {
        let channel = self.resolve(id)?;
        self.llm.probe_shapes(&channel)
    }

    fn probe_channel_tools(&self, provider: &str, api_model: &str) -> Result<ProbeOutcome, String> {
        let channel = self.draft_channel(provider, api_model)?;
        self.llm.probe_tools(&channel)
    }

    fn probe_channel_shapes(&self, provider: &str, api_model: &str) -> Result<ShapeReport, String> {
        let channel = self.draft_channel(provider, api_model)?;
        self.llm.probe_shapes(&channel)
    }

    fn discover_models(&self, provider_id: &str) -> Result<Vec<String>, String> {
        let settings = self.current();
        let provider = settings
            .providers
            .get(provider_id)
            .ok_or_else(|| format!("无此供应商：{}", provider_id))?;
        let key = self.provider_key(provider_id)?;
        let outcome = self.llm.list_models(&provider.base_url, &key);
        match &outcome {
            Ok(models) => self.log.info(
                "registry::discover_models",
                &format!("供应商 {} 拉取模型 {} 个", provider_id, models.len()),
            ),
            Err(e) => self.log.error(
                "registry::discover_models",
                &format!("供应商 {} 拉取模型失败：{}", provider_id, e),
            ),
        }
        outcome
    }
}
