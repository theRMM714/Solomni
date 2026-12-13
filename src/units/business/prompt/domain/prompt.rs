//! 目的：提示词册的内存形态与 {{key}} 占位渲染（纯逻辑）。
//! 管：render 占位替换；merge_book 合并册子；Segment / CoreTexts 与各参与者位提示词结构；缺键 / 缺变量报错。
//! 不管：册子从哪加载（在 prompt/ports.rs 与 detail/yaml_prompts.rs）；`@` 引用改写（在 domain/refs.rs）。
//! 联动：被 api.rs 重导出 Segment / Vars；service.rs 实现 Prompt 并调用 render / merge_book；提示词文本由 detail/yaml_prompts.rs 提供。

use serde::Deserialize;

/// 目的：渲染时的变量表。
pub type Vars<'a> = &'a [(&'a str, String)];

/// 目的：渲染单段提示词：替换 {{name}}；遇到未提供的变量 = 错误（如实，不静默）。
pub fn render(template: &str, vars: Vars) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'{'
            && let Some(end_rel) = template[i + 2..].find("}}")
        {
            let key = template[i + 2..i + 2 + end_rel].trim();
            let value = vars
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
                .ok_or_else(|| format!("提示词变量缺失：{}", key))?;
            out.push_str(&value);
            i += 2 + end_rel + 2;
            continue;
        }
        // 字面 {{（非占位）按原样保留；JSON 示例中的花括号不受影响（单括号）。
        let ch_len = template[i..]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
        out.push_str(&template[i..i + ch_len]);
        i += ch_len;
    }
    Ok(out)
}

/// 目的：装配输入的**内存形态**：**只有提示词文本**（`prompts/`）。
///    工具总表与机制参与者位是**另一个单元的东西**（`systools/` 与 `session/domain/mechanism.rs`）：
///    挂进这里就等于让提示词单元反过来依赖工具单元，两边成环。
///    **持有者只有本单元**（`service.rs` 一处，R4）。运行时回执与清单行归各产生它们的代码，
///    不再从这里共享；这里只有提示词段。
#[derive(Debug, Clone)]
pub struct Prompts {
    /// 目的：按名字取的那些段。**布局只有本单元知道**。
    pub(crate) core: CoreTexts,
}

/// 目的：**一段核心提示词的名字**：别的单元按名字取段，不点册子内部结构。
///    加/改一段提示词的步骤因此固定成两步：`prompts/` 里加键 → 这里加一个变体（缺了编译不过）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    ChatProtocol,
    DiscussOpener,
    DiscussStep,
    DiscussAutonomyNote,
    SynthesizeSystem,
    SynthesizeUser,
    /// 讨论收敛后写总结：核心代理的一次普通生成（讨论段的产物）。
    SummarizeSystem,
    /// 讨论全文是唯一变量（transcript）。
    SummarizeUser,
    ExecuteUser,
    ReviewSystem,
    ReviewUser,
    NodeReviewSystem,
    NodeReviewUser,
    SlateSystem,
    SlateUser,
    SlateModeSingle,
    SlateModeCollab,
    VerdictSystem,
    VerdictUser,
    /// 核心代理（proxy）的身份提示词：在用户授予的任务级授权范围内代用户决定与转达。
    ProxySystem,
    AgentSystem,
    /// 目的：agent 的人设块（只有登记了人设时才渲染；空人设不产生空标题）。
    AgentChara,
    ToolCallingEnvelope,
    ToolCallingNative,
    ToolCallingShellOnly,
    PatchGuide,
    /// 目的：原生通道里补丁正文怎么传（写进 patch 的 body 参数）。与信封传输段互斥。
    PatchTransportNative,
    /// 目的：信封通道里补丁正文怎么传（信封之后原样跟文本）。与原生传输段互斥。
    PatchTransportEnvelope,
    /// 目的：所有模块共用的规矩（路径写法 / 产物发布 / userdata 边界）；只在有模块时注入一次。
    ModuleRules,
    /// 路径写法的唯一说明（env_block 把它插进每个环境块）。
    PathRules,
    /// 本回合工具说明块的标题（变量：tools）。
    ToolsThisTurn,
    /// 压缩回合给模型的指令。
    CompactPrompt,
    /// 讨论轮次里“上一轮没表态”的提醒。
    DiscussReminder,
    ModuleToolParamsHeader,
}

/// 目的：把册子的多个文件合并成内存形态：各文件的**顶层键**合并后就是 `core:` 的内容。
/// 参数：`docs` = 每个文件一份 YAML 文本。
///    **别的单元不按字段路径读册子**：它们按名字取一段（`Prompt::text` / `Prompt::render`）。
///    所以"文件怎么分"与"某一段落在结构体的哪一格"都只有本单元知道——改版式不再牵动别的单元。
///    三条如实报错（不静默）：**键在两个文件里重复**（拆分时最可能犯的错）、**缺键**、**类型不对**。
pub fn merge_book(docs: &[String]) -> Result<Prompts, String> {
    let mut merged = yaml_serde::Mapping::new();
    for doc in docs {
        let value: yaml_serde::Value =
            yaml_serde::from_str(doc).map_err(|e| format!("提示词册非法：{}", e))?;
        let map = match value {
            yaml_serde::Value::Mapping(m) => m,
            _ => return Err("提示词册非法：每个文件的最外层必须是一张键表".to_string()),
        };
        for (key, value) in map {
            if merged.insert(key.clone(), value).is_some() {
                return Err(format!("提示词册非法：键 {:?} 在两个文件里重复", key));
            }
        }
    }
    // 剩下的键就是"核心段"（`core:` 的内容）。
    let core: CoreTexts = yaml_serde::from_value(yaml_serde::Value::Mapping(merged))
        .map_err(|e| format!("提示词册缺键或类型不对：{}", e))?;
    // 环境册自检：条件只许用闭集里的轴与取值；必需的平台组合一份都不能少（不静默漏发一份环境）。
    for (label, blocks) in [("envs", &core.envs), ("env_shared", &core.env_shared)] {
        for e in blocks.iter() {
            for (key, values) in [
                ("sandbox", &e.when.sandbox),
                ("os", &e.when.os),
                ("shared", &e.when.shared),
                ("channel", &e.when.channel),
                ("modules", &e.when.modules),
            ] {
                for v in values {
                    if !closed(key).iter().any(|x| x == v) {
                        return Err(format!(
                            "环境册非法：{} 的 when.{} 取值不在闭集里：{}（{:?}）",
                            label,
                            key,
                            v,
                            closed(key)
                        ));
                    }
                }
            }
        }
    }
    for e in &core.envs {
        if e.when.sandbox.is_empty() || e.when.os.is_empty() {
            return Err(
                "环境册非法：envs 的每条都要写 when.sandbox 与 when.os（共享区模式写在 env_shared）"
                    .to_string(),
            );
        }
    }
    for (sandbox, os) in REQUIRED_ENVS {
        if !core
            .envs
            .iter()
            .any(|e| hit(&e.when.sandbox, sandbox) && hit(&e.when.os, os))
        {
            return Err(format!(
                "环境册非法：{} 的 {} 没有对应的工作环境",
                sandbox, os
            ));
        }
    }
    Ok(Prompts { core })
}

#[derive(Debug, Clone, Deserialize)]
pub struct CoreTexts {
    /// 目的：**机制说明册**：每条按适用参与者位分发，见 `mechanisms_for`。
    ///    AI 不知道机制就只会写散文——所以哪个参与者位拿哪一段，是**数据**，不是代码分支。
    pub mechanisms: Vec<Mechanism>,
    pub chat_protocol: String,
    pub discuss: DiscussPrompts,
    pub synthesize: SynthPrompts,
    /// 目的：讨论收敛后由核心代理写总结（讨论段的产物，执行段的需求）。
    pub summarize: SummarizePrompts,
    pub execute: ExecutePrompts,
    pub review: ReviewPrompts,
    /// 目的：节点级验收（任务链：逐节点核对当前目标）。
    pub node_review: NodeReviewPrompts,
    pub slate: SlatePrompts,
    /// 目的：判定用户对裁决的回应是否明确到可以开工/放行。
    pub verdict: VerdictPrompts,
    /// 目的：核心代理（proxy）的身份提示词。
    pub proxy: ProxyPrompts,
    /// 目的：一个 agent 的职责提示词（由它的模块合成为一份能力包）。
    pub agent: AgentPrompts,
    /// 目的：工具调用约定：手写信封（envelope 形态）。
    pub tool_calling_envelope: String,
    /// 目的：工具调用约定：原生工具调用（standard 形态）；与信封互斥。
    pub tool_calling_native: String,
    /// 目的：工具调用约定：只给命令行执行工具（shell-only 形态）；其余走 CLI。
    pub tool_calling_shell_only: String,
    /// 目的：**工作环境册**：平台事实（每条按 `when` 的 sandbox × os 命中，见 `env_for`）；变量 work_name / agent / work_root / sandbox_root / module_roots。
    pub envs: Vec<EnvBlock>,
    /// 目的：**共享区模式片段**：按 `when.shared` 命中后接在平台块之后（单树直写 / 主副本只读各一条事实）。
    pub env_shared: Vec<EnvBlock>,
    /// 目的：patch 的补丁语法（模型侧）；变量：work_root, sandbox_root。传输方式由下面两段按通道选。
    pub patch_guide: String,
    /// 目的：原生通道的补丁传输说明（补丁正文写进 body 参数）。
    pub patch_transport_native: String,
    /// 目的：信封通道的补丁传输说明（信封之后原样跟补丁正文）。
    pub patch_transport_envelope: String,
    /// 目的：模块共用的路径、发布与 userdata 规矩；只在身份块含模块时注入一次。
    pub module_rules: String,
    /// 目的：路径写法的唯一说明；变量：sandbox_root。
    pub path_rules: String,
    /// 目的：本回合工具说明块的标题；变量：tools。
    pub tools_this_turn: String,
    /// 目的：压缩回合给模型的指令。
    pub compact_prompt: String,
    /// 目的：讨论轮次里“上一轮没表态”的提醒。
    pub discuss_reminder: String,
    /// 目的：模块工具参数段的小标题（module_tool_params 的取值）。
    pub module_tool_params_header: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscussPrompts {
    /// 目的：opener 变量：protocol, task
    pub opener: String,
    /// 目的：step 变量：transcript
    pub step: String,
    pub autonomy_note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VerdictPrompts {
    pub system: String,
    /// 目的：user 变量：kind, payload, text
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SynthPrompts {
    pub system: String,
    /// 目的：user 变量：transcript
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SummarizePrompts {
    pub system: String,
    /// 目的：user 变量：transcript
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProxyPrompts {
    /// 目的：核心代理的身份提示词（能用哪些工具由机制参与者位按回合注入，不在这里列清单）。
    pub system: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExecutePrompts {
    /// 目的：user 变量：tasks
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReviewPrompts {
    pub system: String,
    /// 目的：user 变量：plan, reports
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NodeReviewPrompts {
    pub system: String,
    /// 目的：user 变量：nodes
    pub user: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SlatePrompts {
    pub system: String,
    /// 目的：user 变量：mode, agents, modules, models, task
    pub user: String,
    /// 目的：形态描述（{{mode}} 的取值）：单 agent。
    pub mode_single: String,
    /// 目的：形态描述（{{mode}} 的取值）：协作。
    pub mode_collab: String,
}

/// 目的：条件片段的判定轴（闭集）：键是事实轴，值是允许的取值——**键间全部命中、同键多值任一命中**。
/// 约束：未知键由反序列化直接拒绝（拼错会静默少一段，所以不放过）；取值由 `merge_book` 按闭集校验。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    /// 目的：执行环境档：`host`（本机）/ `vm`（虚拟机里的 guest）。
    #[serde(default, deserialize_with = "one_or_many")]
    pub sandbox: Vec<String>,
    /// 目的：模型照着写路径的操作系统：`linux` / `windows` / `macos`。
    #[serde(default, deserialize_with = "one_or_many")]
    pub os: Vec<String>,
    /// 目的：共享区模式：`direct`（单树直写）/ `versioned`（主副本只读 + 工作台工具）。
    #[serde(default, deserialize_with = "one_or_many")]
    pub shared: Vec<String>,
    /// 目的：工具调用通道：`native` / `envelope`。
    #[serde(default, deserialize_with = "one_or_many")]
    pub channel: Vec<String>,
    /// 目的：这些工具 id **全部**在这一回合的可调面里时才成立（判据是面，不是总表）。
    #[serde(default, deserialize_with = "one_or_many")]
    pub has_tool: Vec<String>,
    /// 目的：模块档：`none`（没有成员模块）/ `some`（至少一个）。
    #[serde(default, deserialize_with = "one_or_many")]
    pub modules: Vec<String>,
}

/// 目的：一条工作环境/共享区说明：`when` 命中就注入（见 `CoreTexts::env_for`）。
#[derive(Debug, Clone, Deserialize)]
pub struct EnvBlock {
    #[serde(default)]
    pub when: When,
    pub text: String,
}

/// 目的：渲染一次工作环境块要的**事实**：平台、共享区模式、通道、模块与这一回合的可调面。
/// 约束：只由调用方按真实事实填（`sandbox` 用 `assert` 式的闭集写法），不在这里推断。
#[derive(Debug, Clone, Copy)]
pub struct EnvFacts<'a> {
    /// 目的：`host` 或 `vm`。
    pub sandbox: &'a str,
    /// 目的：模型照着写路径的操作系统。
    pub os: &'a str,
    /// 目的：`direct` 或 `versioned`。
    pub shared: &'a str,
    /// 目的：`native` 或 `envelope`。
    pub channel: &'a str,
    /// 目的：这一回合的可调面（`has_tool` 的判据）。
    pub tools: &'a [String],
    /// 目的：这个回合有没有成员模块。
    pub modules: bool,
}

impl When {
    /// 目的：这条条件在给定事实上是否成立（键间与、同键或）。
    pub fn matches(&self, f: &EnvFacts<'_>) -> bool {
        hit(&self.sandbox, f.sandbox)
            && hit(&self.os, f.os)
            && hit(&self.shared, f.shared)
            && hit(&self.channel, f.channel)
            && hit(&self.modules, if f.modules { "some" } else { "none" })
            && self
                .has_tool
                .iter()
                .all(|id| f.tools.iter().any(|t| t == id))
    }
}

/// 目的：同键多值任一命中；键没写 = 不限制。
fn hit(list: &[String], value: &str) -> bool {
    list.is_empty() || list.iter().any(|x| x == value)
}

/// 目的：`when` 的取值既可以写一个标量也可以写列表（列表 = 任一命中）。
fn one_or_many<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(s) => vec![s],
        OneOrMany::Many(v) => v,
    })
}

/// 目的：工作环境册必须覆盖的平台组合（本机三平台 + 虚拟机三种 guest os）——漏一份就是装配错误。
pub const REQUIRED_ENVS: &[(&str, &str)] = &[
    ("host", "linux"),
    ("host", "windows"),
    ("host", "macos"),
    ("vm", "linux"),
    ("vm", "macos"),
    ("vm", "windows"),
];

/// 目的：`when` 的闭集取值表：取值写错就是装配错误，不静默少一段。
fn closed(key: &str) -> &'static [&'static str] {
    match key {
        "sandbox" => &["host", "vm"],
        "os" => &["linux", "windows", "macos"],
        "shared" => &["direct", "versioned"],
        "channel" => &["native", "envelope"],
        "modules" => &["none", "some"],
        _ => &[],
    }
}

/// 目的：一条机制说明：**适用参与者位对上**就注入（见 `CoreTexts::mechanisms_for`）。
#[derive(Debug, Clone, Deserialize)]
pub struct Mechanism {
    /// 目的：适用参与者位（必须是已登记的参与者位——悬空引用由装配期 `mechanism::problems()` 挡下）。
    pub seats: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentPrompts {
    /// 目的：system 变量：agent, chara_block, modules, mechanism, env, tool_calling
    pub system: String,
    /// 目的：人设块模板；变量 chara（只有人设非空时才渲染并插入 system 的 chara_block）。
    pub chara: String,
}

impl CoreTexts {
    /// 目的：按**参与者位**取这个回合的机制说明：只拿适用参与者位匹配的条目，
    ///    按册子里的声明顺序拼接（一条都没配 = 空串）。对应关系全部写在 YAML 里，这里只做匹配。
    pub fn mechanisms_for(&self, seat: &str) -> String {
        self.mechanisms
            .iter()
            .filter(|m| m.seats.iter().any(|s| s == seat))
            .map(|m| m.text.trim().to_string())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// 目的：按事实取工作环境块：平台块在前、共享区模式片段在后，只拿命中的条目（装载时校验必需组合覆盖）。
    pub fn env_for(&self, facts: &EnvFacts<'_>) -> String {
        self.envs
            .iter()
            .chain(self.env_shared.iter())
            .filter(|e| e.when.matches(facts))
            .map(|e| e.text.trim().to_string())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// 目的：**按名字取一段原文**：册子的布局只在这里露面（新加一段 = 这里加一支 match）。
    pub fn segment(&self, seg: Segment) -> &str {
        match seg {
            Segment::ChatProtocol => &self.chat_protocol,
            Segment::DiscussOpener => &self.discuss.opener,
            Segment::DiscussStep => &self.discuss.step,
            Segment::DiscussAutonomyNote => &self.discuss.autonomy_note,
            Segment::SynthesizeSystem => &self.synthesize.system,
            Segment::SynthesizeUser => &self.synthesize.user,
            Segment::SummarizeSystem => &self.summarize.system,
            Segment::SummarizeUser => &self.summarize.user,
            Segment::ExecuteUser => &self.execute.user,
            Segment::ReviewSystem => &self.review.system,
            Segment::ReviewUser => &self.review.user,
            Segment::NodeReviewSystem => &self.node_review.system,
            Segment::NodeReviewUser => &self.node_review.user,
            Segment::SlateSystem => &self.slate.system,
            Segment::SlateUser => &self.slate.user,
            Segment::SlateModeSingle => &self.slate.mode_single,
            Segment::SlateModeCollab => &self.slate.mode_collab,
            Segment::VerdictSystem => &self.verdict.system,
            Segment::VerdictUser => &self.verdict.user,
            Segment::ProxySystem => &self.proxy.system,
            Segment::AgentSystem => &self.agent.system,
            Segment::AgentChara => &self.agent.chara,
            Segment::ToolCallingEnvelope => &self.tool_calling_envelope,
            Segment::ToolCallingNative => &self.tool_calling_native,
            Segment::ToolCallingShellOnly => &self.tool_calling_shell_only,
            Segment::PatchGuide => &self.patch_guide,
            Segment::PatchTransportNative => &self.patch_transport_native,
            Segment::PatchTransportEnvelope => &self.patch_transport_envelope,
            Segment::ModuleRules => &self.module_rules,
            Segment::PathRules => &self.path_rules,
            Segment::ToolsThisTurn => &self.tools_this_turn,
            Segment::CompactPrompt => &self.compact_prompt,
            Segment::DiscussReminder => &self.discuss_reminder,
            Segment::ModuleToolParamsHeader => &self.module_tool_params_header,
        }
    }
}
