//! 目的：登记处的内存形态与通道解析：基本设置、沙箱策略、校验与通道解析。
//! 管：AppSettings / SandboxSettings 全家 / Settings 与 impl（resolve、通道、工具形态、上下文、思考片段、视图）；设置与沙箱校验。
//! 不管：供应商与模型的值形态（在 pure/registry_model/domain/models.rs）；yaml 持久化（在 detail/yaml_settings.rs）；登记处用例与写路径（在 service.rs）。
//! 联动：被 registry/api.rs 重导出；service.rs 持有并写；llm 通道经 resolve 得到。

use crate::units::business::llm::api::Channel;
use crate::units::pure::registry_model::api::{
    DEFAULT_CONTEXT_TOKENS, ModelEntry, ModelThinkingView, ModelView, Provider, ProviderView,
    RESERVED_REQUEST_KEYS, StorageSettings, ThinkingCatalog, ThinkingSpec, ToolMode,
    validate_thinking_catalog,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 目的：把登记值归一成请求体片段。字符串 = reasoning_effort 简写；对象 = 原样合并；空对象 = 不发字段。
pub fn thinking_fragment(raw: &serde_json::Value) -> Result<serde_json::Value, String> {
    match raw {
        serde_json::Value::String(s) => {
            if s.trim().is_empty() {
                return Err("空字符串不是合法的 reasoning_effort 值".to_string());
            }
            Ok(serde_json::json!({ "reasoning_effort": s }))
        }
        serde_json::Value::Object(o) => {
            for k in o.keys() {
                if RESERVED_REQUEST_KEYS.contains(&k.as_str()) {
                    return Err(format!("不能覆盖请求协议字段：{}", k));
                }
            }
            Ok(serde_json::Value::Object(o.clone()))
        }
        _ => Err("只能是字符串（reasoning_effort 简写）或 JSON 对象".to_string()),
    }
}

/// 目的：校验一个模型的思考登记：档位必须在目录里、默认档必须被支持、每个片段形状合法。
pub fn validate_thinking_spec(
    spec: &ThinkingSpec,
    catalog: &ThinkingCatalog,
) -> Result<(), String> {
    let ids: Vec<&str> = catalog.levels.iter().map(|l| l.id.as_str()).collect();
    for (level, raw) in &spec.levels {
        if !ids.contains(&level.as_str()) {
            return Err(format!(
                "思考档位 {} 不在全局目录里（现有：{}）",
                level,
                ids.join(" / ")
            ));
        }
        thinking_fragment(raw).map_err(|e| format!("思考档位 {} 的映射非法：{}", level, e))?;
    }
    if let Some(d) = spec.default.as_deref() {
        if d.trim().is_empty() {
            return Err("思考默认档位不能是空串（不指定请省略该字段）".to_string());
        }
        if !spec.levels.contains_key(d) {
            return Err(format!(
                "思考默认档位 {} 不在这个模型支持的档位里（支持：{}）",
                d,
                spec.levels.keys().cloned().collect::<Vec<_>>().join(" / ")
            ));
        }
    }
    Ok(())
}

/// 目的：把目录与所有模型映射放在一起校验（删档 / 改档后旧映射不能悬空）。
pub fn validate_thinking(
    models: &BTreeMap<String, ModelEntry>,
    catalog: &ThinkingCatalog,
) -> Result<(), String> {
    validate_thinking_catalog(catalog)?;
    for (id, m) in models {
        validate_thinking_spec(&m.thinking, catalog).map_err(|e| format!("模型 {}：{}", id, e))?;
    }
    Ok(())
}

/// 目的：沙箱设置（settings.yaml）：只留**本机机制授权**；执行环境策略与权限档位在创建会话时选。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SandboxSettings {
    #[serde(default)]
    pub machine: MachineSettings,
}

/// 目的：本机围栏机制的机器级设置（与具体会话无关）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct MachineSettings {
    #[serde(default)]
    pub windows: WindowsSandbox,
}

/// 目的：Windows 容器围栏需要写本机目录 ACL 的授权。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct WindowsSandbox {
    #[serde(default)]
    pub write_acl: bool,
}

/// 目的：本机 IO 并发准入的五项配额（0 = 不限制；后台份额是总量里的份额，不是额外名额）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitSettings {
    /// 目的：同时在飞的出站请求上限。
    #[serde(default = "default_outbound")]
    pub outbound: usize,
    /// 目的：出站里后台车道最多占多少（交互可用满 `outbound`）。
    #[serde(default = "default_outbound_background")]
    pub outbound_background: usize,
    /// 目的：同时跑的一次性进程上限（长驻 daemon 不计）。
    #[serde(default = "default_processes")]
    pub processes: usize,
    /// 目的：单个 owner（租约 / agent / 用途）最多占几个进程名额。
    #[serde(default = "default_processes_per_owner")]
    pub processes_per_owner: usize,
    /// 目的：回环同时在飞请求上限（超出直接 503，不排队）。
    #[serde(default = "default_loopback")]
    pub loopback: usize,
}

impl Default for LimitSettings {
    fn default() -> Self {
        LimitSettings {
            outbound: 8,
            outbound_background: 2,
            processes: 8,
            processes_per_owner: 4,
            loopback: 16,
        }
    }
}

fn default_outbound() -> usize {
    8
}

fn default_outbound_background() -> usize {
    2
}

fn default_processes() -> usize {
    8
}

fn default_processes_per_owner() -> usize {
    4
}

fn default_loopback() -> usize {
    16
}

/// 目的：基本设置（settings.yaml）：一般 agent 都有的开关。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppSettings {
    /// 目的：流式传输：向供应商请求逐片返回。
    #[serde(default = "default_true")]
    pub streaming: bool,
    /// 目的：思维链显示：开启后每条回答下的思维链块才出现（永远默认折叠，点击展开）。
    #[serde(default = "default_true")]
    pub show_reasoning: bool,
    /// 目的：思考强度目录（全局）：默认 off / low / high / max，用户可追加。
    /// 约束：模型映射只能引用这里的档位；删掉仍被模型引用的档位会被拒绝。
    #[serde(default)]
    pub thinking: ThinkingCatalog,
    /// 目的：本机围栏机制的机器级授权（与具体会话无关）。
    #[serde(default)]
    pub sandbox: SandboxSettings,
    /// 目的：虚拟机档用的 QEMU 可执行文件路径（默认空 = 兜底看 PATH，或由 setup 脚本装进项目内）。
    ///    依赖不预置、不分发；setup 脚本按平台下载进项目内，产品检测与指路。
    #[serde(default)]
    pub qemu_path: String,
    /// 目的：虚拟机档**共享后端**要用的外部工具路径（如 Linux 上的 virtiofsd；默认空 = 兜底看 PATH）。
    /// 约束：依赖不预置、不分发，由 provision 能力按清单装进项目内；不需要外部工具的共享档（9p / 复制）忽略它。
    #[serde(default)]
    pub virtiofsd_path: String,
    /// 目的：虚拟机档 **smb 共享档**要用的外部 helper 路径（用户态 SMB 服务；默认空 = 兜底看 PATH）。
    /// 约束：不预置、不分发，由 provision 能力按清单装进项目内；只有 smb 共享档用它。
    #[serde(default)]
    pub smbd_path: String,
    /// 目的：虚拟机档同时最多几台 guest（0 = 不限制）。
    /// 约束：每台固定 `-m 2048 -smp 2`；同时开太多会把宿主的 CPU / 内存吃光。默认 2，见 docs/vm/README.md 的「并发」。
    #[serde(default = "default_max_guests")]
    pub max_guests: u32,
    /// 目的：本机 IO 并发准入的五项配额（出站 / 后台出站 / 进程 / 单 owner 进程 / 回环）。
    #[serde(default)]
    pub limits: LimitSettings,
    /// 目的：可回收缓存的空间预算与保留策略（见 REGISTRY_SPEC 的 settings.yaml）。
    #[serde(default)]
    pub storage: StorageSettings,
    /// 目的：**单次模型调用的总预算（秒）**，全局通用（讨论、执行、验收、单 agent 都用它）。
    ///    默认给得比较宽：非流式下供应商要等整段生成完才发响应头，长回复本来就要几十秒；
    ///    预算用尽 = 中断这一轮并如实告知（用户可以点「继续」重试），不是把会话作废。
    #[serde(default = "default_llm_timeout_secs")]
    pub llm_timeout_secs: u64,
    /// 目的：**上下文用到多少就该压**（占模型窗口的百分比）。到点自动压一次；用户也可以手动 /compact。
    ///    默认 70：留三成余量给"这一轮还要生成的内容"，免得刚压完又爆。
    #[serde(default = "default_compact_percent")]
    pub compact_at_percent: u8,
    /// 目的：压缩时至少保留最近多少内容（占模型窗口的百分比）。
    /// 约束：默认 15；更早的内容压成摘要，最近的尾部原样保留；0 = 只留摘要。
    #[serde(default = "default_compact_keep_percent")]
    pub compact_keep_percent: u8,
    /// 目的：压缩用的模型：空 = 会话同模型；否则是登记处里的模型 id。
    /// 约束：只在压缩触发时解析，不参与每个回合。
    #[serde(default)]
    pub compact_model: String,
    /// 目的：**约定文档名单**：仓库根文档里哪些要注入会话上下文（工作根下的相对路径，斜杠分隔）。
    /// 约束：它只是新建会话时的缺省值——建会话时把名单 copy 进工作根 meta（与 agent 快照同一惯例），
    ///   之后改这里不影响已开会话；条目写法由 `validate_context_docs` 判。
    #[serde(default = "default_context_docs")]
    pub context_docs: Vec<String>,
    /// 目的：保留最近多少次**实际发给供应商**的请求（0 = 关闭并清空）。
    /// 约束：0..=50；只影响留存与展示，不改变发送内容。
    #[serde(default = "default_prompt_history")]
    pub prompt_history: u8,
    /// 目的：**一轮内对同一个成员最多提醒几次**（提醒 = 系统注入"你还没用讨论动词表态"）。
    ///    到顶就放它过去：主会话如实记一行"未回应"，整轮继续（不阻塞）。
    #[serde(default = "default_discuss_remind_cap")]
    pub discuss_remind_cap: u32,
    /// 目的：界面语言（回执说明用哪种语言渲染给**人**看）——模型通道固定源语言，不受它影响。
    /// 约束：必须是 `locales/` 里登记过的标签；默认 zh-CN，改它不必迁移已有数据。
    #[serde(default = "default_lang")]
    pub lang: String,
    /// 目的：开放给 Agent 的命令/工具 id 列表（精确 id、前缀 `*` 或全量 `*`）。
    /// 约束：None = 沿用现有来源声明；Some 列表 = 只开放命中的命令（空列表 = 全部关闭）。
    #[serde(default)]
    pub open_commands: Option<Vec<String>>,
}

/// 目的：界面语言的缺省值（源语言）。
fn default_lang() -> String {
    crate::units::business::i18n::api::SOURCE_LANG.to_string()
}

fn default_discuss_remind_cap() -> u32 {
    3
}

/// 目的：max_guests 的默认值（2 台）。
fn default_max_guests() -> u32 {
    2
}

fn default_compact_percent() -> u8 {
    70
}

fn default_compact_keep_percent() -> u8 {
    15
}

fn default_prompt_history() -> u8 {
    crate::units::business::llm::api::DEFAULT_PROMPT_HISTORY
}

fn default_llm_timeout_secs() -> u64 {
    crate::units::business::llm::api::DEFAULT_LLM_TIMEOUT_SECS
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            streaming: true,
            show_reasoning: true,
            thinking: ThinkingCatalog::default(),
            sandbox: SandboxSettings::default(),
            qemu_path: String::new(),
            virtiofsd_path: String::new(),
            smbd_path: String::new(),
            max_guests: 2,
            limits: LimitSettings::default(),
            storage: StorageSettings::default(),
            llm_timeout_secs: crate::units::business::llm::api::DEFAULT_LLM_TIMEOUT_SECS,
            compact_at_percent: 70,
            compact_keep_percent: 15,
            compact_model: String::new(),
            context_docs: default_context_docs(),
            prompt_history: default_prompt_history(),
            discuss_remind_cap: 3,
            lang: default_lang(),
            open_commands: Some(Vec::new()),
        }
    }
}

/// 目的：约定文档名单的默认值：`CLAUDE.md` 在前、`AGENTS.md` 在后（两份都在时按此顺序注入）。
fn default_context_docs() -> Vec<String> {
    ["CLAUDE.md", "AGENTS.md"]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

impl AppSettings {
    /// 目的：把设置里的五项配额翻成内核准入面的形状（0 = 不限制）。
    pub fn admission_limits(&self) -> crate::kernel::api::admit::Limits {
        crate::kernel::api::admit::Limits {
            outbound: self.limits.outbound,
            outbound_background: self.limits.outbound_background,
            processes: self.limits.processes,
            processes_per_owner: self.limits.processes_per_owner,
            loopback: self.limits.loopback,
        }
    }
}

/// 目的：约定文档名单的条目校验；保存与加载共用同一把尺子。
/// 约束：条目是**工作根下的相对路径**（斜杠分隔，与读事实 / `scan_under` 同一口径）——
///   不许绝对路径、盘符、`\`、`.` / `..` 组件、首尾空白与重复条目；条数上限 16。
pub fn validate_context_docs(app: &AppSettings) -> Result<(), String> {
    validate_context_list(&app.context_docs)
}

/// 目的：校验一份约定文档名单本身（登记处默认与建会话时用户选的名单共用这一把尺子）。
/// 约束：写法见 `validate_context_docs`；调用方给什么就判什么，不掺默认值。
pub fn validate_context_list(docs: &[String]) -> Result<(), String> {
    if docs.len() > 16 {
        return Err(format!("context_docs 最多 16 条（现在是 {}）", docs.len()));
    }
    let mut seen: std::collections::BTreeSet<&str> = Default::default();
    for doc in docs {
        if doc.trim() != doc.as_str() {
            return Err(format!("context_docs 条目不能带首尾空白：{doc}"));
        }
        if doc.is_empty() {
            return Err("context_docs 含空条目".to_string());
        }
        if doc.contains('\\') {
            return Err(format!("context_docs 条目要用斜杠分隔：{doc}"));
        }
        if doc.starts_with('/') || doc.contains(":/") || doc.contains("://") {
            return Err(format!("context_docs 条目必须是工作根下的相对路径：{doc}"));
        }
        if doc
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
        {
            return Err(format!("context_docs 条目不许有空白 / . / .. 组件：{doc}"));
        }
        if !seen.insert(doc.as_str()) {
            return Err(format!("context_docs 条目重复：{doc}"));
        }
    }
    Ok(())
}

/// 目的：limits 段的范围与组合校验；保存与加载共用同一把尺子。
/// 约束：0 = 不限制；后台份额不能超过总量，单 owner 预算不能超过进程总量（总量为 0 时两者各自独立）。
pub fn validate_limit_settings(app: &AppSettings) -> Result<(), String> {
    let l = &app.limits;
    for (name, value, max) in [
        ("limits.outbound", l.outbound, 64),
        ("limits.outbound_background", l.outbound_background, 64),
        ("limits.processes", l.processes, 64),
        ("limits.processes_per_owner", l.processes_per_owner, 64),
        ("limits.loopback", l.loopback, 256),
    ] {
        if value > max {
            return Err(format!(
                "{} 必须在 0..={}（现在是 {}；0 = 不限制）",
                name, max, value
            ));
        }
    }
    if l.outbound != 0 && l.outbound_background > l.outbound {
        return Err(format!(
            "limits.outbound_background 不能大于 limits.outbound（{} > {}；后台份额是总量里的份额）",
            l.outbound_background, l.outbound
        ));
    }
    if l.processes != 0 && l.processes_per_owner > l.processes {
        return Err(format!(
            "limits.processes_per_owner 不能大于 limits.processes（{} > {}；单 owner 预算不能超过总量）",
            l.processes_per_owner, l.processes
        ));
    }
    Ok(())
}

/// 目的：storage 段的范围校验；保存与加载共用同一把尺子。
pub fn validate_storage_settings(app: &AppSettings) -> Result<(), String> {
    let s = &app.storage;
    if s.gc_interval_minutes < 15 || s.gc_interval_minutes > 10_080 {
        return Err(format!(
            "storage.gc_interval_minutes 必须在 15..=10080（现在是 {}；全局回收至少 15 分钟）",
            s.gc_interval_minutes
        ));
    }
    if s.cache_cap_gib > 4096 {
        return Err(format!(
            "storage.cache_cap_gib 必须在 0..=4096（现在是 {}）",
            s.cache_cap_gib
        ));
    }
    if s.build_volume_gib == 0 || s.build_volume_gib > 1024 {
        return Err(format!(
            "storage.build_volume_gib 必须在 1..=1024（现在是 {}）",
            s.build_volume_gib
        ));
    }
    if s.cache_keep_days > 3650 {
        return Err(format!(
            "storage.cache_keep_days 必须在 0..=3650（现在是 {}）",
            s.cache_keep_days
        ));
    }
    if s.min_free_gib > 1024 {
        return Err(format!(
            "storage.min_free_gib 必须在 0..=1024（现在是 {}）",
            s.min_free_gib
        ));
    }
    if s.log_keep_days > 3650 {
        return Err(format!(
            "storage.log_keep_days 必须在 0..=3650（现在是 {}）",
            s.log_keep_days
        ));
    }
    Ok(())
}

/// 目的：压缩两个百分比的硬范围（0..=100）；不校验两者大小关系。
pub fn validate_compact_percents(app: &AppSettings) -> Result<(), String> {
    if app.compact_at_percent > 100 {
        return Err(format!(
            "compact_at_percent 必须在 0..=100（现在是 {}）",
            app.compact_at_percent
        ));
    }
    if app.compact_keep_percent > 100 {
        return Err(format!(
            "compact_keep_percent 必须在 0..=100（现在是 {}）",
            app.compact_keep_percent
        ));
    }
    Ok(())
}

/// 目的：请求留存条数的硬范围（0 = 关闭；上限与记录器同源）。
pub fn validate_prompt_history(app: &AppSettings) -> Result<(), String> {
    if app.prompt_history > crate::units::business::llm::api::MAX_PROMPT_HISTORY {
        return Err(format!(
            "prompt_history 必须在 0..={}（现在是 {}）",
            crate::units::business::llm::api::MAX_PROMPT_HISTORY,
            app.prompt_history
        ));
    }
    Ok(())
}

/// 目的：保存设置时的完整校验：百分比范围 + 压缩模型必须已登记。
pub fn validate_compact_settings(
    app: &AppSettings,
    models: &BTreeMap<String, ModelEntry>,
) -> Result<(), String> {
    validate_compact_percents(app)?;
    validate_prompt_history(app)?;
    let id = app.compact_model.trim();
    if !id.is_empty() && !models.contains_key(id) {
        return Err(format!("compact_model 未登记：{}", id));
    }
    Ok(())
}

/// 目的：登记处（providers.yaml + models.yaml + settings.yaml + agents.yaml 的内存合体）。
#[derive(Debug, Default, Clone)]
pub struct Settings {
    pub providers: BTreeMap<String, Provider>,
    pub models: BTreeMap<String, ModelEntry>,
    /// 目的：核心 AI 默认模型 id。
    pub core: Option<String>,
    /// 目的：基本设置。
    pub app: AppSettings,
    /// 目的：用户配置的具名 agent。
    pub agents: crate::units::pure::registry_model::api::Agents,
}

impl Settings {
    /// 目的：模型 id → 成品通道；模型或供应商缺失 = 报错（不猜测回退）。
    pub fn resolve(&self, model_id: &str) -> Result<Channel, String> {
        let m = self
            .models
            .get(model_id)
            .ok_or_else(|| format!("无此模型：{}", model_id))?;
        let p = self
            .providers
            .get(&m.provider)
            .ok_or_else(|| format!("模型 {} 引用的供应商不存在：{}", model_id, m.provider))?;
        // 摊平成通道层的形态（见 `units/business/llm/ports.rs` 的 `Channel`）：
        // 它是**解析结果**，不再嵌 `Provider`——嵌回去会让 `llm → registry` 成环。
        Ok(Channel {
            base_url: p.base_url.clone(),
            api_key: p.api_key.clone(),
            model: m.api_model.clone(),
        })
    }

    /// 目的：某 agent 的工具调用形态：它自己的模型优先，其次核心默认；两者都没有 = native（缺省形态）。
    pub fn tool_mode_for(&self, model: Option<&str>) -> ToolMode {
        model
            .or(self.core.as_deref())
            .and_then(|id| self.models.get(id))
            .map(|m| m.tools)
            .unwrap_or_default()
    }

    /// 目的：核心 AI 默认通道；未设定或解析失败 = 如实报错（不回落、不猜）。
    pub fn core_channel(&self) -> Result<Channel, String> {
        match self.core.as_deref() {
            Some(id) => self
                .resolve(id)
                .map_err(|e| format!("核心默认模型 {} 无法解析：{}", id, e)),
            None if self.models.is_empty() => {
                Err("登记处还没有任何模型：请先登记供应商与模型".to_string())
            }
            None => Err(format!(
                "核心 AI 未设定默认模型（已登记 {} 个模型）：请到「模型与核心默认」设定",
                self.models.len()
            )),
        }
    }

    /// 目的：该模型（缺省用核心默认）引用的供应商 id；解析失败带具体原因。
    pub fn provider_of(&self, model: Option<&str>) -> Result<String, String> {
        let id = match model {
            Some(id) => id.to_string(),
            None => self
                .core
                .clone()
                .ok_or_else(|| "核心 AI 未设定默认模型".to_string())?,
        };
        let m = self
            .models
            .get(&id)
            .ok_or_else(|| format!("无此模型：{}", id))?;
        Ok(m.provider.clone())
    }

    /// 目的：本次调用要用的通道；给了模型就用它，否则用核心默认，失败带具体原因。
    pub fn effective_channel(&self, model: Option<&str>) -> Result<Channel, String> {
        match model {
            Some(id) => self.resolve(id),
            None => self.core_channel(),
        }
    }

    /// 目的：该模型（缺省用核心默认）的上下文窗口；登记为 0 = 用户不填，按兜底值算。
    pub fn context_of(&self, model: Option<&str>) -> u64 {
        model
            .map(|s| s.to_string())
            .or_else(|| self.core.clone())
            .and_then(|id| self.models.get(&id).map(|m| m.context))
            .filter(|c| *c > 0)
            .unwrap_or(DEFAULT_CONTEXT_TOKENS)
    }

    /// 目的：这个模型（`None` = 核心默认）在给定会话档位下要并入请求体的片段；None = 不发任何思考参数。
    /// 约束：显式会话档位优先，其次模型的 `default`；两者都没有 = 不发；显式档位而模型没登记 = 如实报错（不静默降级）。
    pub fn thinking_fragment(
        &self,
        model: Option<&str>,
        level: Option<&str>,
    ) -> Result<Option<serde_json::Value>, String> {
        let id = match model.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => match self.core.clone() {
                Some(c) => c,
                None => return Ok(None),
            },
        };
        let Some(entry) = self.models.get(&id) else {
            return Ok(None);
        };
        let chosen = match level.map(str::trim).filter(|l| !l.is_empty()) {
            Some(l) => Some(l.to_string()),
            None => entry
                .thinking
                .default
                .clone()
                .filter(|d| !d.trim().is_empty()),
        };
        let Some(chosen) = chosen else {
            return Ok(None);
        };
        let raw = entry.thinking.levels.get(&chosen).ok_or_else(|| {
            let known = if entry.thinking.levels.is_empty() {
                "该模型未登记任何思考档位".to_string()
            } else {
                format!(
                    "已登记：{}",
                    entry
                        .thinking
                        .levels
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" / ")
                )
            };
            format!("模型 {} 未登记思考档位 {}（{}）", id, chosen, known)
        })?;
        let frag = thinking_fragment(raw)
            .map_err(|e| format!("模型 {} 的思考档位 {} 映射非法：{}", id, chosen, e))?;
        if frag.as_object().map(|o| o.is_empty()).unwrap_or(true) {
            Ok(None)
        } else {
            Ok(Some(frag))
        }
    }

    /// 目的：这个模型（`None` = 核心默认）支持这一档吗（会话切换前的可用性判据）。
    pub fn thinking_supports(&self, model: Option<&str>, level: &str) -> bool {
        let id = match model.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => match self.core.clone() {
                Some(c) => c,
                None => return false,
            },
        };
        self.models
            .get(&id)
            .map(|m| m.thinking.levels.contains_key(level))
            .unwrap_or(false)
    }

    /// 目的：供应商展示视图（永不携带密钥）。
    pub fn provider_views(&self) -> Vec<ProviderView> {
        self.providers
            .iter()
            .map(|(id, p)| ProviderView {
                id: id.clone(),
                base_url: p.base_url.clone(),
            })
            .collect()
    }

    /// 目的：模型展示视图（含「是否核心默认」）。
    pub fn model_views(&self) -> Vec<ModelView> {
        self.models
            .iter()
            .map(|(id, m)| ModelView {
                id: id.clone(),
                name: m.name.clone(),
                api_model: m.api_model.clone(),
                provider: m.provider.clone(),
                note: m.note.clone(),
                tools: m.tools,
                context: m.context,
                thinking: ModelThinkingView {
                    default: m.thinking.default.clone(),
                    levels: m.thinking.levels.clone(),
                },
                is_core: self.core.as_deref() == Some(id.as_str()),
            })
            .collect()
    }
}
