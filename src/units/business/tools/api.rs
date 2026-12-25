//! 目的：工具单元的入站面——其它单元与呈现层只准用这里（不许碰 `domain` / `ports`）。
//! 管：`Tools`（拿总表与保留名）与 `ToolExec`（执行外部工具 / shell / 内置工具、释放围栏授权）两个 trait，并重导出领域共享类型；席的面由会话单元按总表合成。
//! 不管：实现与机制（在 `service/` / `detail/`）；端口定义（在 `ports.rs`）；系统工具保留名词汇（在 `pure::tool_names`，消费方直接向下取）。
//! 联动：实现见 `service.rs`；`runtime` 等消费方只持 `Arc<dyn Tools>` / `Arc<dyn ToolExec>`。

pub use crate::units::business::tools::domain::budget::{
    ResultBudget, cap_result_with, continuation_for,
};
pub use crate::units::business::tools::domain::env::{MemberEnvFacts, member_env};
pub use crate::units::business::tools::domain::fence::{
    plan_for_call, plan_for_session, plan_standalone,
};
#[cfg(test)]
pub use crate::units::business::tools::domain::host_exec::host_sandbox;
pub use crate::units::business::tools::domain::host_exec::{
    host_capabilities, host_policy, none_policy,
};
/// 目的：测试用——守护「提示词里的补丁演示必须能被解析器接受」。
#[cfg(test)]
pub use crate::units::business::tools::domain::patch::parse as parse_patch;
pub use crate::units::business::tools::domain::patch::{EditFault, Fault};
pub use crate::units::business::tools::domain::shell::{
    ShellFacts, did_run, facts as shell_facts, parse as parse_shell, place_notes, shared_exec_note,
    truncated,
};
pub use crate::units::business::tools::domain::systool::{
    Observations, ToolNotes, ToolOutcome, arg_fault_text, patch_decl, tool_notes,
};
pub use crate::units::business::tools::domain::table::{SystemTools, action_audit};
pub use solomni_cli::{ArgFault, ToolBook, ToolSchema, json_schema_lines};
pub use solomni_cli::{CommandBook, InternalFlag, Phase, Runtime};
pub use solomni_cli::{
    Executor, Op, OpBook, complete as complete_op, parse as parse_op, required_param_labels,
    required_usage_named, usage as op_usage, usage_named,
};

use crate::units::business::workbench::api::WriteGate;
pub use crate::units::business::workbench::api::{
    Coverage, LineRange, OBSERVATION_FORMAT, ObservationFact, ObservationSource, ReadWindow,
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

    /// 目的：组合根拼好的命令簿（含本文单元的 CLI 声明）——运行时里 `CommandOps::list`、代理命令处理器与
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

/// 目的：一次内置工具调用的结果：结论与更新后的观察账本。
/// 约束：账本属于会话，**按值进出**——调用方交一份，拿回更新后的那份；不把可变借用递给别的单元（R16）。
#[derive(Debug, Clone)]
pub struct Recorded {
    /// 目的：这次调用的结论（回给模型的那一段文本）。
    pub outcome: ToolOutcome,
    /// 目的：更新后的观察账本（调用方原样接管）。
    pub observations: Observations,
}

/// 目的：工具单元的**执行面**（`service.rs` 实现）：别的单元要执行工具、要释放围栏授权，走这里。
/// 约束：出站端口 `SysIo` 由它持有（R12）；`ProcessRunner` / `FenceHost` 是 kernel 共享的机制端口。
///   为什么 `SysIo` 的读写不在这里：它只被本单元自己的 domain（内置工具实现）用，
///   别人要的是"跑一个工具"，不是"按路径读写文件"。
pub trait ToolExec: Send + Sync {
    /// 执行一次**外部工具**（模块声明的那种）：围栏安装、守门进程、超时杀树、截断都在端口后面。
    /// 参数：`module` = 所属模块 id（按它取进程租约）；`env` = 该模块隐私字段的注入项（只经环境变量进进程，不进命令行）；
    ///   `path` = 本机档运行包的生效 PATH（`None` = 用围栏白名单里的 PATH）；
    ///   `parallel` = 该工具是否声明只读可并发（true 取共享租约，false 取独占租约）；
    ///   `ask` = 这一趟的**提问端口**（围栏的必要落点授不上时经它问用户）；`None` = 没有可回答的前端。
    /// 约束：同一模块的独占调用跨 agent 串行；不同模块与内置工具不受影响。
    #[allow(clippy::too_many_arguments)]
    fn run_module(
        &self,
        module: &str,
        fence: &crate::kernel::api::fence::FencePlan,
        policy: &crate::kernel::api::fence::FenceRunPolicy,
        command: &str,
        args_json: &str,
        env: &[(String, String)],
        path: Option<&std::ffi::OsStr>,
        parallel: bool,
        ask: Option<&dyn crate::kernel::ports::AskUser>,
        budget: ResultBudget,
    ) -> ToolOutcome;

    /// 执行一次**一次性 shell**：平台 shell、按次超时、取消与 head+tail 截断都在 kernel 的 `ProcessRunner` 后面；
    /// 跑完（若这次用的是按次临时 profile）由本单元释放围栏授权。
    fn run_shell(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        policy: &crate::kernel::api::fence::FenceRunPolicy,
        budget: ResultBudget,
    ) -> ToolOutcome;

    /// 执行一次**内置工具**：放行、寻址、参数校验在本单元的 domain，机制在 `SysIo` 后面。
    /// 参数：`observations` = 会话的观察账本（按值传入）；`gate` = 写入门禁（`None` = 直调兜底，只给旧测试用）；
    ///   `budget` = 本批回执预算，read 在**执行前**按它选行，整批不会超剩余上下文。
    /// 返回：结论与更新后的账本（见 `Recorded`）。
    #[allow(clippy::too_many_arguments)]
    fn run_builtin(
        &self,
        sb: &crate::units::business::workbench::api::Bench,
        builtin_tools: &ToolBook,
        observations: Observations,
        gate: Option<&dyn WriteGate>,
        budget: ResultBudget,
        name: &str,
        args_json: &str,
    ) -> Recorded;

    /// 一次调用的收尾：撤它自己的 ACE、删按次容器 profile 与临时目录（调用方只提出请求，不碰任何 ACL）。
    fn release_call(&self, spec: &crate::kernel::api::fence::FencePlan) -> Result<(), String>;

    /// 按会话租约撤销：该会话的授权与 profile 由核心在改配 / 删除时统一回收。
    fn release_by_lease(&self, lease: &str) -> Result<(), String>;
}

/// 目的：本单元拥有的 CLI 声明（`cli_commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn cli_commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("cli_commands.yaml"))
        .map_err(|e| format!("tools 的 CLI 声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
