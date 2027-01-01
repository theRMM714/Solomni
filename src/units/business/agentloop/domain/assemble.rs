//! 目的：会话装配的纯派生与**唯一的工具面装配机**——按会话事实（模式固定工具、工作树策略、模块、创建者注入）投影命令目录、并入服务操作、生成说明块。
//! 管：`assemble`（一席工具面的整装）与 `service_ops_of` / `serviced_tools` 这两个纯函数。
//! 不管：工具总表与开放配置的读写（在 tools / catalog）；模块命令的实现（在模块）；会话对象的拼装（在 `super::assembly`）。
//! 联动：`super::assembly`、核心操作回路、核心核实、回合换席（`MemberTools::install_seat`）都调 `assemble`，不得各写一份。

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::units::business::agentloop::api::{ToolNotes, tool_notes};
use crate::units::business::agentloop::domain::member_tools::{
    ModuleTools, ServiceOp, ToolInfo, catalog_of, service_ops_for_modules, tool_table,
};
use crate::units::business::catalog::modules::api::Module;
use crate::units::business::prompt::api::Prompt;
use crate::units::business::residents::api::{ConnectionView, ResidentOps, ServiceView};
use crate::units::business::workbench::api::Bench;
use crate::units::pure::exec_model::api::ToolHandler;

/// 目的：常驻服务的**暴露面**操作，按模块分组（模块 → 该模块的服务操作）。
/// 约束：来源是 `ResidentOps::services()` 的暴露面（已批准定义 / 静态声明）；未批准发现不进这里，调用失败由回执说明。
pub fn service_ops_of(views: &[ServiceView]) -> BTreeMap<String, Vec<ServiceOp>> {
    let mut out: BTreeMap<String, Vec<ServiceOp>> = BTreeMap::new();
    for view in views {
        for op in &view.operations {
            out.entry(view.module.clone()).or_default().push(ServiceOp {
                tool: format!("{}.{}", view.name, op.name),
                service: view.name.clone(),
                op: op.name.clone(),
                description: op.description.clone(),
                parameters: op.parameters.clone(),
                connection: false,
            });
        }
    }
    out
}

/// 目的：核心级 MCP 连接的**暴露面**操作：只取连接已批准基线里的工具，映射为 `<连接>.<工具>` 的操作项。
pub fn connection_ops_of(
    connections: &[String],
    views: &[ConnectionView],
) -> BTreeMap<String, Vec<ServiceOp>> {
    let mut out: BTreeMap<String, Vec<ServiceOp>> = BTreeMap::new();
    for id in connections {
        let Some(view) = views.iter().find(|v| &v.id == id) else {
            continue;
        };
        if view.operations.is_empty() {
            continue;
        }
        let ops = out.entry(id.clone()).or_default();
        for op in &view.operations {
            ops.push(ServiceOp {
                tool: op.name.clone(),
                service: id.clone(),
                op: op.name.clone(),
                description: op.description.clone(),
                parameters: op.parameters.clone(),
                connection: true,
            });
        }
    }
    out
}

/// 目的：把该 agent 成员的连接放进工具表（`connection: true` 的合成组）并返回它们的操作项；
///   与模块 id 冲突的连接不覆盖模块（保存时已拒绝，这里再兜一层）。
pub fn add_connection_tables(
    table: &mut BTreeMap<String, ModuleTools>,
    connections: &[String],
    views: &[ConnectionView],
) -> BTreeMap<String, Vec<ServiceOp>> {
    let mut usable: Vec<String> = Vec::new();
    for id in connections {
        if table.contains_key(id) || usable.contains(id) {
            continue;
        }
        if views.iter().any(|v| &v.id == id) {
            usable.push(id.clone());
            table.insert(
                id.clone(),
                ModuleTools {
                    root: std::path::PathBuf::new(),
                    system: String::new(),
                    brief: "MCP 连接（核心级）".to_string(),
                    connection: true,
                    commands: BTreeMap::new(),
                    descs: BTreeMap::new(),
                    books: BTreeMap::new(),
                    parallel: std::collections::BTreeSet::new(),
                    services: BTreeMap::new(),
                },
            );
        }
    }
    connection_ops_of(&usable, views)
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
            let signature = solomni_cli::json_schema_lines(schema).join("\n");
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
    /// 目的：工作区 id；没有工作区为空。
    pub workspace_name: Option<&'a str>,
    /// 目的：会话模式固定的核心工具组（创建时从 Profile.tools 快照）。
    pub mode_tools: &'a [String],
    /// 目的：创建者（如 multi-node 编排工具）在创建时注入的会话协议工具。
    pub injected_tools: &'a [String],
    pub modules: &'a [Module],
    /// 目的：该 agent 成员的 MCP 连接 id（只暴露已批准基线的工具，按 `<连接>.<工具>` 命名）。
    pub connections: &'a [String],
    /// 目的：组合根命令簿（开放配置按它的 toolbook 选 id；不再回读中央命令文件）。
    pub commands: &'a solomni_cli::CommandBook,
    pub bench: &'a Bench,
    pub prompt: &'a dyn Prompt,
    pub residents: &'a dyn ResidentOps,
    /// 目的：这一席的工作台策略（按它开执行者与回合钩子）；没有工作区给 None。
    pub policy: Option<Arc<dyn crate::units::business::workbench::api::BenchPolicy>>,
    /// 目的：工作台策略参数（会话声明里那一段不透明 JSON；策略自己解释）。
    pub workspace_params: &'a serde_json::Value,
}

/// 目的：一席工具面装配出的**纯值**：发放名单、模块工具表、说明块与共享区工具的执行者。
pub struct SeatFace {
    /// 目的：这一席**真能调**的 id（开放配置命中的目录与模块工具）：执行校验与回执读它。
    pub allowed: Vec<String>,
    /// 目的：工具卡素材（按可调面顺序的 id / group / 摘要）。
    pub catalog: Vec<ToolInfo>,
    pub modules: BTreeMap<String, ModuleTools>,
    pub notes: ToolNotes,
    pub handlers: Vec<Arc<dyn ToolHandler>>,
    /// 目的：这一席的回合边界钩子（版本化策略才有）；引擎只按它调，不认识版本库。
    pub driver: Option<Arc<dyn crate::units::business::workbench::api::BenchDriver>>,
}

/// 目的：按会话事实在唯一命令目录与模块工具表里选出 id（目录序在前，模块序在后）。
///   入参 wanted = 会话模式固定工具 ∪ 工作树策略工具 ∪ 创建者注入工具；模块工具按其模块表全进面。
///   约束：只认目录/模块表里真有的 id——这张表只说“有没有这个工具”，不看运行期就绪状态。
pub(crate) fn face_ids(
    wanted: &[String],
    table: &BTreeMap<String, ModuleTools>,
    commands: &solomni_cli::CommandBook,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in commands.toolbook().keys() {
        if wanted.iter().any(|want| want == id) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    for (module, mt) in table {
        for name in mt.commands.keys().chain(mt.services.keys()) {
            let id = format!("{}.{}", module, name);
            if !out.contains(&id) {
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
    let services = input.residents.services().unwrap_or_default();
    let connection_views = input.residents.connections().unwrap_or_default();
    let mut started = service_ops_for_modules(service_ops_of(&services), input.modules);
    let link_ops = add_connection_tables(&mut table, input.connections, &connection_views);
    started.extend(link_ops);
    let (module_tool_lines, service_param_lines) = serviced_tools(&started, &mut table);
    // 工作台策略开这一席的执行者与回合边界钩子——命令面与工具集不再由它另出一份名单。
    let plan = match (input.workspace_name.is_some(), input.policy.as_ref()) {
        (true, Some(policy)) => policy
            .plan(&crate::units::business::workbench::api::PlanRequest {
                bench: Some(input.bench),
                params: input.workspace_params,
            })
            .unwrap_or_default(),
        _ => crate::units::business::workbench::api::BenchPlan::default(),
    };
    let mut wanted: Vec<String> = input.mode_tools.to_vec();
    wanted.extend(input.injected_tools.iter().cloned());
    if let Some(policy) = input.policy.as_ref() {
        wanted.extend(policy.tools());
    }
    let allowed = face_ids(&wanted, &table, input.commands);
    let mut notes = tool_notes(input.prompt, input.modules, &service_param_lines);
    if !module_tool_lines.is_empty() {
        notes.module_tools = format!("{}\n{}", notes.module_tools, module_tool_lines.join("\n"));
    }
    let catalog = catalog_of(&allowed, &table, input.commands);
    SeatFace {
        allowed,
        catalog,
        modules: table,
        notes,
        handlers: plan.handlers,
        driver: plan.driver,
    }
}
