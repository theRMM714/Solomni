//! 目的：核心核实用的小工具环境——**只读**、根是本次工作的共享区。
//! 管：`VerifySpec`（核实环境的全部事实与端口）与 `verify_tools`（装配成 `CoreVerify`）。
//! 不管：核心操作的回路（在 `engine::core_op`）；谁该核实（在 `collab` / `slate` 的调用点）。
//! 联动：`collab` 的各关卡在调核心操作前按参与者位装配一份；工具面只发**该参与者位声明里的工具**。

use std::sync::Arc;

use crate::kernel::api::fence::NetPolicy;
use crate::kernel::ports::Log;
use crate::units::business::agentloop::domain::assemble::{FaceInput, assemble};
use crate::units::business::agentloop::domain::member_tools::{CoreVerify, MemberTools, ToolFace};
use crate::units::business::llm::api::Llm;
use crate::units::business::prompt::api::Prompt;
use crate::units::business::session_model::api::{FS_READ, SOURCE_AGENT};
use crate::units::business::tools::api::{Observations, ToolBook, ToolExec};
use crate::units::business::workbench::api::Bench;
use crate::units::pure::registry_model::api::ToolMode;

/// 目的：装配核心核实环境所需的全部事实与端口：沙箱、参与者位、通道形态、网络、工具总表、说明块素材与四个端口。
pub struct VerifySpec<'a> {
    /// 目的：这一场工作的沙箱（调用方给 `sandboxes.list.first()`）；核实的根是它的共享区。
    pub bench: &'a Bench,
    /// 目的：这个参与者位的参与者 id（机制声明的参与者位）：只发它名下的工具。
    pub seat: &'a str,
    /// 目的：核心通道的工具调用形态（原生才声明工具；信封通道看提示词里的说明）。
    pub mode: ToolMode,
    /// 目的：本次执行是否放行出站网络（随围栏交给机制层）。
    pub net: bool,
    /// 目的：工具总表（席的面过滤与内置工具的参数契约都按它来）。
    pub book: ToolBook,
    /// 目的：工具说明块的标题模板（来自提示词段 `tools_this_turn`）。
    pub tools_this_turn: &'a str,
    /// 目的：提示词段面（工具说明块素材由装配机现取；核实环境与成员同源，不自己拼文案）。
    pub prompt: Arc<dyn Prompt>,
    /// 目的：llm 用例面（核心操作的工具循环要造修信封的句柄）。
    pub llm: Arc<dyn Llm + Send + Sync>,
    /// 目的：运行日志：模型输出被长度截断这类"看不见的事实"要落盘。
    pub log: Arc<dyn Log + Send + Sync>,
    /// 目的：工具执行面：只读核实工具经它跑。
    pub tools: Arc<dyn ToolExec + Send + Sync>,
    /// 目的：执行面（本机 / 虚拟机都由策略给）：核实只用只读内置工具，它在这里只为把形状凑齐。
    pub exec: Arc<dyn crate::units::business::sandbox::api::Sandbox + Send + Sync>,
    /// 目的：上下文判定面（核实是只读的，不写盘；门禁与过期判定仍持同一份）。
    pub context: Arc<dyn crate::units::business::context::api::Context>,
}

/// 目的：装配核心核实环境：沙箱改成"核心"（共享区当私有区、没有模块），工具面只发只读核实工具。
///   没有它，核心操作（出方案 / 节点验收…）一想核实就被判"没调用 X"而整步中断。
pub fn verify_tools(spec: &VerifySpec<'_>) -> Option<Box<dyn CoreVerify>> {
    let mut sb = spec.bench.clone();
    sb.agent = "核心".to_string();
    sb.private = sb.shared.clone();
    sb.modules.clear();
    sb.module_data.clear();
    let book = spec.book.clone();
    let residents = crate::units::business::residents::api::NoResidents;
    let seat = assemble(FaceInput {
        // 核心核实没有流程段：它的面只由 agent 来源给（读面三个）。
        loop_id: "",
        role: spec.seat,
        agent: &sb.agent,
        // 核心核实没有工作区：共享区工具一个也不发。
        workspace_name: None,
        abilities: &[FS_READ.to_string()],
        open_commands: None,
        profile: "",
        // 核心核实只挂 agent 来源（读面）：不挂模块来源。
        source_ids: &[SOURCE_AGENT.to_string()],
        system_tools: &[],
        // 核心核实不查段表（只挂 agent 来源）。
        loops: None,
        modules: &[],
        bench: &sb,
        prompt: &*spec.prompt,
        residents: &residents,
        // 核心核实没有工作台策略：不拦写、不自动提交。
        policy: None,
        workspace_params: &serde_json::Value::Null,
    });
    let context = spec
        .context
        .view(crate::units::business::context::api::ContextRoots {
            shared: sb.shared.clone(),
            private: sb.shared.clone(),
            private_id: sb.agent.clone(),
        });
    Some(Box::new(MemberTools {
        face: ToolFace {
            mode: spec.mode,
            loop_id: String::new(),
            role: seat.role,
            modules: seat.modules,
            bench: sb.clone(),
            tools_this_turn: spec.tools_this_turn.to_string(),
            builtin_tools: book,
            unavailable: std::collections::BTreeMap::new(),
            fence: crate::units::business::tools::api::plan_for_session(
                &sb,
                NetPolicy::from_flag(spec.net),
            ),
            // 核心核实只走只读内置工具，不装 OS 围栏（也没有模块工具进程）。
            access: crate::units::business::sandbox::api::AccessPlan::none(),
            // 核心核实用的是只读内置工具，没有模块工具进程，也就没有注入项。
            module_env: Default::default(),
            runtime_roots: Vec::new(),
            full_allowed: seat.allowed.clone(),
            full_declared: seat.declared.clone(),
            allowed: seat.allowed,
            declared: seat.declared,
            source_ids: vec![SOURCE_AGENT.to_string()],
            system_tools: Vec::new(),
            abilities: vec![FS_READ.to_string()],
            open_commands: None,
            profile: String::new(),
            with_modules: seat.with_modules,
            notes: seat.notes,
        },
        llm: Arc::clone(&spec.llm),
        log: Arc::clone(&spec.log),
        tools: Arc::clone(&spec.tools),
        exec: Arc::clone(&spec.exec),
        residents: Arc::new(crate::units::business::residents::api::NoResidents),
        // 核心核实的工具面只读：没有共享区提交这回事，也没有回合钩子与策略。
        driver: None,
        context,
        bench_policy: None,
        workspace_params: serde_json::Value::Null,
        observations: Observations::default(),
        shell_live: None,
        reply_seq: 0,
        line: Default::default(),
        handlers: seat.handlers,
        // 核实环境不换参与者位（参与者位在装配时定死），模块表也恒空。
        modules: Vec::new(),
        prompt: Arc::clone(&spec.prompt),
        policy: crate::units::business::agentloop::domain::policy::default_policy(),
        decls: Arc::new(crate::units::business::session_model::api::SessionDecls::empty()),
    }))
}
