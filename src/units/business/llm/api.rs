//! 目的：llm 单元的入站面——其它单元与呈现层只准用这里（不许碰 domain / ports）。
//! 管：重导出信封与回执类型，定义协议词汇（Chat / BoxedChat / Msg / Completion / Chunk / ToolCall / ToolDecl / Channel / LlmOpts / CompleteOpts / ProbeOutcome / ShapeCheck / ShapeCandidate / ShapeResult / ShapeReport）与 Llm 用例面。
//! 不管：信封解析与回执装配（在 domain）；出站端口的定义（在 ports）；适配器装配（在组合根）。
//! 联动：runtime、其它单元与呈现层都经这里会话；实现见 service.rs；出站端口只由 service 持有（R12）。

/// 目的：单次模型调用的默认总预算（秒）——登记处的设置项与出站调用共用这一份。
pub const DEFAULT_LLM_TIMEOUT_SECS: u64 = 300;

#[cfg(test)]
pub use crate::units::business::llm::domain::cancel::cancel_flag;
pub use crate::units::business::llm::domain::cancel::cancel_flag_ref;
pub use crate::units::business::llm::domain::envelope::{Malformed, Tail, ToolInvoke, parse};
pub use crate::units::business::llm::domain::malformed::malformed_report;
pub use crate::units::business::llm::prompt_log::{
    DEFAULT_LIMIT as DEFAULT_PROMPT_HISTORY, MAX_LIMIT as MAX_PROMPT_HISTORY, PromptHistoryList,
    PromptRecord,
};

/// 目的：一种探测形状的**判据组**——决定「第二判据」是什么。
/// 约束：一类判据只配一种「怎么算成立」，不得复用别组的判据（否则报告会把「端点收下了」
///    说成「模型调得动」）。形状与判据的对应由协议实现给出（见 `detail/protocol`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeCheck {
    /// 目的：回放历史类——回答带回工具结果里的本次编号 = 真把这段历史读进去了。
    History,
    /// 目的：声明可调用类——响应里出现指向目标工具的**结构化** `tool_calls` = 这一形状真调得动。
    /// 约束：正文里提到工具名不算——那正是「只在正文声明」的失败形态（它会去调别的已声明工具）。
    Callable,
    /// 目的：配对容忍类——只报端点收不收，没有第二判据（悬挂调用 / 孤儿结果这类协议形状）。
    Pairing,
}

/// 目的：一种"探测形状"的结论：**收了没有**（HTTP 层）+ **第二判据成立没有**（含义由 `check` 定）
///    + 供应商原话或响应片段。事实，不是猜测。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShapeResult {
    pub name: String,
    /// 目的：这一形状的判据组；呈现层据此决定这条结论怎么说。
    pub check: ShapeCheck,
    pub accepted: bool,
    /// 目的：第二判据是否成立；`None` = 这一判据组没有第二判据（`Pairing`）。
    /// 约束：`accepted = false` 时一律 `None`——没收下就谈不上第二判据，不许写成「成立」。
    pub second: Option<bool>,
    pub detail: String,
}

/// 目的：发送形状探测报告：形状按探测顺序排列，第一项是基线（现在线上真在用的形状）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShapeReport {
    pub shapes: Vec<ShapeResult>,
}

/// 目的：成品通道：登记处**解析后的结果**（端点 + 密钥 + 实际模型串），交给通道层建会话；
///    适配层不再做任何选择。**刻意摊平**（不嵌 `registry::Provider`）：嵌回去会让 `llm → registry` 成环。
#[derive(Debug, Clone)]
pub struct Channel {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

/// 目的：流式片段：一次调用的起点 / 正文 / 思维链。
#[derive(Debug, Clone)]
pub enum Chunk {
    /// 每次模型调用的起点：调用方据此重置本轮累积（工具多轮不会糊在一起）。
    Start,
    Text(String),
    Reasoning(String),
}

/// 目的：声明给供应商的一个工具（原生工具调用通道用）：名字 + 说明 + JSON Schema 参数。
///    说明与 Schema 都来自文本层（内置工具在 prompts/、模块工具在 module.yaml），这里只是搬运形态。
#[derive(Debug, Clone)]
pub struct ToolDecl {
    pub name: String,
    pub description: String,
    /// 目的：JSON Schema（由 schema 的声明渲染；模块没声明参数时是"不收参数"的空对象结构）。
    pub parameters: serde_json::Value,
}

/// 目的：一次模型调用的通道参数：**策略在 runtime 定**（都来自全局设置），机制在适配器。
///    一个值一路传下去，而不是把 stream / 预算分别塞进各个函数的参数表——两处各传一份迟早会漏。
#[derive(Debug, Clone, PartialEq)]
pub struct LlmOpts {
    /// 目的：要不要流式（全局设置 `streaming`）：讨论、执行、验收、单 agent 全用它。
    pub stream: bool,
    /// 目的：单次调用总预算（全局设置 `llm_timeout_secs`）。
    pub timeout_secs: u64,
    /// 目的：本轮请求要并入的思考参数片段（None = 不发）；由登记处按"模型 + 会话档位"解析。
    /// 约束：片段不得覆盖请求结构字段（见 `registry_model::api::RESERVED_REQUEST_KEYS`）。
    pub thinking: Option<std::sync::Arc<serde_json::Value>>,
}

impl Default for LlmOpts {
    fn default() -> Self {
        LlmOpts {
            stream: false,
            timeout_secs: DEFAULT_LLM_TIMEOUT_SECS,
            thinking: None,
        }
    }
}

/// 目的：一次调用的取消位——调用方置位，适配器只读（不拿原子本身）。
pub trait Cancelled: Send + Sync {
    /// 目的：这一位现在置位没有。
    fn cancelled(&self) -> bool;
}

/// 目的：一次补全的请求选项——策略在 runtime，机制在适配器。
/// 约束：每轮克隆一份；只换 tools / cancel 槽位，其余照旧。
#[derive(Clone)]
pub struct CompleteOpts<'a> {
    pub stream: bool,
    /// 目的：要声明的工具；None = 本次不声明（手写信封模式，或本轮不需要工具）。
    pub tools: Option<&'a [ToolDecl]>,
    /// 目的：等待首个响应 / 首个数据块的预算（秒）；不是整次流的总时长。
    /// 约束：非流式调用把它当整次调用的上限（那时没有中间的"已收到"可重置）。
    pub timeout_secs: u64,
    /// 目的：用户「停止」的取消位；适配器等待数据块时轮询它，置位即关闭请求。
    pub cancel: Option<std::sync::Arc<dyn Cancelled + 'a>>,
    /// 目的：本轮要合并进请求体的思考参数片段（None = 不发）。
    pub thinking: Option<std::sync::Arc<serde_json::Value>>,
    /// 目的：本次 `messages` 里属于会话历史的若干连续区间（装配时的对话段 + 本回合内追加的
    ///   工具循环段）；只给请求记录折叠用，不进 wire。
    ///   None = 整份都按原样记录（调用方没交装配区间时不去猜边界）。
    pub history: Option<Vec<std::ops::Range<usize>>>,
}

impl<'a> CompleteOpts<'a> {
    /// 目的：本次不声明工具（手写信封模式；测试替身也用它）。
    pub fn plain(stream: bool) -> CompleteOpts<'a> {
        CompleteOpts {
            stream,
            tools: None,
            timeout_secs: DEFAULT_LLM_TIMEOUT_SECS,
            cancel: None,
            thinking: None,
            history: None,
        }
    }

    /// 目的：接上本轮解析好的思考参数片段（登记处给；适配器只负责合并）。
    pub fn with_thinking(
        mut self,
        thinking: Option<std::sync::Arc<serde_json::Value>>,
    ) -> CompleteOpts<'a> {
        self.thinking = thinking;
        self
    }

    /// 目的：带上本次预算（核心按设置给；设置是全局的，见 `AppSettings::llm_timeout_secs`）。
    #[cfg(test)]
    pub fn with_timeout(mut self, secs: u64) -> CompleteOpts<'a> {
        self.timeout_secs = secs;
        self
    }

    /// 目的：接上这次生成的取消位；停止时适配器能立刻关闭在途请求。
    pub fn with_cancel(mut self, cancel: std::sync::Arc<dyn Cancelled + 'a>) -> CompleteOpts<'a> {
        self.cancel = Some(cancel);
        self
    }
}

/// 目的：供应商返回的一次**原生**工具调用。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// 目的：供应商给的调用 id：回结果时必须原样带上（怎么带由协议实现决定）。
    pub id: String,
    pub name: String,
    /// 目的：参数原样（供应商给的是一段 JSON 文本；能不能解析由上层如实报，不在这里猜）。
    pub args_json: String,
}

/// 目的：一次模型会话：收消息列表，回正文 + 供应商给的**结束原因**。
///    stream = 要求供应商流式返回；on 逐片回调（非流式实现不回调）。
///    on 返回 false = 调用方要求中止，实现方必须立即停止读取并返回已产出的正文。
pub trait Chat {
    fn complete(
        &mut self,
        messages: &[Msg],
        opts: CompleteOpts<'_>,
        on: &mut dyn FnMut(Chunk) -> bool,
    ) -> Completion;

    /// 目的：最近一次调用供应商报的 usage（拿不到 = None）：会话据此更新状态栏与压缩判定。
    /// 约束：默认 None——只有真正认识供应商响应的通道实现它；脚本替身按需覆盖。
    fn last_usage(&self) -> Option<TokenUsage> {
        None
    }
}

/// 目的：拥有所有权的会话通道（装箱；会话可跨线程移动，Web 泵线程所需）。
pub type BoxedChat = Box<dyn Chat + Send>;

/// 目的：一条消息的角色。协议无关的四种；各家的 wire 名字由协议实现翻译（见 `ports::Protocol`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    /// 目的：给人看的稳定串（日志、转录与断言都用它，不随协议变）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 目的：日志与测试里按字面比较角色（`m.role == "user"`）；协议实现不许再用字符串比。
impl PartialEq<&str> for Role {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// 目的：一条消息：角色 + 正文 + 这条助手消息发起的调用 + 工具结果回应的调用。
///    `calls` / `answering` 是**协议无关**的表达：它们怎么发上 wire（字段叫什么、形态如何）由协议实现决定；
///    手写信封通道的回复没有调用，两者恒为空，协议实现也就不发这两个字段。
///    回放（重启/回档后重建上下文）与实时必须产出同样的消息——唯一的构造函数见 agentloop 的 `reply_msgs`。
#[derive(Debug, Clone)]
pub struct Msg {
    pub role: Role,
    pub content: String,
    /// 目的：这条助手消息发起了哪些调用（空 = 这次回复没有调用）。
    pub calls: Vec<ToolCall>,
    /// 目的：role = Tool 时它回应的是哪个调用 id（其余角色为空串）。
    pub answering: String,
}

impl Msg {
    pub fn system(content: impl Into<String>) -> Msg {
        Msg::plain(Role::System, content)
    }
    pub fn user(content: impl Into<String>) -> Msg {
        Msg::plain(Role::User, content)
    }
    pub fn assistant(content: impl Into<String>) -> Msg {
        Msg::plain(Role::Assistant, content)
    }
    /// 目的：一次回复的助手消息：正文 + 它发起的**全部**调用（一次回复多个调用就靠它）。
    pub fn assistant_calls(content: impl Into<String>, calls: Vec<ToolCall>) -> Msg {
        Msg {
            calls,
            ..Msg::plain(Role::Assistant, content)
        }
    }
    /// 目的：一条工具结果：回应某个调用 id（协议要求与助手消息里的调用成对出现）。
    pub fn tool(call_id: &str, content: impl Into<String>) -> Msg {
        Msg {
            answering: call_id.to_string(),
            ..Msg::plain(Role::Tool, content)
        }
    }
    fn plain(role: Role, content: impl Into<String>) -> Msg {
        Msg {
            role,
            content: content.into(),
            calls: Vec::new(),
            answering: String::new(),
        }
    }
}

/// 目的：一次调用的 token 用量（供应商回的 usage；拿不到 = None）。
/// 约束：这是**事实**而不是估算；状态栏与自动压缩优先读它，缺了才按字符估。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct TokenUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    /// 目的：输入里命中前缀缓存、按缓存价计费的那部分（供应商没报 = None，不是 0）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<u64>,
    /// 目的：这次写进前缀缓存的输入（供应商没报 = None，不是 0）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation: Option<u64>,
}

impl TokenUsage {
    /// 目的：把供应商可能只给 prompt/completion 的 usage 归一成一份；total 缺失时按两者之和补齐。
    pub fn new(
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: Option<u64>,
    ) -> TokenUsage {
        TokenUsage {
            prompt_tokens,
            completion_tokens,
            total_tokens: total_tokens.unwrap_or(prompt_tokens + completion_tokens),
            cache_read: None,
            cache_creation: None,
        }
    }

    /// 目的：把同一次调用分块上报的两份 usage 并成一份：每个字段取已知的最大值。
    /// 约束：只在**一次调用内**用（流式分块可能只报输入、也可能只报输出）；字段块里没报就不该抹掉已知值。
    pub fn widen(self, other: TokenUsage) -> TokenUsage {
        let wider = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (Some(x), Some(y)) => Some(x.max(y)),
            (x, y) => x.or(y),
        };
        let prompt_tokens = self.prompt_tokens.max(other.prompt_tokens);
        let completion_tokens = self.completion_tokens.max(other.completion_tokens);
        // total 可能是"只有输入的那块"报的（= prompt），并完两半后要按合并结果抬到至少 prompt+completion。
        let total_tokens = self
            .total_tokens
            .max(other.total_tokens)
            .max(prompt_tokens + completion_tokens);
        TokenUsage {
            prompt_tokens,
            completion_tokens,
            total_tokens,
            cache_read: wider(self.cache_read, other.cache_read),
            cache_creation: wider(self.cache_creation, other.cache_creation),
        }
    }
}

/// 目的：一次补全的结果：正文 + 供应商给的**结束原因**（原样带回，不翻译）。
///    为什么必须有它：只有把"模型写完自己停了"与"被输出长度截断"分开，核心才能给对修法。
///    真实会话里模型手写了一个 3KB 的工具信封、尾巴少一个括号，我们看不出是被截断还是它自己写漏，
///    只能笼统让它重发——它照着"内容过长"的假设去分两次写，白跑两轮。
#[derive(Debug, Clone)]
pub struct Completion {
    /// 目的：供应商返回的正文（原样，不做任何修补）。
    pub raw: String,
    /// 目的：供应商返回的思维链（非流式响应也可提供）。
    pub reasoning: String,
    /// 目的：结束原因原样（供应商没给 = 空串）：stop / length / content_filter …
    pub finish: String,
    /// 目的：原生工具调用（按供应商给的顺序；手写信封模式恒为空）。
    pub calls: Vec<ToolCall>,
    /// 目的：这次调用**失败**了（超时 / 网络 / 形状不对）：非空 = 没有拿到模型的回复。
    ///    为什么必须与正文分开：失败原因若当成正文，会作为**模型发言**落进转录，
    ///    而核心正是按转录派生"下一步该谁说话"——错误文本一旦混进去，状态就歪了。
    ///    有它，上层才能如实告知用户并**中断**这一轮（而不是假装模型说了这句话）。
    pub error: Option<String>,
    /// 目的：用户按了「停止」——取消关闭了在途请求，不是模型回复、也不是失败。
    /// 约束：上层据此收尾并写 `[停止]`；任何已流到一半的工具调用都不得执行。
    pub cancelled: bool,
    /// 目的：供应商这次调用报的 token 用量（拿不到 = None）：状态栏与自动压缩优先读它。
    pub usage: Option<TokenUsage>,
}

impl Completion {
    /// 目的：没有结束原因、没有原生调用的通道（测试替身）：只有正文。
    #[cfg(test)]
    pub fn text(raw: impl Into<String>) -> Completion {
        Completion {
            raw: raw.into(),
            reasoning: String::new(),
            finish: String::new(),
            calls: Vec::new(),
            error: None,
            cancelled: false,
            usage: None,
        }
    }

    /// 目的：这次调用没成功：只带原因，**不带正文**（上层据此如实告知并中断）。
    pub fn failure(reason: impl Into<String>) -> Completion {
        Completion {
            raw: String::new(),
            reasoning: String::new(),
            finish: String::new(),
            calls: Vec::new(),
            error: Some(reason.into()),
            cancelled: false,
            usage: None,
        }
    }

    /// 目的：用户「停止」——请求已被取消关闭；已产出的部分原样带回。
    /// 约束：上层不得据此执行工具。
    pub fn cancelled(
        raw: String,
        reasoning: String,
        finish: String,
        calls: Vec<ToolCall>,
    ) -> Completion {
        Completion {
            raw,
            reasoning,
            finish,
            calls,
            error: None,
            cancelled: true,
            usage: None,
        }
    }

    /// 目的：这一次是不是被输出长度截断的。
    pub fn truncated(&self) -> bool {
        truncated(&self.finish)
    }
}

/// 目的：结束原因算不算"被截断"：各家取值都归到这里，判定只写一次。
pub fn truncated(finish: &str) -> bool {
    matches!(finish, "length" | "max_tokens" | "max_output_tokens")
}

/// 目的：把"一段解不出来的 JSON"归到哪一种坏法（裸控制字符 / 没写完 / 语法 / 形状），
///   供**非信封**的自由格式参数复用同一套判定与无歧义修补：坏法只判一次，口径只有一处。
pub fn classify_broken(frag: &str) -> Malformed {
    crate::units::business::llm::domain::envelope::broken_kind(frag, None)
}

/// 目的：测试用——真修复器（生产由组合根装配，见 `main.rs`）：让"漏了转义由核心补好"这条路径能被验证。
#[cfg(test)]
pub use crate::units::business::llm::detail::UnambiguousRepair;

/// 目的：探测结论：这条通道到底支不支持原生工具调用（**事实**，不是猜测；三种都如实回报）。
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeOutcome {
    /// 支持：供应商真的返回了工具调用。
    Supported { detail: String },
    /// 明确不支持：不带 tools 的请求能通，带上 tools 的请求被供应商拒（附供应商原话）。
    Unsupported { detail: String },
    /// 无法判定：供应商接受了 tools 参数，但这次没有发起调用（可能只是模型没选它）。
    Unknown { detail: String },
}

/// 目的：一次信封修复的结果。
pub struct RepairOutcome {
    /// 目的：修好后的全文；None = 没修（核心按"不合法"处理，让它重发）。
    pub repaired: Option<String>,
    /// 目的：如实记录做了什么（拼进工具行回执：模型与用户都看得到核心没有瞎猜）。
    pub what: Vec<String>,
}

/// 目的：本单元对外的**用例面**（`service.rs` 实现）：别的单元要通道、要探测、要发现时走这里，
///    **不持本单元的出站端口**（R12）。
pub trait Llm: Send + Sync {
    /// 按已解析的通道造一条成员会话句柄（`module_id` 只用于日志名号）。
    fn member_channel(&self, channel: &Channel, module_id: &str) -> BoxedChat;

    /// 按已解析的通道造核心自身通道（整理 / 验收 / 代拟 / 推荐）。
    fn core_channel(&self, channel: &Channel) -> BoxedChat;

    /// 实测这条通道支不支持原生工具调用（发两条最小请求对比）。
    fn probe_tools(&self, channel: &Channel) -> Result<ProbeOutcome, String>;

    /// 实测"工具调用历史怎么发回供应商才收"（只报事实，不改登记处）。
    fn probe_shapes(&self, channel: &Channel) -> Result<ShapeReport, String>;

    /// 按端点与密钥列出一条通道当前可用的模型名（发现机制在适配层）。
    fn list_models(&self, base_url: &str, api_key: &str) -> Result<Vec<String>, String>;

    /// 手写的工具信封不合法时，**先**问它能不能按无歧义的写法修好。
    fn repair(&self, raw: &str, kind: &Malformed) -> RepairOutcome;

    /// 最近实际发给供应商的请求（全局，新到旧；只含列表项）。
    fn prompt_history(&self) -> PromptHistoryList;

    /// 按序号取一条完整请求；序号已滑出保留窗口 = None。
    fn prompt_history_get(&self, seq: u64) -> Option<PromptRecord>;

    /// 热改保留条数（0 = 关闭并清空）；启动与设置保存后调用。
    fn set_prompt_history_limit(&self, limit: usize);
}
