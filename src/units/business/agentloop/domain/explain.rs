//! 目的：工具面的可解释视图——各会话事实来源交出哪些 id、这一段准不准、面上有没有总表不认识的 id。
//! 管：ExplainInput / ExplainReport 的形状与纯函数 explain（与装配同源：同一份 face_ids 投影、同一份策略判定）。
//! 不管：取数（在 runtime 的 explain_tools 动作）；打印（在呈现层）；策略语义（在 policy）。
//! 联动：装配与解释共用 `assemble::open_ids`，判定用 `policy::verdict_of`，两处都不许另写一套。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::units::business::agentloop::domain::assemble::{
    face_ids, service_ops_of, serviced_tools,
};
use crate::units::business::agentloop::domain::member_tools::{
    ModuleTools, service_ops_for_modules, tool_table,
};
use crate::units::business::agentloop::domain::policy::{ToolRequest, Verdict, verdict_of};
use crate::units::business::catalog::modules::api::Module;
use crate::units::business::residents::api::ServiceView;
use crate::units::business::session_model::api::Loops;
use crate::units::business::tools::api::ToolBook;

/// 目的：解释一席工具面要的全部形状事实（都由调用方从会话 meta 与各端口取来，本函数不碰 IO）。
pub struct ExplainInput<'a> {
    /// 目的：会话类型 id（只用于报告）。
    pub kind: &'a str,
    /// 目的：这一回合在哪个流程段。
    pub loop_id: &'a str,
    /// 目的：这一回合的参与者 id。
    pub role: &'a str,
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
    /// 目的：常驻服务视图（只有已就绪的服务才有操作可交）。
    pub services: &'a [ServiceView],
    /// 目的：段与角色的声明表。
    pub loops: &'a Loops,
    /// 目的：工具总表（判「面里的 id 有没有形状」）。
    pub book: &'a ToolBook,
    /// 目的：组合根命令簿（按它的 toolbook 算开放配置命中的 id）。
    pub commands: &'a crate::units::business::tools::api::CommandBook,
    /// 目的：这一席可能收进提示词的**静态文本**（段标签, 原文）；空 = 不查「文本点名了面外的工具」。
    pub texts: &'a [(String, String)],
}

/// 目的：面里一个 id 的授权判定。
#[derive(Debug, Clone, Serialize)]
pub struct ToolLine {
    /// 目的：工具 id。
    pub tool: String,
    /// 目的：判定三档之一：allow / ask / deny。
    pub verdict: String,
    /// 目的：为什么是这个判定（抑制它的是哪一段的哪条能力组、或为什么不用问）。
    pub why: String,
}

/// 目的：一处**文本与面不一致**：提示词文本点了这个 id，这一席的面里却没有它。
///   （来源：机制说明写死了工具名、模块说明提了别的模块的工具、段被 deny 抑制后文本还在。）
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
    /// 目的：会话类型 id。
    pub kind: String,
    /// 目的：流程段 id。
    pub loop_id: String,
    /// 目的：参与者 id。
    pub role: String,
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
    /// 目的：这一段抑制的能力组（Loop.deny）。
    pub deny: Vec<String>,
    /// 目的：这一段要用户点头的动作 id（Loop.ask）。
    pub ask: Vec<String>,
    /// 目的：可调面（会话事实来源并出的 id）——**放行面**，这一席真能调的。
    pub face: Vec<String>,
    /// 目的：**声明面**（进请求体工具声明槽与提示词清单的那份）；与 `face` 同源同值。
    pub declared: Vec<String>,
    /// 目的：逐 id 的判定。
    pub tools: Vec<ToolLine>,
    /// 目的：面里但工具总表与模块工具表都没有的 id（执行侧会当未知工具拒）。
    pub orphans: Vec<String>,
    /// 目的：提示词文本点名了面外的工具（模型会照着调，调一次拒一次）。
    pub leaks: Vec<Leak>,
    /// 目的：这次解释发现的不一致（段没在册、没有可调工具等）。
    pub notes: Vec<String>,
}

/// 目的：按形状事实重算一席工具面，并逐 id 给出判定（与真实装配同源，不另写判定）。
/// 参数：input = 会话形状事实（见 ExplainInput）。
/// 返回：报告（面、逐 id 判定、孤儿、不一致）。
pub fn explain(input: ExplainInput<'_>) -> ExplainReport {
    let mut table = tool_table(input.modules);
    let started = service_ops_for_modules(service_ops_of(input.services), input.modules);
    serviced_tools(&started, &mut table);
    let mut wanted: Vec<String> = input.mode_tools.to_vec();
    wanted.extend(input.policy_tools.iter().cloned());
    wanted.extend(input.injected_tools.iter().cloned());
    let face = face_ids(&wanted, &table, input.commands);
    let declared = face.clone();
    let (deny, ask) = match input.loops.of(input.loop_id) {
        Some(seg) => (seg.deny.clone(), seg.ask.clone()),
        None => (Vec::new(), Vec::new()),
    };
    let mut notes: Vec<String> = Vec::new();
    if input.loops.of(input.loop_id).is_none() {
        notes.push(format!(
            "流程段 {} 不在册（systools/loops.yaml）：没有段级抑制与点头规则",
            input.loop_id
        ));
    } else if input.loops.cast_of(input.loop_id, input.role).is_none() {
        notes.push(format!(
            "角色 {} 不在这一段（{}）的参与者位里",
            input.role, input.loop_id
        ));
    }
    if face.is_empty() {
        notes.push(
            "这一席没有任何可调工具（模式、策略、模块与创建者注入都没有交出工具）".to_string(),
        );
    }
    let mut tools: Vec<ToolLine> = Vec::new();
    let mut orphans: Vec<String> = Vec::new();
    for id in &declared {
        let req = ToolRequest {
            tool: id,
            allowed: &face,
            loop_id: input.loop_id,
            role: input.role,
        };
        let (verdict, why) = match verdict_of(input.loop_id, &deny, &ask, &req) {
            Verdict::Allow => (
                "allow",
                format!(
                    "这一段（{}）不抑制它，也没有把它列进要点头的动作",
                    input.loop_id
                ),
            ),
            Verdict::Ask { why } => ("ask", why),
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
        kind: input.kind.to_string(),
        loop_id: input.loop_id.to_string(),
        role: input.role.to_string(),
        agent: input.agent.to_string(),
        workspace: input.workspace_name.map(str::to_string),
        mode_tools: input.mode_tools.to_vec(),
        policy_tools: input.policy_tools.to_vec(),
        injected_tools: input.injected_tools.to_vec(),
        deny,
        ask,
        face,
        declared,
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
    use crate::units::business::session_model::api::{Cast, FS_WRITE, Loop};

    fn declared() -> Loops {
        Loops {
            roles: vec!["worker".to_string()],
            loops: vec![Loop {
                id: "talk".to_string(),
                builder: Some("discuss".to_string()),
                cast: vec![Cast {
                    role: "worker".to_string(),
                    min: 1,
                    tools: vec!["say".to_string()],
                }],
                deny: vec![FS_WRITE.to_string()],
                ask: Vec::new(),
                accepts: Vec::new(),
                produces: None,
            }],
        }
    }

    fn book() -> ToolBook {
        let text = [
            "read: {desc: 读}",
            "write: {desc: 写}",
            "delete: {desc: 删}",
            "list: {desc: 列}",
            "grep: {desc: 搜}",
            "edit: {desc: 改}",
            "patch: {desc: 补}",
            "say: {desc: 说}",
        ]
        .join("\n");
        yaml_serde::from_str(&text).expect("工具表要解析得了")
    }

    fn shape<'a>(loops: &'a Loops, book: &'a ToolBook, mode: &'a [String]) -> ExplainInput<'a> {
        ExplainInput {
            kind: "single",
            loop_id: "talk",
            role: "worker",
            agent: "alice",
            mode_tools: mode,
            policy_tools: &[],
            injected_tools: &[],
            workspace_name: None,
            modules: &[],
            services: &[],
            loops,
            book,
            commands: crate::presentation::cli::catalog::command_book().expect("命令簿可构建"),
            texts: &[],
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn leaks_are_ids_the_text_names_but_the_face_lacks() {
        let (loops, book) = (declared(), book());
        let open = ids(&["read", "say"]);
        let texts = [
            (
                "机制说明".to_string(),
                "先用 read 看清现场，再交给 edit 收尾".to_string(),
            ),
            ("模块说明".to_string(), "already 不是工具名".to_string()),
        ];
        let mut input = shape(&loops, &book, &open);
        input.texts = &texts;
        let report = explain(input);
        assert_eq!(report.leaks.len(), 1, "{:?}", report.leaks);
        assert_eq!(report.leaks[0].segment, "机制说明");
        assert_eq!(report.leaks[0].tool, "edit");

        let bare = explain(shape(&loops, &book, &open));
        assert!(bare.leaks.is_empty());
        assert!(
            bare.notes.iter().any(|n| n.contains("没有提供提示词文本")),
            "{:?}",
            bare.notes
        );
    }

    #[test]
    fn mode_tools_are_the_face_and_keep_loop_verdicts() {
        let (loops, book) = (declared(), book());
        let open = ids(&["read", "say", "write"]);
        let report = explain(shape(&loops, &book, &open));
        assert_eq!(report.face, open, "放行面就是会话模式固定工具命中的 id");
        assert_eq!(report.declared, open, "两面同源");
        assert_eq!(report.mode_tools, open);
        let write = report
            .tools
            .iter()
            .find(|t| t.tool == "write")
            .expect("write 被开放，应有判定");
        assert_eq!(write.verdict, "deny", "段 deny 在授权层判，不从面里删");
        assert!(report.orphans.is_empty(), "{:?}", report.orphans);
    }

    #[test]
    fn a_segment_outside_the_table_is_called_out() {
        let (loops, book) = (declared(), book());
        let open = ids(&["read"]);
        let mut input = shape(&loops, &book, &open);
        input.loop_id = "nowhere";
        let report = explain(input);
        assert!(
            report.notes.iter().any(|n| n.contains("不在册")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn an_empty_tool_face_is_called_out() {
        let (loops, book) = (declared(), book());
        let open: Vec<String> = Vec::new();
        let report = explain(shape(&loops, &book, &open));
        assert!(report.face.is_empty());
        assert!(
            report.notes.iter().any(|n| n.contains("没有任何可调工具")),
            "{:?}",
            report.notes
        );
    }
}
