//! 目的：实际发给供应商的请求记录（全局、按条留存）——给人和审计看"模型这一眼到底看到了什么"。
//! 管：按发送顺序保存请求结构、把装配时已知的历史区间折成一个 `{{session_history}}` 占位、按条数/字节裁剪。
//! 不管：提示词怎么装配（在 agentloop）、通道怎么编码（在 llm 适配器）、怎么展示（动作 / CLI / Web）。
//! 联动：LlmService 在造成员 / 核心通道时包一层 RecorderChat；展示入口是 `prompt_history` 动作。

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

/// 目的：一条请求里给模型看的消息；顺序与真正发出去的 `messages` 完全一致。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromptMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<PromptCall>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub answering: String,
}

/// 目的：助手消息里发起的一次原生调用（参数保持供应商给的原样 JSON 文本）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromptCall {
    pub id: String,
    pub name: String,
    pub args_json: String,
}

/// 目的：这次请求独立声明的工具（不是 messages 的一部分）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromptTool {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// 目的：请求结构的一块——哪类块、内容是什么由后端给出，先后就是 `PromptRecord::parts` 的数组序。
/// 约束：前端只按这个顺序渲染，不再自己决定「messages 然后 tools」。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptPart {
    /// 目的：顶层 tools 字段的声明（独立于 messages）；按缓存前缀层级排在消息之前。
    Tools { tools: Vec<PromptTool> },
    /// 目的：`messages[]` 里的一条消息（历史折叠占位也是其中一条）。
    Message { message: PromptMessage },
}

/// 目的：一条完整请求。`truncated` 只表示为了留存上限截过正文，不代表发送时被截。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromptRecord {
    pub seq: u64,
    pub at: u64,
    pub source: String,
    pub module: String,
    pub model: String,
    /// 目的：请求的组成块，顺序由后端决定：有工具声明时第一块是 `tools`，其后按 `messages[]` 原序。
    pub parts: Vec<PromptPart>,
    pub truncated: bool,
}

/// 目的：列表项——不含消息正文，列表页不必传输整份请求。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromptSummary {
    pub seq: u64,
    pub at: u64,
    pub source: String,
    pub module: String,
    pub model: String,
    pub truncated: bool,
}

/// 目的：列表回执：当前保留上限 + 新到旧的全部条目。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromptHistoryList {
    pub limit: usize,
    pub requests: Vec<PromptSummary>,
}

/// 目的：一条留存记录的上限；超过就按 UTF-8 边界截断正文并置 `truncated`。
const MAX_RECORD_BYTES: usize = 8 * 1024 * 1024;
/// 目的：全部留存记录的上限；超过就从最旧的一条开始丢。
const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;
/// 目的：默认保留条数（与 AppSettings 的默认值一致）。
pub const DEFAULT_LIMIT: u8 = 5;
/// 目的：保留条数的硬上限（设置校验也用这个数）。
pub const MAX_LIMIT: u8 = 50;

/// 目的：请求记录本体：条数上限可热改，记录只在新请求到来时写入。
/// 约束：锁只护 `records`；上限与序号是原子量，读取列表不会挡住正在跑的请求。
pub struct PromptLog {
    limit: AtomicU8,
    next_seq: AtomicU64,
    records: Mutex<VecDeque<PromptRecord>>,
}

impl Default for PromptLog {
    fn default() -> Self {
        PromptLog::new(DEFAULT_LIMIT)
    }
}

impl PromptLog {
    pub fn new(limit: u8) -> PromptLog {
        PromptLog {
            limit: AtomicU8::new(limit.min(MAX_LIMIT)),
            next_seq: AtomicU64::new(1),
            records: Mutex::new(VecDeque::new()),
        }
    }

    /// 目的：当前保留上限。
    pub fn limit(&self) -> usize {
        self.limit.load(Ordering::Relaxed) as usize
    }

    /// 目的：热改上限；0 = 关闭并立即清空，其余立即裁到条数与总字节以内。
    pub fn set_limit(&self, limit: usize) {
        let limit = limit.min(MAX_LIMIT as usize) as u8;
        self.limit.store(limit, Ordering::Relaxed);
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        if limit == 0 {
            records.clear();
            return;
        }
        while records.len() > limit as usize {
            records.pop_front();
        }
        trim_total(&mut records);
    }

    /// 目的：记一条请求；返回本次分配的序号。记录发生在真正调用供应商之前，失败与取消也留证据。
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        source: &str,
        module: &str,
        model: &str,
        messages: &[crate::units::business::llm::api::Msg],
        tools: &[crate::units::business::llm::api::ToolDecl],
        history: Option<&[std::ops::Range<usize>]>,
    ) -> u64 {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        if self.limit.load(Ordering::Relaxed) == 0 {
            return seq;
        }
        let record = build_record(
            seq,
            crate::kernel::api::clock::now_secs(),
            source,
            module,
            model,
            messages,
            tools,
            history,
        );
        let mut records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        // 进锁后重读上限：`set_limit` 可能在上面的预检与这里之间把上限调小或关掉。
        let limit = self.limit.load(Ordering::Relaxed) as usize;
        if limit == 0 {
            return seq;
        }
        records.push_back(record);
        while records.len() > limit {
            records.pop_front();
        }
        trim_total(&mut records);
        seq
    }

    /// 目的：新到旧的列表项。
    pub fn list(&self) -> Vec<PromptSummary> {
        let records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        records.iter().rev().map(summary_of).collect()
    }

    /// 目的：按序号取完整请求。
    pub fn get(&self, seq: u64) -> Option<PromptRecord> {
        let records = self.records.lock().unwrap_or_else(|e| e.into_inner());
        records.iter().find(|r| r.seq == seq).cloned()
    }
}

fn summary_of(r: &PromptRecord) -> PromptSummary {
    PromptSummary {
        seq: r.seq,
        at: r.at,
        source: r.source.clone(),
        module: r.module.clone(),
        model: r.model.clone(),
        truncated: r.truncated,
    }
}

/// 目的：总字节超限时丢最旧的；至少保留最新一条，避免把正在看的记录也清掉。
fn trim_total(records: &mut VecDeque<PromptRecord>) {
    while records.len() > 1 && total_bytes(records) > MAX_TOTAL_BYTES {
        records.pop_front();
    }
}

fn total_bytes(records: &VecDeque<PromptRecord>) -> usize {
    records.iter().map(record_bytes).sum()
}

fn record_bytes(r: &PromptRecord) -> usize {
    let mut bytes = 0usize;
    for part in &r.parts {
        match part {
            PromptPart::Tools { tools } => {
                bytes += tools
                    .iter()
                    .map(|t| t.name.len() + t.description.len() + t.parameters.to_string().len())
                    .sum::<usize>();
            }
            PromptPart::Message { message } => {
                bytes += message.content.len()
                    + message.answering.len()
                    + message
                        .calls
                        .iter()
                        .map(|c| c.args_json.len() + c.id.len() + c.name.len())
                        .sum::<usize>();
            }
        }
    }
    bytes + 256
}

/// 目的：把装配时已知的对话区间与本回合追加的工具循环折成**一个**占位块。
///   占位块落在最早一段的起点，其余各段只跳过；区间之外的消息（身份 / 回合块 / turn）按原顺序保留。
fn fold_messages(
    messages: &[crate::units::business::llm::api::Msg],
    history: Option<&[std::ops::Range<usize>]>,
) -> Vec<PromptMessage> {
    let ranges: Vec<&std::ops::Range<usize>> = history
        .map(|hs| {
            hs.iter()
                .filter(|r| r.start < r.end && r.end <= messages.len())
                .collect()
        })
        .unwrap_or_default();
    let first = ranges.iter().map(|r| r.start).min();
    let mut out = Vec::with_capacity(messages.len());
    for (i, m) in messages.iter().enumerate() {
        if first == Some(i) {
            out.push(PromptMessage {
                role: "history".to_string(),
                content: "{{session_history}}".to_string(),
                calls: Vec::new(),
                answering: String::new(),
            });
        }
        if ranges.iter().any(|r| r.contains(&i)) {
            continue;
        }
        out.push(PromptMessage {
            role: m.role.as_str().to_string(),
            content: m.content.clone(),
            calls: m
                .calls
                .iter()
                .map(|c| PromptCall {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    args_json: c.args_json.clone(),
                })
                .collect(),
            answering: m.answering.clone(),
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn build_record(
    seq: u64,
    at: u64,
    source: &str,
    module: &str,
    model: &str,
    messages: &[crate::units::business::llm::api::Msg],
    tools: &[crate::units::business::llm::api::ToolDecl],
    history: Option<&[std::ops::Range<usize>]>,
) -> PromptRecord {
    let mut truncated = false;
    // 工具声明先占预算：它是请求的独立字段，通常很小；异常大时按顺序保留到预算为止。
    let mut tools_out = Vec::new();
    let mut tools_used = 0usize;
    for t in tools {
        let size = t.name.len() + t.description.len() + t.parameters.to_string().len();
        if tools_used + size > MAX_RECORD_BYTES / 2 {
            truncated = true;
            break;
        }
        tools_used += size;
        tools_out.push(PromptTool {
            name: t.name.clone(),
            description: t.description.clone(),
            parameters: t.parameters.clone(),
        });
    }
    let mut calls_used = 0usize;
    let mut folded = fold_messages(messages, history);
    for m in &mut folded {
        for c in &mut m.calls {
            let room = (MAX_RECORD_BYTES / 2)
                .saturating_sub(calls_used)
                .min(64 * 1024);
            let (args, cut) = truncate_str(&c.args_json, room);
            calls_used = calls_used.saturating_add(args.len());
            c.args_json = args;
            truncated |= cut;
        }
    }
    let mut budget = MAX_RECORD_BYTES.saturating_sub(tools_used + calls_used);
    for m in &mut folded {
        let (content, cut) = truncate_str(&m.content, budget);
        truncated |= cut;
        budget = budget.saturating_sub(content.len());
        m.content = content;
    }
    PromptRecord {
        seq,
        at,
        source: source.to_string(),
        module: module.to_string(),
        model: model.to_string(),
        parts: {
            let mut parts = Vec::with_capacity(folded.len() + 1);
            if !tools_out.is_empty() {
                parts.push(PromptPart::Tools { tools: tools_out });
            }
            parts.extend(
                folded
                    .into_iter()
                    .map(|message| PromptPart::Message { message }),
            );
            parts
        },
        truncated,
    }
}

/// 目的：按 UTF-8 字符边界截到最多 `max` 字节；返回截后文本与是否截过。
fn truncate_str(s: &str, max: usize) -> (String, bool) {
    if s.len() <= max {
        return (s.to_string(), false);
    }
    let mut end = max.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    (s[..end].to_string(), true)
}
