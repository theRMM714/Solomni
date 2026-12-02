//! 目的：llm 单元的用例与端口持有者。
//! 管：实现 api::Llm（造通道 / 探测 / 发现 / 修信封）；持有三个出站端口。
//! 不管：适配器装配（在组合根）；协议类型定义（在 api）；域内纯逻辑（在 domain）。
//! 联动：组合根 new 时注入适配器；其它单元与 runtime 经 api::Llm 消费（R12）。

use crate::units::business::llm::api::{
    BoxedChat, Channel, Chat, Chunk, CompleteOpts, Completion, Llm, Malformed, Msg, ProbeOutcome,
    PromptHistoryList, PromptRecord, RepairOutcome, ReplayReport, TokenUsage, ToolDecl,
};
use crate::units::business::llm::ports::{ChatGateway, EnvelopeRepair, ModelCatalog};
use crate::units::business::llm::prompt_log::PromptLog;
use std::sync::Arc;

/// 目的：模型通道能力：持端口，按用例答话。
pub struct LlmService {
    gateway: Arc<dyn ChatGateway + Send + Sync>,
    catalog: Arc<dyn ModelCatalog + Send + Sync>,
    repair: Arc<dyn EnvelopeRepair + Send + Sync>,
    /// 目的：实际发出的请求记录（全局）；成员 / 核心通道都由它包一层再交出去。
    prompt_log: Arc<PromptLog>,
}

impl LlmService {
    /// 目的：组合根专用。
    pub fn new(
        gateway: Arc<dyn ChatGateway + Send + Sync>,
        catalog: Arc<dyn ModelCatalog + Send + Sync>,
        repair: Arc<dyn EnvelopeRepair + Send + Sync>,
    ) -> LlmService {
        LlmService {
            gateway,
            catalog,
            repair,
            prompt_log: Arc::new(PromptLog::default()),
        }
    }
}

/// 目的：在真实通道外记录“这一次到底发了什么”；调用前落记录，失败与取消也留证据。
/// 约束：只旁路记录，不改消息、不改选项、不改返回值。
struct RecorderChat {
    inner: BoxedChat,
    log: Arc<PromptLog>,
    source: &'static str,
    module: String,
    model: String,
}

impl RecorderChat {
    fn new(
        inner: BoxedChat,
        log: Arc<PromptLog>,
        source: &'static str,
        module: &str,
        model: &str,
    ) -> RecorderChat {
        RecorderChat {
            inner,
            log,
            source,
            module: module.to_string(),
            model: model.to_string(),
        }
    }
}

impl Chat for RecorderChat {
    fn complete(
        &mut self,
        messages: &[Msg],
        opts: CompleteOpts<'_>,
        on: &mut dyn FnMut(Chunk) -> bool,
    ) -> Completion {
        let tools: Vec<ToolDecl> = opts.tools.map(|t| t.to_vec()).unwrap_or_default();
        self.log.record(
            self.source,
            &self.module,
            &self.model,
            messages,
            &tools,
            opts.history.as_deref(),
        );
        self.inner.complete(messages, opts, on)
    }

    fn last_usage(&self) -> Option<TokenUsage> {
        self.inner.last_usage()
    }
}

impl Llm for LlmService {
    fn member_channel(&self, channel: &Channel, module_id: &str) -> BoxedChat {
        Box::new(RecorderChat::new(
            self.gateway.member_channel(channel, module_id),
            Arc::clone(&self.prompt_log),
            "member",
            module_id,
            &channel.model,
        ))
    }

    fn core_channel(&self, channel: &Channel) -> BoxedChat {
        Box::new(RecorderChat::new(
            self.gateway.core_channel(channel),
            Arc::clone(&self.prompt_log),
            "core",
            "",
            &channel.model,
        ))
    }

    fn probe_tools(&self, channel: &Channel) -> Result<ProbeOutcome, String> {
        self.gateway.probe_tools(channel)
    }

    fn probe_replay(&self, channel: &Channel) -> Result<ReplayReport, String> {
        self.gateway.probe_replay(channel)
    }

    fn list_models(&self, base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
        self.catalog.list_models(base_url, api_key)
    }

    fn repair(&self, raw: &str, kind: &Malformed) -> RepairOutcome {
        self.repair.repair(raw, kind)
    }

    fn prompt_history(&self) -> PromptHistoryList {
        PromptHistoryList {
            limit: self.prompt_log.limit(),
            requests: self.prompt_log.list(),
        }
    }

    fn prompt_history_get(&self, seq: u64) -> Option<PromptRecord> {
        self.prompt_log.get(seq)
    }

    fn set_prompt_history_limit(&self, limit: usize) {
        self.prompt_log.set_limit(limit);
    }
}
