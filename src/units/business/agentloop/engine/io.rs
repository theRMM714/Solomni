//! 目的：回合引擎的端口与结论——一次回合要用的 IO 槽位（`TurnIo`）与压缩结果（`CompactedTurn`）。
//! 管：`TurnIo` 的两个槽位（调用参数 / 提问端口）；`CompactedTurn` 的压缩结果。
//! 不管：会话状态（在 `domain/`）；模型调用与工具执行机制（在 `llm` / `tools` 的端口后）；取消开关与短暂事件出口（按调用形参传，不进结构）。
//! 联动：`driver` / `round` / `tools` 读 `TurnIo`；`CompactedTurn` 由 `driver::compact_session` 产出。

use crate::kernel::ports::AskUser;
use crate::units::business::llm::api::LlmOpts;
use crate::units::business::transcript::api::SessionEvent;
use crate::units::business::transcript::api::{ContextUsage, LineView};
use std::sync::Arc;

/// 目的：一次回合要用的 IO 槽位：调用参数 / 工具层提问端口。
/// 约束：`emit`（短暂事件出口）与 `cancel`（停止开关）**不进结构**：它们按调用形参传，
///   结构本身于是可克隆、可跨线程共享，也不用为借用期写生命周期。
#[derive(Clone)]
pub struct TurnIo {
    /// 目的：本回合的调用参数（流式与预算，来自全局设置）。
    pub llm: LlmOpts,
    /// 目的：本会话的**提问端口**（工具执行层与围栏经它请用户裁决）：走同一条裁决队、**阻塞**等回答。
    ///   `None` = 这一趟没有可回答的前端（CLI 非交互、端到端夹具、测试、讨论席）——按 fail-closed 拒绝。
    pub ask: Option<Arc<dyn AskUser>>,
}

/// 目的：一次压缩的完整结果（记录行 + 用量）。
/// 约束：调用方负责推事件 / 落盘。
pub struct CompactedTurn {
    /// 目的：压缩记录行（摘要 + up_to）。
    pub line: LineView,
    /// 目的：压完后的发送视图估算用量。
    pub usage: ContextUsage,
    /// 目的：压缩之后补写的行（约定文档重注入 / 只能提示重读的说明）。
    /// 约束：必须与压缩记录行**一起**落盘与外送——只进对话不落盘会让转录与上下文分叉。
    pub extra: Vec<SessionEvent>,
}
