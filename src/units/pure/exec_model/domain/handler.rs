//! 目的：工具执行者的**认领与上下文**——成员循环按名字问"这一回合有没有它、谁认领它"。
//! 管：`ToolHandler`（owns / run）与 `ToolCtx`（这一席是谁、提交锚在哪一行）。
//! 不管：工具本身怎么跑（tools 的服务）；回执怎么渲染（i18n）。
//! 联动：tools 的实现与 agentloop 的成员循环都经 exec_model::api 取。

use crate::kernel::contracts::types::ToolOutcome;

/// 目的：一类工具的执行者——**按名字认领**，不靠“内置 / 模块”的两分法。
pub trait ToolHandler: Send + Sync {
    /// 这个名字归不归我（只看名字；模块归属另由模块工具那条路判）。
    fn owns(&self, name: &str) -> bool;
    /// 跑一次调用；上下文见 `ToolCtx`。
    fn run(&self, ctx: &ToolCtx, name: &str, args_json: &str) -> ToolOutcome;
}

/// 目的：核心自有工具的执行上下文——这一席是谁（会话与 agent）、**提交锚在哪一行**。
pub struct ToolCtx<'a> {
    /// 目的：这一席所属会话的 id。
    pub session: &'a str,
    /// 目的：这一席的 agent 实例名。
    pub agent: &'a str,
    /// 目的：下一条转录行的 id。
    pub line: u64,
}
