//! 目的：运行时的入站面——其它单元与呈现层只准用这里（不许碰 `domain` / `engine`）。
//! 管：重导出会话对象与回合事实、面装配与整场装配、核实环境、回档算术、消息回灌与核心操作回路。
//! 不管：`domain` / `engine` 的内部实现；历史落盘、裁决队列与会话树（在会话单元）；端口实现（在各自机制单元）。
//! 联动：会话单元的装配与用例、turn 的生成流程都从这里取；契约见 docs/agentloop/README.md。

#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::assemble::{
    FaceInput, SeatFace, assemble, service_ops_of, serviced_tools,
};
/// 目的：只取装配出的工具面值；生产路径都直接建会话，所以它只在测试里编译。
#[cfg(test)]
pub use crate::units::business::agentloop::domain::assembly::member_face;
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::assembly::{
    MemberEnvParts, MemberSpec, RebuildSpec, SingleSpec, rebuild_single, single_session,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::explain::{
    ExplainInput, ExplainReport, Leak, ToolLine, explain,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::member_tools::{
    ModuleTools, ServiceOp, ShellLive, ShellSlot, ToolFace, declared_for, last_shell,
    service_ops_for_modules, tool_table,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::notes::{ToolNotes, tool_notes};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::policy::default_policy;
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::policy::{Policy, ToolRequest, Verdict};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::ports::SessionPorts;
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::reply::{reply_msgs, tool_result_body};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::domain::session::{
    AgentSession, CompactChatFactory, CompactChatSpec, CompactionPlan, DocAction, DocSeen,
    SessionParams, TurnRun, delta_visible, stream_piece, summary_message, unique_work_name,
};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::engine::io::{CompactedTurn, TurnIo};
#[allow(unused_imports)]
pub use crate::units::business::agentloop::engine::round::{
    Round, RoundSink, build_round_lines, converse_with,
};

/// 目的：测试直调工具批执行器（连同它吃的调用形态）；生产路径只经回合引擎，不从这里取。
#[cfg(test)]
pub(crate) use crate::units::business::agentloop::engine::tools::{Planned, run_batch};

/// 目的：请求装配（身份 + 工具卡 + 使用说明 + 对话 + 本回合）的直测入口；生产路径只经回合引擎。
#[cfg(test)]
pub(crate) use crate::units::business::agentloop::engine::round::assemble as assemble_request;

/// 目的：原生工具声明面的直测入口（按声明面投影）；生产路径只经回合引擎。
#[cfg(test)]
pub(crate) use crate::units::business::agentloop::engine::decls::tool_decls;

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("agentloop 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}

/// 目的：把一份参数契约渲染成供应商的原生工具声明（llm 专属形状留在业务侧，`ToolSchema` 本体在 `solomni-cli`）。
pub fn llm_tool_decl(
    schema: &solomni_cli::ToolSchema,
    name: &str,
) -> crate::units::business::llm::api::ToolDecl {
    crate::units::business::llm::api::ToolDecl {
        name: name.to_string(),
        description: schema.desc.clone(),
        parameters: schema.to_json_schema(),
    }
}
