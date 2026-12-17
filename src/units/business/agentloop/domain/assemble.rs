//! 目的：会话装配的纯派生与**唯一的工具面装配机**——按开放配置投影命令目录、并入已就绪服务操作、生成说明块。
//! 管：`assemble`（一席工具面的整装）与 `service_ops_of` / `serviced_tools` 这两个纯函数。
//! 不管：工具总表与开放配置的读写（在 tools / catalog）；模块命令的实现（在模块）；会话对象的拼装（在 `super::assembly`）。
//! 联动：`super::assembly`、核心操作回路、核心核实、回合换席（`MemberTools::install_seat`）都调 `assemble`，不得各写一份。

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::units::business::agentloop::domain::member_tools::{
    ModuleTools, ServiceOp, service_ops_for_modules, tool_table,
};
use crate::units::business::catalog::modules::api::Module;
use crate::units::business::prompt::api::Prompt;
use crate::units::business::residents::api::{ResidentOps, ServiceState, ServiceView};
use crate::units::business::tools::api::{ToolNotes, tool_notes};
use crate::units::business::workbench::api::Bench;
use crate::units::pure::exec_model::api::ToolHandler;

/// 目的：**已就绪**常驻服务的操作，按模块分组（模块 → 该模块的服务操作）。
/// 约束：只收已就绪的服务——没启动的没有操作可发现，不该出现在模型工具面里。
pub fn service_ops_of(views: &[ServiceView]) -> BTreeMap<String, Vec<ServiceOp>> {
    let mut out: BTreeMap<String, Vec<ServiceOp>> = BTreeMap::new();
    for view in views {
        if view.state != ServiceState::Ready {
            continue;
        }
        for op in &view.operations {
            out.entry(view.module.clone()).or_default().push(ServiceOp {
                tool: format!("{}.{}", view.name, op.name),
                service: view.name.clone(),
                op: op.name.clone(),
                description: op.description.clone(),
                parameters: op.parameters.clone(),
            });
        }
    }
    out
}

/// 目的：把已就绪服务的操作并进模块工具表，并拼出提示词要的两组行（模块工具行、服务参数行）。
/// 参数：started = 模块 → 服务操作；table = 模块工具表（就地补 `services`）。
/// 返回：(模块工具行, 服务参数行)；顺序与 `started` 的键序一致。
pub fn serviced_tools(
    started: &BTreeMap<String, Vec<ServiceOp>>,
    table: &mut BTreeMap<String, ModuleTools>,
) -> (Vec<String>, Vec<String>) {
    let mut module_tool_lines: Vec<String> = Vec::new();
    // 这些操作**自带参数契约**（服务给的 JSON Schema 原样）：信封通道也要把参数说清，
    // 否则模型只知道名字、只能瞎试参数（真实模型上真发生过）。
    let mut service_param_lines: Vec<String> = Vec::new();
    for (id, ops) in started {
        if let Some(mt) = table.get_mut(id) {
            for op in ops {
                mt.services.insert(op.tool.clone(), op.clone());
            }
        }
        let names = ops
            .iter()
            .map(|o| o.tool.clone())
            .collect::<Vec<_>>()
            .join("、");
        module_tool_lines.push(format!("- {}：{}", id, names));
        for op in ops {
            let Some(schema) = &op.parameters else {
                continue;
            };
            let signature =
                crate::units::business::tools::api::json_schema_lines(schema).join("\n");
            if signature.is_empty() {
                continue;
            }
            service_param_lines.push(format!("- {}.{}\n{}", id, op.tool, signature));
        }
    }
    (module_tool_lines, service_param_lines)
}

/// 目的：装配一席工具面要的**全部输入**：回合身份 + 开放配置 + 会话侧的模块/沙箱 + 端口面。
pub struct FaceInput<'a> {
    /// 目的：这一回合的参与者 id。
    pub role: &'a str,
    /// 目的：工作区 id；没有工作区为空。
    pub workspace_name: Option<&'a str>,
    /// 目的：这个 agent 的能力组（工作台策略据此开执行者与回合钩子）。
    pub abilities: &'a [String],
    /// 目的：开放给 Agent 的命令/工具 id 模式（精确 id、前缀 `*` 或全量 `*`；空 = 全部关闭）。
    pub open_commands: &'a [String],
    pub modules: &'a [Module],
    /// 目的：组合根命令簿（开放配置按它的 toolbook 选 id；不再回读中央命令文件）。
    pub commands: &'a crate::units::business::tools::api::CommandBook,
    pub bench: &'a Bench,
    pub prompt: &'a dyn Prompt,
    pub residents: &'a dyn ResidentOps,
    /// 目的：这个参与者位的工作台策略（按它开执行者与回合钩子）；没有工作区的参与者位给 None。
    pub policy: Option<Arc<dyn crate::units::business::workbench::api::BenchPolicy>>,
    /// 目的：工作台策略参数（会话声明里那一段不透明 JSON；策略自己解释）。
    pub workspace_params: &'a serde_json::Value,
}

/// 目的：一席工具面装配出的**纯值**：发放名单、模块工具表、说明块与共享区工具的执行者。
/// 约束：`modules` 与 `with_modules` 必须同一次装配产出——模块表发了、说明块却说没有，模型会瞎试。
pub struct SeatFace {
    pub role: String,
    /// 目的：这一席**真能调**的 id（开放配置命中的目录与模块工具）：执行校验与回执读它。
    pub allowed: Vec<String>,
    /// 目的：**声明面**——这一会话恒定的一份 id（进请求体的工具声明槽与提示词清单）。
    /// 约束：声明面与放行面都由同一次开放配置投影得出；换席不增不减。
    pub declared: Vec<String>,
    pub modules: BTreeMap<String, ModuleTools>,
    pub with_modules: bool,
    pub notes: ToolNotes,
    pub handlers: Vec<Arc<dyn ToolHandler>>,
    /// 目的：这一席的回合边界钩子（版本化策略才有）；引擎只按它调，不认识版本库。
    pub driver: Option<Arc<dyn crate::units::business::workbench::api::BenchDriver>>,
}

/// 目的：开放配置命中的工具 id：精确 id、`*` 全量或前缀 `*`；模块工具按 `<模块>.<工具>` 计入。
fn open_allows(patterns: &[String], id: &str) -> bool {
    for raw in patterns {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        if p == "*" || p == id {
            return true;
        }
        if let Some(prefix) = p.strip_suffix('*')
            && id.starts_with(prefix)
        {
            return true;
        }
    }
    false
}

/// 目的：按开放模式在唯一命令目录与模块工具表里选出 id（目录序在前，模块序在后）。
pub(crate) fn open_ids(
    patterns: &[String],
    table: &BTreeMap<String, ModuleTools>,
    commands: &crate::units::business::tools::api::CommandBook,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in commands.toolbook().keys() {
        if open_allows(patterns, id) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    for (module, mt) in table {
        for name in mt.commands.keys().chain(mt.services.keys()) {
            let id = format!("{}.{}", module, name);
            if open_allows(patterns, &id) && !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// 目的：**会话唯一的工具面装配机**：开放配置命中目录 → 模块/服务表 → 共享区执行者 → 说明块。
/// 约束：别的路径（核心操作、核心核实、回合换席）都调这里，不得各写一份；`install_seat` 也用它现拼一席。
pub fn assemble(input: FaceInput<'_>) -> SeatFace {
    let mut table = tool_table(input.modules);
    let started = service_ops_for_modules(
        service_ops_of(&input.residents.services().unwrap_or_default()),
        input.modules,
    );
    let (module_tool_lines, service_param_lines) = serviced_tools(&started, &mut table);
    // 工作台策略开这一席的执行者与回合边界钩子——命令面与工具集不再由它另出一份名单。
    let plan = match (input.workspace_name.is_some(), input.policy.as_ref()) {
        (true, Some(policy)) => policy
            .plan(&crate::units::business::workbench::api::PlanRequest {
                bench: Some(input.bench),
                abilities: input.abilities,
                params: input.workspace_params,
            })
            .unwrap_or_default(),
        _ => crate::units::business::workbench::api::BenchPlan::default(),
    };
    let allowed = open_ids(input.open_commands, &table, input.commands);
    let declared = allowed.clone();
    let mut notes = tool_notes(
        input.prompt,
        input.bench,
        input.modules,
        &service_param_lines,
    );
    if !module_tool_lines.is_empty() {
        notes.module_tools = format!("{}\n{}", notes.module_tools, module_tool_lines.join("\n"));
    }
    SeatFace {
        role: input.role.to_string(),
        allowed,
        declared,
        modules: table,
        with_modules: true,
        notes,
        handlers: plan.handlers,
        driver: plan.driver,
    }
}
