//! 目的：工具面的可解释视图——各会话事实来源交出哪些 id、每个 id 是否在放行面、面上有没有总表不认识的 id。
//! 管：ExplainInput / ExplainReport 的形状与纯函数 explain（与装配同源：同一份 face_ids 投影、同一份策略判定）。
//! 不管：取数（在 runtime 的 explain_tools 动作）；打印（在呈现层）；策略语义（在 policy）。
//! 联动：装配与解释共用 `assemble::face_ids`，判定用 `policy::verdict_of`，两处都不许另写一套。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::units::business::agentloop::domain::assemble::{
    add_connection_tables, face_ids, service_ops_of, serviced_tools,
};
use crate::units::business::agentloop::domain::member_tools::{
    ModuleTools, declared_for, service_ops_for_modules, tool_table,
};
use crate::units::business::agentloop::domain::policy::{ToolRequest, Verdict, verdict_of};
use crate::units::business::catalog::modules::api::Module;
use crate::units::business::residents::api::{ConnectionView, ServiceView};
use crate::units::pure::registry_model::api::ToolMode;
use solomni_cli::ToolBook;

/// 目的：解释一席工具面要的全部形状事实（都由调用方从会话 meta 与各端口取来，本函数不碰 IO）。
pub struct ExplainInput<'a> {
    /// 目的：当前回合是哪个 agent。
    pub agent: &'a str,
    /// 目的：会话模式固定的核心工具组。
    pub mode_tools: &'a [String],
    /// 目的：工作树策略带来的固定工具组（versioned = work_*；plain = 无）。
    pub policy_tools: &'a [String],
    /// 目的：创建者在创建这个会话时注入的会话协议工具。
    pub injected_tools: &'a [String],
    /// 目的：工作名；没有工作区为空。
    pub workspace_name: Option<&'a str>,
    /// 目的：这个 agent 装的模块。
    pub modules: &'a [Module],
    /// 目的：该 agent 成员的 MCP 连接 id（只把已批准基线的工具并入工具面）。
    pub connections: &'a [String],
    /// 目的：核心级 MCP 连接视图（暴露面只取已批准基线）。
    pub connection_views: &'a [ConnectionView],
    /// 目的：常驻服务视图的暴露面（就绪且有批准基线 = 已批准定义；未就绪或无基线 = 静态声明的操作）。
    pub services: &'a [ServiceView],
    /// 目的：工具总表（判「面里的 id 有没有形状」）。
    pub book: &'a ToolBook,
    /// 目的：组合根命令簿（按它的 toolbook 算开放配置命中的 id）。
    pub commands: &'a solomni_cli::CommandBook,
    /// 目的：这一席可能收进提示词的**静态文本**（文本标签, 原文）；空 = 不查「文本点名了面外的工具」。
    pub texts: &'a [(String, String)],
    /// 目的：会话当前的工具调用形态（决定 declared 的投影）。
    pub mode: ToolMode,
}

/// 目的：面里一个 id 的授权判定。
#[derive(Debug, Clone, Serialize)]
pub struct ToolLine {
    /// 目的：工具 id。
    pub tool: String,
    /// 目的：判定三档之一：allow / ask / deny。
    pub verdict: String,
    /// 目的：为什么是这个判定（在放行面里，或不在）。
    pub why: String,
}

/// 目的：一处**文本与面不一致**：提示词文本点了这个 id，这一席的面里却没有它。
///   （来源：机制说明写死了工具名、模块说明提了别的模块的工具。）
#[derive(Debug, Clone, Serialize)]
pub struct Leak {
    /// 目的：哪段文本点的名（段标签）。
    pub segment: String,
    /// 目的：被点名、但不在这一席可调面里的工具 id。
    pub tool: String,
}

/// 目的：一次工具面解释的完整报告。
#[derive(Debug, Clone, Serialize)]
pub struct ExplainReport {
    /// 目的：agent 实例名。
    pub agent: String,
    /// 目的：工作名（没有工作区为空）。
    pub workspace: Option<String>,
    /// 目的：会话模式固定的核心工具组。
    pub mode_tools: Vec<String>,
    /// 目的：工作树策略带来的固定工具组。
    pub policy_tools: Vec<String>,
    /// 目的：创建者注入的会话协议工具。
    pub injected_tools: Vec<String>,
    /// 目的：可调面（会话事实来源并出的 id）——**放行面**，这一席真能调的。
    pub face: Vec<String>,
    /// 目的：**声明面**——按 mode 从能力面投影出的原生 tools[] 子集。
    pub declared: Vec<String>,
    /// 目的：当前会话的工具调用形态。
    pub mode: ToolMode,
    /// 目的：逐 id 的判定。
    pub tools: Vec<ToolLine>,
    /// 目的：面里但工具总表与模块工具表都没有的 id（执行侧会当未知工具拒）。
    pub orphans: Vec<String>,
    /// 目的：提示词文本点名了面外的工具（模型会照着调，调一次拒一次）。
    pub leaks: Vec<Leak>,
    /// 目的：这次解释发现的不一致（没有可调工具、文本缺少等）。
    pub notes: Vec<String>,
}

/// 目的：按形状事实重算一席工具面，并逐 id 给出判定（与真实装配同源，不另写判定）。
/// 参数：input = 会话形状事实（见 ExplainInput）。
/// 返回：报告（面、逐 id 判定、孤儿、不一致）。
pub fn explain(input: ExplainInput<'_>) -> ExplainReport {
    let mut table = tool_table(input.modules);
    let mut started = service_ops_for_modules(service_ops_of(input.services), input.modules);
    let link_ops = add_connection_tables(&mut table, input.connections, input.connection_views);
    started.extend(link_ops);
    serviced_tools(&started, &mut table);
    let mut wanted: Vec<String> = input.mode_tools.to_vec();
    wanted.extend(input.policy_tools.iter().cloned());
    wanted.extend(input.injected_tools.iter().cloned());
    let face = face_ids(&wanted, &table, input.commands);
    let declared = declared_for(input.mode, &face, input.commands);
    let mut notes: Vec<String> = Vec::new();
    if face.is_empty() {
        notes.push(
            "这一席没有任何可调工具（模式、策略、模块与创建者注入都没有交出工具）".to_string(),
        );
    }
    let mut tools: Vec<ToolLine> = Vec::new();
    let mut orphans: Vec<String> = Vec::new();
    for id in &face {
        let req = ToolRequest {
            tool: id,
            allowed: &face,
        };
        let (verdict, why) = match verdict_of(&req) {
            Verdict::Allow => ("allow", "在放行面里，没有额外授权规则".to_string()),
            Verdict::Deny(why) => ("deny", why),
        };
        if input.book.get(id).is_none() && !is_module_tool(&table, id) {
            orphans.push(id.clone());
        }
        tools.push(ToolLine {
            tool: id.clone(),
            verdict: verdict.to_string(),
            why,
        });
    }
    // 文本与面的对账：文本点了名、面里没有 = 模型会照着调、调一次拒一次。
    let mut leaks: Vec<Leak> = Vec::new();
    if input.texts.is_empty() {
        notes.push("没有提供提示词文本：本次不查「文本点名了面外的工具」".to_string());
    } else {
        let known = known_ids(input.book, &table);
        for (segment, text) in input.texts {
            for id in &known {
                if face.iter().any(|known| known == id) {
                    continue;
                }
                if mentions(text, id) {
                    leaks.push(Leak {
                        segment: segment.clone(),
                        tool: id.clone(),
                    });
                }
            }
        }
        leaks.dedup_by(|a, b| a.segment == b.segment && a.tool == b.tool);
    }
    ExplainReport {
        agent: input.agent.to_string(),
        workspace: input.workspace_name.map(str::to_string),
        mode_tools: input.mode_tools.to_vec(),
        policy_tools: input.policy_tools.to_vec(),
        injected_tools: input.injected_tools.to_vec(),
        face,
        declared,
        mode: input.mode,
        tools,
        orphans,
        leaks,
        notes,
    }
}

/// 目的：这条判据能认出的全部 id：工具总表的 id + 模块工具表里的限定 id（`模块.工具` / `模块.操作`）。
/// 参数：book = 工具总表；table = 模块工具表。
/// 返回：去重后的 id 列表（顺序固定，便于报告逐字复现）。
fn known_ids(book: &ToolBook, table: &BTreeMap<String, ModuleTools>) -> Vec<String> {
    let mut ids: Vec<String> = book.keys().cloned().collect();
    for (module, mt) in table {
        for name in mt.commands.keys().chain(mt.services.keys()) {
            ids.push(format!("{}.{}", module, name));
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

/// 目的：文本有没有按**词边界**点名某个 id（`read` 不该命中 `already`；`render.corpus` 按整词算一个词）。
/// 参数：text = 段文本；id = 工具 id。
/// 返回：点名了为 true。
fn mentions(text: &str, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
        .any(|word| word == id)
}

/// 目的：一个限定 id（模块.工具 或 模块.服务.操作）在不在这一席的模块工具表里。
/// 参数：table = 模块工具表；id = 面里的限定 id。
/// 返回：有形状为 true；模块没装或工具没声明为 false。
fn is_module_tool(table: &BTreeMap<String, ModuleTools>, id: &str) -> bool {
    let Some((module, name)) = id.split_once('.') else {
        return false;
    };
    match table.get(module) {
        Some(mt) => mt.commands.contains_key(name) || mt.services.contains_key(name),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> ToolBook {
        let text = [
            "shell: {desc: 跑命令}",
            "submit_report: {desc: 回报}",
            "tool_search: {desc: 找工具}",
            "tool_help: {desc: 看用法}",
            "tool_call: {desc: 调工具}",
        ]
        .join("\n");
        yaml_serde::from_str(&text).expect("工具表要解析得了")
    }

    fn shape<'a>(book: &'a ToolBook, mode: &'a [String]) -> ExplainInput<'a> {
        ExplainInput {
            agent: "alice",
            mode_tools: mode,
            policy_tools: &[],
            injected_tools: &[],
            workspace_name: None,
            modules: &[],
            connections: &[],
            connection_views: &[],
            services: &[],
            book,
            commands: crate::presentation::cli::catalog::command_book().expect("命令簿可构建"),
            texts: &[],
            mode: ToolMode::Standard,
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn leaks_are_ids_the_text_names_but_the_face_lacks() {
        let book = book();
        let open = ids(&["shell", "submit_report"]);
        let texts = [
            (
                "机制说明".to_string(),
                "先用 shell 看清现场，再交给 tool_search 收尾".to_string(),
            ),
            ("模块说明".to_string(), "already 不是工具名".to_string()),
        ];
        let mut input = shape(&book, &open);
        input.texts = &texts;
        let report = explain(input);
        assert_eq!(report.leaks.len(), 1, "{:?}", report.leaks);
        assert_eq!(report.leaks[0].segment, "机制说明");
        assert_eq!(report.leaks[0].tool, "tool_search");

        let bare = explain(shape(&book, &open));
        assert!(bare.leaks.is_empty());
        assert!(
            bare.notes.iter().any(|n| n.contains("没有提供提示词文本")),
            "{:?}",
            bare.notes
        );
    }

    #[test]
    fn mode_tools_are_the_face_and_every_entry_is_allowed() {
        let book = book();
        let open = ids(&["shell", "submit_report"]);
        let report = explain(shape(&book, &open));
        assert_eq!(report.face, open, "能力面就是会话模式固定工具命中的 id");
        assert_eq!(report.declared, open, "standard 下两个核心工具都进声明面");
        assert_eq!(report.mode_tools, open);
        assert!(
            report.tools.iter().all(|t| t.verdict == "allow"),
            "默认策略没有额外授权规则：{:?}",
            report.tools
        );
        assert!(report.orphans.is_empty(), "{:?}", report.orphans);
    }

    #[test]
    fn an_empty_tool_face_is_called_out() {
        let book = book();
        let open: Vec<String> = Vec::new();
        let report = explain(shape(&book, &open));
        assert!(report.face.is_empty());
        assert!(
            report.notes.iter().any(|n| n.contains("没有任何可调工具")),
            "{:?}",
            report.notes
        );
    }
}
