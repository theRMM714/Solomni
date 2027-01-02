//! 目的：agent 的存档形态——登记处里具名能力组合的纯值模型。
//! 管：Agent / AgentView / AgentMeta / AgentDraft 与名单 DTO；名字校验与保留名检查；名录视图与按名点名；列表文案。
//! 不管：落盘（在 catalog 的 detail/yaml_settings.rs）；名单落地与唯一实例命名（在 catalog 的 domain/picks.rs）；登记处用例（在 catalog 的 service.rs）。
//! 联动：会话名单、登记处、runtime 与呈现层都经 registry_model::api 取这些形状。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 目的：会话里的一个 agent 实例记录——会话名单的唯一形状（R15）：登记处视图经
///   `agent_meta` 转换，代理建会话与核心点名都复用它。归登记处所有：agent 的身份来自登记处，
///   会话只持有快照并与会话一起走（方向是 session → registry，不是反过来）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentMeta {
    /// 目的：实例名（重名时已加 -2/-3；也是其沙箱目录名）。
    pub name: String,
    /// 目的：是否临时 agent（不来自 agents.yaml）。
    #[serde(default)]
    pub transient: bool,
    pub modules: Vec<String>,
    /// 目的：该 agent 挂的核心级 MCP 连接 id（按名字引用连接登记处；工具面为 `<连接>.<工具>`）。
    #[serde(default)]
    pub connections: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// 目的：人设 / 身份（建会话时从登记处或临时声明里快照；之后与会话一起走）。
    #[serde(default)]
    pub chara: String,
}
impl AgentMeta {
    /// 目的：会话名单里一个 agent 实例的**唯一**构造口径：名字与身份去首尾空白、模块保序去重、空模型归一成 `None`。
    /// 参数：`transient` 由调用方定——它表达"这份名单来自 agents.yaml 还是本次临时声明"，本函数不猜。
    /// 约束：只做规整；名字合法性见 `validate_name`，模型在不在册归登记处判定。
    pub fn normalized(
        name: impl Into<String>,
        modules: Vec<String>,
        model: Option<String>,
        chara: impl Into<String>,
        transient: bool,
    ) -> AgentMeta {
        AgentMeta::with_connections(name, modules, Vec::new(), model, chara, transient)
    }

    /// 目的：带 MCP 连接成员的唯一构造口径；模块与连接都保序去重、去首尾空白、丢空项。
    pub fn with_connections(
        name: impl Into<String>,
        modules: Vec<String>,
        connections: Vec<String>,
        model: Option<String>,
        chara: impl Into<String>,
        transient: bool,
    ) -> AgentMeta {
        let mut unique: Vec<String> = Vec::with_capacity(modules.len());
        for m in modules {
            let id = m.trim().to_string();
            if !id.is_empty() && !unique.contains(&id) {
                unique.push(id);
            }
        }
        let mut links: Vec<String> = Vec::with_capacity(connections.len());
        for connection in connections {
            let id = connection.trim().to_string();
            if !id.is_empty() && !links.contains(&id) {
                links.push(id);
            }
        }
        AgentMeta {
            name: name.into().trim().to_string(),
            transient,
            modules: unique,
            connections: links,
            model: model
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty()),
            chara: chara.into().trim().to_string(),
        }
    }
}

/// 目的：一个具名 agent。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// 目的：该 agent 的成员模块（能力）。
    pub modules: Vec<String>,
    /// 目的：该 agent 挂的核心级 MCP 连接 id（工具按 `<连接>.<工具>` 暴露）。
    #[serde(default)]
    pub connections: Vec<String>,
    /// 目的：默认模型（模型 id）；None = 用核心默认。
    #[serde(default)]
    pub model: Option<String>,
    /// 目的：一句话说明（给用户看）。
    #[serde(default)]
    pub note: String,
    /// 目的：人设 / 身份（给模型看）：进入这个 agent 的身份提示词；可选、可多行。
    #[serde(default)]
    pub chara: String,
    /// 目的：用户加入的系统工具（完整清单，不继承内置基座）；空 = 不开放任何系统工具。
    #[serde(default)]
    pub tools: Vec<String>,
}

/// 目的：agent 登记处（agents.yaml 的内存形态）。
pub type Agents = BTreeMap<String, Agent>;

/// 目的：用户 agent 可选的一条系统工具：来自 `commands.yaml` 的 `agent: true` 声明。
#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentToolView {
    pub id: String,
    pub group: String,
    pub brief: String,
}

/// 目的：展示视图。
#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentView {
    pub name: String,
    pub modules: Vec<String>,
    /// 目的：该 agent 挂的核心级 MCP 连接 id；内置预设为空。
    #[serde(default)]
    pub connections: Vec<String>,
    pub model: Option<String>,
    pub note: String,
    pub chara: String,
    /// 目的：该 agent 的工具面；用户 agent 是保存的完整清单（空 = 没有系统工具），内置预设来自自身声明。
    #[serde(default)]
    pub tools: Vec<String>,
    /// 目的：是不是随包只读的内置预设（不可改、不可删）。
    #[serde(default)]
    pub builtin: bool,
}

/// 目的：登记处视图 → 会话里的 agent 实例（`transient=false`）。**唯一**的转换口径：
///   点名建工作与「无参 = 全部」两条路都经这里，不在调用方各写一份同形转换（R15）。
pub fn agent_meta(v: &AgentView) -> AgentMeta {
    AgentMeta::with_connections(
        v.name.clone(),
        v.modules.clone(),
        v.connections.clone(),
        v.model.clone(),
        v.chara.clone(),
        false,
    )
}

/// 目的：一个内置 agent 预设（随包只读资源）。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AgentPreset {
    /// 目的：预设 id（CLI / 落盘用，如 standard / proxy）。
    pub id: String,
    /// 目的：显示名。
    #[serde(default)]
    pub name: String,
    /// 目的：一句话说明（给用户看）。
    #[serde(default)]
    pub note: String,
    /// 目的：人设 / 身份（给模型看）。
    #[serde(default)]
    pub chara: String,
    /// 目的：固定模块名单（内置预设通常为空）。
    #[serde(default)]
    pub modules: Vec<String>,
    /// 目的：默认模型（None = 核心默认）。
    #[serde(default)]
    pub model: Option<String>,
    /// 目的：该预设的工具面。
    #[serde(default)]
    pub tools: Vec<String>,
}

/// 目的：内置 agent 预设表（`agents/presets.yaml` 的顶层形状）。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AgentPresets {
    /// 目的：内联临时 agent 使用的标准基座预设 id（用户 agent 的 tools 不继承它）。
    pub base: String,
    /// 目的：全部内置预设。
    pub presets: Vec<AgentPreset>,
}

impl AgentPresets {
    /// 目的：按 id 取一个内置预设。
    pub fn get(&self, id: &str) -> Option<&AgentPreset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// 目的：内联临时 agent 使用的标准基座预设。
    pub fn base(&self) -> Option<&AgentPreset> {
        self.get(&self.base)
    }

    /// 目的：内联临时 agent 的工具面（基座预设）；用户 agent 不继承它。
    pub fn base_tools(&self) -> Vec<String> {
        self.base().map(|p| p.tools.clone()).unwrap_or_default()
    }

    /// 目的：内置预设的展示视图。
    pub fn view(&self, p: &AgentPreset) -> AgentView {
        AgentView {
            name: p.id.clone(),
            modules: p.modules.clone(),
            connections: Vec::new(),
            model: p.model.clone(),
            note: if p.note.trim().is_empty() {
                p.name.clone()
            } else {
                p.note.clone()
            },
            chara: p.chara.clone(),
            tools: p.tools.clone(),
            builtin: true,
        }
    }

    /// 目的：全部内置预设的视图。
    pub fn views(&self) -> Vec<AgentView> {
        self.presets.iter().map(|p| self.view(p)).collect()
    }

    /// 目的：装配期校验：预设非空、id 唯一且无空白、base 存在且工具面非空。
    pub fn validate(&self) -> Result<(), String> {
        if self.presets.is_empty() {
            return Err("内置 agent 预设表是空的（agents/presets.yaml）".to_string());
        }
        let mut seen: Vec<&str> = Vec::new();
        for p in &self.presets {
            if p.id.trim().is_empty() {
                return Err("内置 agent 预设 id 是空的（agents/presets.yaml）".to_string());
            }
            if p.id.chars().any(char::is_whitespace) {
                return Err(format!(
                    "内置 agent 预设 id 不能含空白：{}（agents/presets.yaml）",
                    p.id
                ));
            }
            if seen.contains(&p.id.as_str()) {
                return Err(format!(
                    "内置 agent 预设重复：{}（agents/presets.yaml）",
                    p.id
                ));
            }
            if p.tools.is_empty() {
                return Err(format!(
                    "内置 agent 预设没有工具面：{}（agents/presets.yaml）",
                    p.id
                ));
            }
            seen.push(&p.id);
        }
        if self.base.trim().is_empty() || self.get(&self.base).is_none() {
            return Err(format!(
                "内置 agent 预设的 base 不存在：{}（agents/presets.yaml）",
                self.base
            ));
        }
        Ok(())
    }
}

/// 目的：保存 agent 的入参（用户给的定义）。
#[derive(Debug, Clone)]
pub struct AgentDraft {
    pub name: String,
    pub modules: Vec<String>,
    /// 目的：该 agent 选定的核心级 MCP 连接成员（按存在性与命名冲突校验后保存）。
    pub connections: Vec<String>,
    pub model: String,
    pub note: String,
    pub chara: String,
    /// 目的：用户选定的系统工具完整清单（可以含空，表示不开放系统工具）。
    pub tools: Vec<String>,
}

/// 目的：agent 名即将成为目录名（工作区 `trees/<树>/` 下的私沙）：非空、不含路径分隔符与 Windows 非法字符、不是保留名。
///   规则本身是内核的名字契约（`kernel::api::name::validate_dir_name`），这里只补主语。
pub fn validate_name(name: &str) -> Result<(), String> {
    crate::kernel::api::name::validate_dir_name(name, "agent 名")
}

/// 目的：目录保留名校验：这些名字由落盘布局固定占用（工作区盘的 `work/`、`.work/` 与会话盘的 `children/` 等），
///    agent 实例名不得占用。名单由布局所有者（workspace / conversation::session）的 `reserved_agent_names` 归还，不在代码里硬编码。
///    大小写不敏感：Windows 的文件系统本来就不区分。
pub fn check_reserved(name: &str, reserved: &[String]) -> Result<(), String> {
    if reserved.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(format!(
            "agent 名是目录保留名（{}）：换一个名字（它会与工作区固定目录撞路径）",
            name
        ));
    }
    Ok(())
}

/// 目的：登记处全部 agent 的视图（空登记处不是错误——调用方据此给引导）。
pub fn views(agents: &Agents) -> Vec<AgentView> {
    agents
        .iter()
        .map(|(name, a)| AgentView {
            name: name.clone(),
            modules: a.modules.clone(),
            connections: a.connections.clone(),
            model: a.model.clone(),
            note: a.note.clone(),
            chara: a.chara.clone(),
            tools: a.tools.clone(),
            builtin: false,
        })
        .collect()
}
