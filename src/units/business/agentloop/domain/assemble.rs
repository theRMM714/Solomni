//! 目的：会话装配的纯派生与**唯一的工具面装配机**——来源交 id、去重成面、已就绪服务操作归组、说明块。
//! 管：`assemble`（一席工具面的整装）与 `service_ops_of` / `serviced_tools` 这两个纯函数。
//! 不管：来源的实现（`sources`）；工具总表与机制声明（在 `session_model`）；会话对象的拼装（在 `super::assembly`）。
//! 联动：`super::assembly`、核心操作回路、核心核实、回合换席（`MemberTools::install_seat`）都调 `assemble`，不得各写一份。

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::units::business::agentloop::domain::member_tools::{
    ModuleTools, ServiceOp, service_ops_for_modules, tool_table,
};
use crate::units::business::agentloop::domain::sources::build_sources;
use crate::units::business::catalog::modules::api::Module;
use crate::units::business::prompt::api::Prompt;
use crate::units::business::residents::api::{ResidentOps, ServiceState, ServiceView};
use crate::units::business::session_model::api::{Loops, SOURCE_MODULE, ToolSource, TurnCtx};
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

/// 目的：装配一席工具面要的**全部输入**：回合上下文 + 来源 id + 会话侧的模块/沙箱 + 三个端口面。
pub struct FaceInput<'a> {
    /// 目的：这一回合在哪个流程段（loop 来源按它查参与者位的机制动作）。
    pub loop_id: &'a str,
    /// 目的：这一回合的参与者 id。
    pub role: &'a str,
    /// 目的：当前回合是哪个 agent。
    pub agent: &'a str,
    /// 目的：工作区 id；没有工作区为空。
    pub workspace_name: Option<&'a str>,
    /// 目的：这个 agent 的能力组。
    pub abilities: &'a [String],
    /// 目的：显式开放给 Agent 的命令/工具模式；None = 沿用来源声明。
    pub open_commands: Option<&'a [String]>,
    /// 目的：会话类型 id。
    pub profile: &'a str,
    /// 目的：挂哪些工具来源（来源 id）。
    pub source_ids: &'a [String],
    /// 目的：会话类型展开进会话的 system 工具 id。
    pub system_tools: &'a [String],
    /// 目的：流程段与角色的声明表（loop 来源在装配期按它拍平；核实环境给 None）。
    pub loops: Option<&'a Loops>,
    pub modules: &'a [Module],
    pub bench: &'a Bench,
    pub prompt: &'a dyn Prompt,
    pub residents: &'a dyn ResidentOps,
    /// 目的：这个参与者位的工作台策略（按它开工具、执行者与回合钩子）；没有工作区的参与者位给 None。
    pub policy: Option<Arc<dyn crate::units::business::workbench::api::BenchPolicy>>,
    /// 目的：工作台策略参数（会话声明里那一段不透明 JSON；策略自己解释）。
    pub workspace_params: &'a serde_json::Value,
}

/// 目的：一席工具面装配出的**纯值**：发放名单、模块工具表、说明块与共享区工具的执行者。
/// 约束：`modules` 与 `with_modules` 必须同一次装配产出——模块表发了、说明块却说没有，模型会瞎试。
pub struct SeatFace {
    pub role: String,
    /// 目的：这一席**真能调**的 id（参与者位的动作 + 段 deny 删面之后的结果）：执行校验与回执读它。
    pub allowed: Vec<String>,
    /// 目的：**声明面**——这一会话恒定的一份 id（进请求体的工具声明槽与提示词清单）。
    /// 约束：它恒为 `allowed` 的超集：别席的机制动作与被本段抑制的能力组照样声明，
    ///    由授权层判「这一刻不准调」，不从在场性里减掉——声明一变，前缀就整段重付。
    pub declared: Vec<String>,
    pub modules: BTreeMap<String, ModuleTools>,
    pub with_modules: bool,
    /// 目的：这次装配挂了哪些来源（诊断用：`tools explain` 与日志据此说清 id 从哪来）。
    /// 约束：现在只由装配写给将来；还没有读它的诊断命令。
    #[allow(dead_code)]
    pub sources: Vec<String>,
    pub notes: ToolNotes,
    pub handlers: Vec<Arc<dyn ToolHandler>>,
    /// 目的：这一席的回合边界钩子（版本化策略才有）；引擎只按它调，不认识版本库。
    pub driver: Option<Arc<dyn crate::units::business::workbench::api::BenchDriver>>,
}

/// 目的：显式开放模式命中的工具 id：精确 id、`*` 全量或前缀 `*`；模块工具按 `<模块>.<工具>` 计入。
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

fn open_ids(patterns: &[String], table: &BTreeMap<String, ModuleTools>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(book) = crate::units::business::tools::api::CommandBook::builtin() {
        for id in book.toolbook().keys() {
            if open_allows(patterns, id) && !out.contains(id) {
                out.push(id.clone());
            }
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

/// 目的：**会话唯一的工具面装配机**：来源交 id → 去重成面 → 共享区执行者 → 模块工具表与已就绪服务 → 说明块。
/// 约束：别的路径（核心操作、核心核实、回合换席）都调这里，不得各写一份；`install_seat` 也用它现拼一席。
pub fn assemble(input: FaceInput<'_>) -> SeatFace {
    let ctx = TurnCtx {
        loop_id: Some(input.loop_id).filter(|id| !id.is_empty()),
        agent_id: input.agent,
        abilities: input.abilities,
        profile: input.profile,
        workspace: input.workspace_name,
    };
    let with_modules =
        input.source_ids.iter().any(|id| id == SOURCE_MODULE) || input.open_commands.is_some();
    let mut table = tool_table(input.modules);
    let started = if with_modules {
        service_ops_for_modules(
            service_ops_of(&input.residents.services().unwrap_or_default()),
            input.modules,
        )
    } else {
        BTreeMap::new()
    };
    let (module_tool_lines, service_param_lines) = serviced_tools(&started, &mut table);
    // 段来源的动作在装配期拍平成值：来源只回答在场，运行期不再查段表。
    let loop_tools = input
        .loops
        .and_then(|loops| loops.cast_of(input.loop_id, input.role))
        .map(|cast| cast.tools.clone())
        .unwrap_or_default();
    // 声明面要的另一个口径：loop 来源交**全体参与者位**的机制动作并集，不看这一席（见 Loops::mechanism_ids）。
    let loop_declared = input
        .loops
        .map(|loops| loops.mechanism_ids())
        .unwrap_or_default();
    // 工作台策略开这一席：共享区动作名单、它们的执行者、回合边界钩子——会话不认识版本库。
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
    let (allowed, declared, used) = if let Some(patterns) = input.open_commands {
        let open = open_ids(patterns, &table);
        let used = if open.is_empty() {
            Vec::new()
        } else {
            vec!["open".to_string()]
        };
        (open.clone(), open, used)
    } else {
        let sources = build_sources(
            input.source_ids,
            &table,
            input.system_tools,
            &loop_tools,
            &plan.tools,
        );
        let (allowed, used) = face_of(&ctx, &sources);
        // 段抑制的能力组在装配期就从面里减掉：提示词清单、原生声明槽与执行校验看到的是同一个可调面。
        let deny = input
            .loops
            .and_then(|loops| loops.of(input.loop_id))
            .map(|seg| seg.deny.clone())
            .unwrap_or_default();
        let (allowed, _suppressed) = suppress(allowed, &deny);
        // 声明面：同一批来源与同一份模块/服务快照，只换两处口径——loop 来源交全体机制动作、不做段 deny
        // 删面。它必须跨席逐字节一致：工具声明处在请求体最前，任何一位变化都让整段历史重付。
        let declared_sources = build_sources(
            input.source_ids,
            &table,
            input.system_tools,
            &loop_declared,
            &plan.tools,
        );
        let (declared, _declared_sources_used) = face_of(&ctx, &declared_sources);
        (allowed, declared, used)
    };
    let handlers = plan.handlers;
    let driver = plan.driver;
    let mut notes = tool_notes(
        input.prompt,
        input.bench,
        if with_modules { input.modules } else { &[] },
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
        with_modules,
        sources: used,
        notes,
        handlers,
        driver,
    }
}

/// 目的：每个来源这一刻交出的 id（按来源顺序，交空的不记）——`face_of` 与工具面诊断共用这一处求值。
/// 参数：ctx = 回合上下文；sources = 这一席挂的来源实例。
/// 返回：(来源 id, 它交的 id)；同一个 id 出现在多个来源里即「同 id 多来源」。
pub fn offers_of(ctx: &TurnCtx<'_>, sources: &[Arc<dyn ToolSource>]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for source in sources {
        let ids = source.offer(ctx);
        if ids.is_empty() {
            continue;
        }
        out.push((source.id().to_string(), ids));
    }
    out
}

/// 目的：把各来源交出的 id 并成这一回合的工具面：按来源顺序去重，并记下真正交过 id 的来源。
/// 参数：offers = `offers_of` 的结果（顺序即面序）。
/// 返回：(工具面 id, 交过 id 的来源 id)。
pub fn merge_offers(offers: &[(String, Vec<String>)]) -> (Vec<String>, Vec<String>) {
    let mut allowed: Vec<String> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for (source, ids) in offers {
        if ids.is_empty() {
            continue;
        }
        if !used.iter().any(|s| s == source) {
            used.push(source.clone());
        }
        for id in ids {
            if !allowed.contains(id) {
                allowed.push(id.clone());
            }
        }
    }
    (allowed, used)
}

/// 目的：把来源交出的 id 并成这一回合的工具面：按来源顺序去重，并记下真正交过 id 的来源。
/// 参数：ctx = 回合上下文；sources = 这一席挂的来源实例（顺序即面序）。
/// 返回：(工具面 id, 交过 id 的来源 id)。
pub fn face_of(ctx: &TurnCtx<'_>, sources: &[Arc<dyn ToolSource>]) -> (Vec<String>, Vec<String>) {
    merge_offers(&offers_of(ctx, sources))
}

/// 目的：按段的 deny 把来源并出来的面减成**可调面**：返回（留下的 id，被抑制的 id）。
/// 参数：face = 来源并出来的 id；deny = 段抑制的能力组。
/// 约束：抑制清单由 `policy::ids_of` 给出——发放与抑制共用同一份能力组→工具 id 映射，不另写一份。
pub fn suppress(face: Vec<String>, deny: &[String]) -> (Vec<String>, Vec<String>) {
    use crate::units::business::agentloop::domain::policy::ids_of;
    if deny.is_empty() {
        return (face, Vec::new());
    }
    let denied: Vec<&str> = deny
        .iter()
        .flat_map(|a| ids_of(a).iter().copied())
        .collect();
    let mut kept: Vec<String> = Vec::with_capacity(face.len());
    let mut suppressed: Vec<String> = Vec::new();
    for id in face {
        if denied.contains(&id.as_str()) {
            suppressed.push(id);
        } else {
            kept.push(id);
        }
    }
    (kept, suppressed)
}

/// 目的：测试用——按某个角色在它所在段里的全能力口径算工具面 id（生产路径只有 assemble）。
/// 约束：段按角色反查（取第一个含它的段）；模块来源恒空（测试只看声明与能力组），有工作区、无 system 工具。
#[cfg(test)]
pub fn role_face(loops: &Loops, role_id: &str) -> Vec<String> {
    use crate::units::business::session_model::api::{SOURCE_AGENT, SOURCE_LOOP, SOURCE_WORKSPACE};
    let found = loops
        .loops
        .iter()
        .find(|l| l.cast.iter().any(|c| c.role == role_id));
    let Some(loop_id) = found.map(|l| l.id.as_str()) else {
        return Vec::new();
    };
    let abilities: Vec<String> = crate::units::pure::registry_model::api::DEFAULT_ABILITIES
        .iter()
        .map(|s| s.to_string())
        .collect();
    let ctx = TurnCtx {
        loop_id: Some(loop_id),
        agent_id: "test",
        abilities: &abilities,
        profile: "single",
        workspace: Some("test"),
    };
    let ids: Vec<String> = [SOURCE_AGENT, SOURCE_LOOP, SOURCE_WORKSPACE]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let loop_tools = loops
        .cast_of(loop_id, role_id)
        .map(|c| c.tools.clone())
        .unwrap_or_default();
    let shared: Vec<String> = crate::units::business::workbench::api::SHARED_TOOLS
        .iter()
        .map(|s| s.to_string())
        .collect();
    let sources = build_sources(&ids, &BTreeMap::new(), &[], &loop_tools, &shared);
    let (face, _) = face_of(&ctx, &sources);
    let deny = loops
        .of(loop_id)
        .map(|l| l.deny.clone())
        .unwrap_or_default();
    suppress(face, &deny).0
}
