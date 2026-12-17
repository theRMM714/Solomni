//! 目的：运行时的入站面——其它单元与呈现层只准用这里（不许碰 `domain` / `engine`）。
//! 管：重导出会话对象与回合事实、面装配与整场装配、核实环境、回档算术、消息回灌与核心操作回路。
//! 不管：`domain` / `engine` 的内部实现；历史落盘、裁决队列与会话树（在会话单元）；端口实现（在各自机制单元）。
//! 联动：会话单元的装配与用例、turn 的生成流程、work 与 collab 的调度、runtime 的核心操作都从这里取；契约见 docs/agentloop/README.md。

#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::assemble::{
    FaceInput, SeatFace, assemble, service_ops_of, serviced_tools,
};
/// 目的：只取装配出的工具面值；生产路径都直接建会话，所以它只在测试里编译。
#[cfg(test)]
pub use crate::units::business::agentloop::domain::assembly::member_face;
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::assembly::{
    MemberEnvParts, MemberSpec, ProxySpec, RebuildSpec, SingleSpec, proxy_session, rebuild_single,
    single_session,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::explain::{
    ExplainInput, ExplainReport, Leak, ToolLine, explain,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::member_tools::{
    CoreVerify, ModuleTools, ServiceOp, ShellLive, ShellSlot, ToolFace, last_shell,
    service_ops_for_modules, tool_table,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::policy::{
    LoopPolicy, Policy, ToolRequest, Verdict, default_policy,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::ports::SessionPorts;
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::reply::{reply_msgs, tool_result_body};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::session::{
    AgentSession, CompactChatFactory, CompactChatSpec, CompactionPlan, DocAction, DocSeen,
    FRESHNESS_MIN_SAVED_CHARS, FreshnessStats, ReadAt, SessionParams, TurnRun, delta_visible,
    expired_note, freshness_view, stream_piece, summary_message, unique_work_name,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::verify::{VerifySpec, verify_tools};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::engine::core_op::{
    CHECKLIST, CORE_OP_TOOLS, NODE_VERDICT, PLAN, SLATE, VERDICT, core_operation,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::engine::io::{CompactedTurn, MemberTurn, TurnIo};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::engine::round::{
    LineSink, Round, RoundSink, build_round_lines, converse_with, verb_tag,
};

/// 目的：测试直调工具批执行器（连同它吃的调用形态）；生产路径只经回合引擎，不从这里取。
#[cfg(test)]
pub(crate) use crate::units::business::agentloop::engine::tools::{
    Planned, decode_freeform, run_batch,
};

/// 目的：本单元拥有的 CLI 声明（`cli_commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn cli_commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("cli_commands.yaml"))
        .map_err(|e| format!("agentloop 的 CLI 声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
