//! 目的：prompt 单元的入站面——其它单元、runtime 与呈现层只准用这里。
//! 管：Prompt 入站面（按名字取段 / 拿起工具与引用两块共享记录）与 Segment / Vars / rewrite / RefRoots 的重导出。
//! 不管：册子布局与加载（在 domain 与 detail）；渲染实现（在 domain/prompt.rs）。
//! 联动：持有者只有 service.rs 一处；组合根装一次，runtime 只持 Box<dyn Prompt>；别的单元按名字取段。

#[cfg(test)]
pub use crate::units::business::prompt::domain::prompt::REQUIRED_ENVS;
pub use crate::units::business::prompt::domain::prompt::{EnvFacts, Segment, Vars};
pub use crate::units::business::prompt::domain::refs::{RefRoots, rewrite};

/// 目的：提示词单元：按名字答"某一段是什么"，并共享两块大记录。
pub trait Prompt: Send + Sync {
    /// 按名字取一段**原文**（整段发给模型、或调用方要自己拼时用）。
    fn text(&self, seg: Segment) -> &str;

    /// 按名字渲染一段（`{{key}}` 替换）；**缺变量 = 装配错误**，直接暴露，不静默兜底。
    fn render(&self, seg: Segment, vars: Vars) -> String;

    /// 按**会话类型**（`ServiceSpec.kind`）取这个回合的机制说明：只拿适用该类型匹配的条目，
    /// 按册子声明顺序拼接（没配 = 空串）。对应关系在 `prompts/shared/mechanisms.yaml`，这里只做匹配。
    fn mechanism(&self, kind: &str) -> String;

    /// 按这一回合的**事实**（平台 / 共享区模式 / 通道 / 模块 / 可调面）取工作环境块并渲染。
    /// 条件写在 `prompts/shared/tools.yaml` 的 `when` 里，这里只做匹配；变量与 `render` 同一套。
    fn env(&self, facts: EnvFacts<'_>, vars: Vars) -> String;

    /// 取**这一会话类型可能收进提示词的静态文本**（身份段 / 机制段 / 两套调用约定），供 `explain` 查"文本点了名、面里却没有"。
    /// 返回：`(段标签, 原文)` 的有序列表；原文保留 `{{变量}}` 不渲染——工具名不来自变量，渲染与否不影响判据。
    /// 不管：按事实分发的环境片段（它们的取舍由 `env` 与 `when` 决定，不参与这条判据）、模块文本（在模块声明里）。
    fn audit_texts(&self, kind: &str) -> Vec<(String, String)>;
}
