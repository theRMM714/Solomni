//! 目的：工具单元的入站面——其它单元与呈现层只准用这里（不许碰 `domain` / `ports`）。
//! 管：`Tools`（拿总表与保留名）与其余声明/纯规则的公开面；席的面由会话单元按总表合成。
//! 不管：实现与机制（在 `service/` / `detail/`）；端口定义（在 `ports.rs`）；系统工具保留名词汇（在 `pure::tool_names`，消费方直接向下取）。
//! 联动：实现见 `service.rs`；`runtime` 等消费方只持 `Arc<dyn Tools>` / `Arc<dyn Executor>`。

pub use crate::units::business::tools::domain::budget::{
    ResultBudget, cap_result_with, continuation_for,
};
pub use crate::units::business::tools::domain::shell::{
    ShellFacts, did_run, facts as shell_facts, parse as parse_shell, place_notes, shared_exec_note,
    truncated,
};
pub use crate::units::business::tools::domain::systool::{
    ToolNotes, ToolOutcome, arg_fault_text, report_outcome, tool_notes,
};
pub use crate::units::business::tools::domain::table::{SystemTools, action_audit};
pub use solomni_cli::{ArgFault, ToolBook, ToolSchema, json_schema_lines};
pub use solomni_cli::{Boundary, CommandBook, InternalFlag, Phase, Runtime};
pub use solomni_cli::{
    Executor, Op, OpBook, complete as complete_op, parse as parse_op, required_param_labels,
    required_usage_named, usage as op_usage, usage_named,
};

/// 目的：把一份参数契约渲染成供应商的原生工具声明（llm 专属形状留在这侧，`ToolSchema` 本体在业务无关的 `solomni-cli`）。
pub fn llm_tool_decl(
    schema: &ToolSchema,
    name: &str,
) -> crate::units::business::llm::api::ToolDecl {
    crate::units::business::llm::api::ToolDecl {
        name: name.to_string(),
        description: schema.desc.clone(),
        parameters: schema.to_json_schema(),
    }
}

/// 目的：系统工具总表与名字表的**入站面**：别的单元只拿声明书，**看不见表里的保留名与自检实现**。
/// 约束：表本体（`SystemTools`）是纯数据、没有端口；组合根装载一次，`runtime` 只持 `Arc<dyn Tools>`
///   并与会话共享（见 `service.rs`）。**本单元不认识会话类型**：面由会话单元的装配机按会话固定工具组与总表投影。
pub trait Tools: Send + Sync {
    /// 内置工具总表（工具**是什么**的声明书）：调用方要持有它时拿走一份。
    fn book(&self) -> ToolBook;

    /// 目的：组合根拼好的命令簿（含本文单元的 命令声明）——运行时里 `CommandOps::list`、代理命令处理器与
    ///   会话装配只经这里拿；不在装配之外再读一份中央文件。
    fn command_book(&self) -> std::sync::Arc<solomni_cli::CommandBook>;

    /// agent 保留名（`systools/names.yaml` 的 `agents`）：由落盘布局固定占用的目录名（跨工作区盘与会话盘），
    /// agent 实例名不得占用。名单在表里，不在代码里。
    fn reserved_agents(&self) -> Vec<String>;

    /// 模块保留名（同表 `modules` 块）：模块 id 不得占用。产品命令名与别名由 Op 目录在装配期并入。
    fn reserved_modules(&self) -> Vec<String>;

    /// 总表自身的自洽断言（空 = 一切正常）：装配期自检与测试门禁读它。
    fn problems(&self) -> Vec<String>;
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("tools 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
