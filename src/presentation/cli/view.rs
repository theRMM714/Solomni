//! 目的：终端渲染：花名册、菜单、事件流与模型/供应商标签。
//! 管：把入站面的事实与事件词汇翻成终端行文。
//! 不管：命令解析、交互裁决、会话流。
//! 联动：`cli.rs`、`cli/gate.rs`、`docs/presentation/contracts.md`

use super::*;
use crate::presentation::faces::Faces;
use crate::units::business::collab::api::CollabEvent;

/// 目的：工具面解释的可读行文：会话形状、来源归属、逐 id 的判定，再补孤儿与不一致。
/// 参数：`v` = `explain_tools` 动作的回包（解释报告的 JSON）。
/// 返回：要打印的行（头信息 → 来源 → 逐 id → 孤儿 → 文本点名了面外的工具 → 注意）。
pub(super) fn explain_lines(v: &serde_json::Value) -> Vec<String> {
    let s = |key: &str| -> String {
        v.get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let strings = |key: &str| -> Vec<String> {
        v.get(key)
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let joined = |list: &[String]| -> String {
        if list.is_empty() {
            "无".to_string()
        } else {
            list.join("、")
        }
    };
    let mut out: Vec<String> = Vec::new();
    let workspace = s("workspace");
    out.push(format!(
        "[工具面] {} · 类型 {} · 段 {} · 角色 {}{}",
        s("agent"),
        s("kind"),
        s("loop_id"),
        s("role"),
        if workspace.is_empty() {
            String::new()
        } else {
            format!(" · 工作区 {}", workspace)
        }
    ));
    out.push(format!("  能力组 {}", joined(&strings("abilities"))));
    out.push(format!("  抑制（deny）{}", joined(&strings("deny"))));
    out.push(format!("  要点头（ask）{}", joined(&strings("ask"))));
    let offers: Vec<serde_json::Value> = v
        .get("sources")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    out.push(format!("  来源 {} 个", offers.len()));
    for offer in &offers {
        let id = offer
            .get("source")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let tools: Vec<String> = offer
            .get("tools")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        out.push(format!("    {} 交 {}", id, joined(&tools)));
    }
    let lines: Vec<serde_json::Value> = v
        .get("tools")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    out.push(format!("  面 {} 个 id", lines.len()));
    for line in &lines {
        let tool = line
            .get("tool")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let verdict = line
            .get("verdict")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let why = line
            .get("why")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let from: Vec<String> = line
            .get("from")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        out.push(format!("    {:<5} {} ← {}", verdict, tool, joined(&from)));
        out.push(format!("          {}", why));
    }
    // 声明面 − 放行面：这些 id 会出现在模型眼前（工具声明槽里），但这一席调会被供应商-side 的授权拒。
    let granted = strings("face");
    let declared_only: Vec<String> = strings("declared")
        .into_iter()
        .filter(|id| !granted.contains(id))
        .collect();
    if !declared_only.is_empty() {
        out.push(format!(
            "  声明了但这一席调不动（由授权层拦）{}",
            joined(&declared_only)
        ));
    }
    let orphans = strings("orphans");
    if !orphans.is_empty() {
        out.push(format!("  孤儿（面里有、总表没有）{}", joined(&orphans)));
    }
    // 文本点了名、面里没有：模型会照着调、调一次拒一次，是最该修的一类。
    let leaks: Vec<serde_json::Value> = v
        .get("leaks")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !leaks.is_empty() {
        out.push(format!("  文本点名了面外的工具 {} 处", leaks.len()));
        for leak in &leaks {
            let tool = leak
                .get("tool")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let segment = leak
                .get("segment")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            out.push(format!("    {} ← 提到它的是 {}", tool, segment));
        }
    }
    for note in strings("notes") {
        out.push(format!("  注意 {}", note));
    }
    out
}

/// 目的：启动页副行：终端转录中心、版本与根路径。
pub(super) fn startup_tagline() -> String {
    let root = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    format!("终端转录中心 · v{} · {}", env!("CARGO_PKG_VERSION"), root)
}

/// 目的：启动页事实行：agent 数、模块数、执行环境与核心默认模型各一格。
pub(super) fn startup_facts(faces: &Faces) -> Vec<String> {
    let agents = faces.registry.agents().map(|a| a.len()).unwrap_or(0);
    let modules = faces.modules.roster().map(|r| r.modules.len()).unwrap_or(0);
    let model = faces.registry.core_model().ok().flatten();
    vec![
        fact("agent", &agents.to_string()),
        fact("模块", &modules.to_string()),
        // 执行环境是创建会话时的必选项，启动页不再报一个全局默认值。
        fact("执行环境", "创建时选择"),
        fact("模型", model.as_deref().unwrap_or("（未设定）")),
    ]
}

/// 目的：状态行：就绪、核心默认模型与执行环境。
pub(super) fn startup_status(faces: &Faces) -> String {
    let model = faces.registry.core_model().ok().flatten();
    format!(
        "● 就绪 · 模型 {} · 执行环境创建时选择",
        model.as_deref().unwrap_or("（未设定）")
    )
}

fn fact(label: &str, value: &str) -> String {
    format!(
        "{} {}",
        term::ink(theme::Ink::Dim, label),
        term::bold(theme::Ink::Fg2, value)
    )
}

pub(super) fn print_roster(faces: &Faces) {
    let roster = match faces.modules.roster() {
        Ok(r) => r,
        Err(e) => {
            term::say(&format!("[错误] {}", e));
            return;
        }
    };
    // 运行能力报告与模块清单同源：按带围栏的本机档如实报（缺包不是崩溃，工具按执行环境不可用）。
    let sandbox = crate::units::business::sandbox::api::SandboxDecl::host();
    let report = match faces.work.runtime_report(&sandbox) {
        Ok(r) => r,
        Err(e) => {
            term::say(&format!("[错误] {}", e));
            return;
        }
    };
    term::say(&format!(
        "[发现] {}",
        if roster.modules.is_empty() {
            "（无模块）".to_string()
        } else {
            roster
                .modules
                .iter()
                .map(|m| m.manifest.id.clone())
                .collect::<Vec<_>>()
                .join(" · ")
        }
    ));
    for m in &roster.modules {
        term::say(&format!(
            "  {:<14} {}",
            m.manifest.id,
            first_line(&m.manifest.brief)
        ));
    }
    for r in &report.rejected {
        term::say(&format!("[拒收] {}", r));
    }
    for (id, caps) in &report.declared {
        term::say(&format!("  {:<14} 运行能力 {}", id, caps.join("、")));
    }
    if !report.available.is_empty() {
        let lib = report
            .available
            .iter()
            .map(|(id, vs)| format!("{} {}", id, vs.join("/")))
            .collect::<Vec<_>>()
            .join(" · ");
        term::say(&format!("[运行包] 执行环境 {}；包库：{}", report.side, lib));
    }
    for (id, caps) in &report.missing {
        term::say(&format!(
            "[缺运行包] 模块 {} 需要 {}；把包放进依赖文件夹 runtimes/（契约见 RUNTIME_SPEC.md）",
            id,
            caps.join("、")
        ));
    }
    // 虚拟机档的诊断：缺包之外（多版本未定版 / 定版不存在 / 路径冲突）会挡住「开始」，在这里如实说明。
    let hard: Vec<crate::units::business::work::api::RuntimeDiagnosis> = report
        .diagnoses
        .iter()
        .filter(|d| {
            !matches!(
                d,
                crate::units::business::work::api::RuntimeDiagnosis::Package(
                    crate::units::business::catalog::packages::api::Problem::Missing { .. }
                )
            )
        })
        .cloned()
        .collect();
    if !hard.is_empty() {
        term::say(&format!(
            "[执行环境诊断] {}（虚拟机档要先解决这些才能开始会话）",
            crate::units::business::work::api::diagnose_text(&hard)
        ));
    }
    for r in &report.rejected_packages {
        term::say(&format!("[运行包拒收] {}", r));
    }
}

pub(super) fn print_menu(faces: &Faces) {
    let agents = match faces.registry.agents() {
        Ok(a) => a,
        Err(e) => {
            term::say(&format!("[错误] {}", e));
            return;
        }
    };
    term::say("\n可唤起 agent（发言席只有 agent；模块是它的能力包）：");
    if agents.is_empty() {
        term::say("  （登记处还没有 agent：到 Web 界面「设置 → agent 管理」建一个）");
    }
    for a in &agents {
        term::say(&format!(
            "  {:<14} {} · 模型 {}",
            a.name,
            a.modules.join(" + "),
            model_label(a.model.as_deref())
        ));
    }
    term::say(&super::catalog::menu_text());
}

/// 目的：模型标签（CLI 展示文案；核心默认是登记处的概念，不是提示词）。
pub(super) fn model_label(model: Option<&str>) -> String {
    model
        .map(|m| m.to_string())
        .unwrap_or_else(|| "（核心默认）".to_string())
}

/// 目的：展示文案归呈现层：runtime 只给结构化事实（视图），怎么排版是这里的事。
pub(super) fn provider_line(p: &ProviderView) -> String {
    format!("{}  {}", p.id, p.base_url)
}

pub(super) fn model_line(m: &ModelView, core: Option<&str>) -> String {
    let mark = if core == Some(m.id.as_str()) {
        "（核心默认）"
    } else {
        ""
    };
    format!(
        "{}{}  {} → {}  [{}]",
        m.id, mark, m.name, m.api_model, m.provider
    )
}

/// 目的：事件渲染入口：交互终端走富渲染，非 TTY 走原样文本（脚本口径逐字不变）。
pub(super) fn render(events: &[SessionEvent]) {
    if term::tty() {
        term::live_clear();
        render_rich(events);
    } else {
        render_plain(events);
    }
}

fn head(glyph: &str, ink: theme::Ink, name: &str, verb: &str) -> String {
    let mut out = format!("{} {}", term::ink(ink, glyph), term::bold(ink, name));
    if !verb.is_empty() {
        out.push(' ');
        out.push_str(&term::ink(theme::Ink::Dim, verb));
    }
    out
}

fn render_rich(events: &[SessionEvent]) {
    for e in events {
        // 协作机制自己的事件（整理 / 待审 / 节点 / 回报 / 验收 / 交付）：词汇归协作单元，
        // 这里按它的 typed 视图画；认不出来的一律落回下面的通用臂。
        if let Some(ce) = CollabEvent::of(e) {
            render_collab_rich(&ce);
            continue;
        }
        match e {
            SessionEvent::Notice(n) => term::say(&format!(
                "{} {}",
                term::ink(theme::Ink::Dim, "·"),
                term::ink(theme::Ink::Dim, n)
            )),
            SessionEvent::Transcript(lines) => render_lines(lines),
            SessionEvent::Working { agent } => {
                if let Some(a) = agent {
                    term::say(&format!(
                        "{} {}",
                        term::ink(theme::Ink::Ice2, "●"),
                        term::ink(theme::Ink::Dim, &format!("{} 开始干活，稍等", a))
                    ));
                }
            }
            SessionEvent::DecisionCard { card, .. } => term::say(&format!(
                "{} {} {}",
                term::ink(theme::Ink::Amber, "◈"),
                term::bold(theme::Ink::Amber, &card.message.title),
                term::ink(
                    theme::Ink::Dim,
                    &format!("（{} 在等你作答）", card.envelope.name)
                )
            )),
            SessionEvent::DecisionAnswer(a) => term::say(&format!(
                "{} {}",
                term::ink(theme::Ink::Dim, "·"),
                term::ink(
                    theme::Ink::Dim,
                    &format!("{} 答了 {}：选了 {}", a.by, a.card, a.option)
                )
            )),
            SessionEvent::DecisionVoid { cards, reason } => term::say(&format!(
                "{} {}",
                term::ink(theme::Ink::Dim, "·"),
                term::ink(
                    theme::Ink::Dim,
                    &format!(
                        "作废 {} 张没答的卡（{}）：{}",
                        cards.len(),
                        cards.join("、"),
                        reason
                    )
                )
            )),
            SessionEvent::Usage { usage, .. } => term::status(&format!(
                "● 上下文 {}/{}（{}）",
                tokens(usage.total_tokens),
                tokens(usage.window),
                if usage.exact { "实计" } else { "估算" }
            )),
            // 短暂事件（流式增量 / 工具调用）进的是同一份事件的实时副本：转录行随后就到，这里不重复打。
            SessionEvent::Delta { .. } | SessionEvent::ToolCall(_) => {}
            // 别的机制推来的行：本层不认识它的含义（渲染归发起方），这里不猜。
            SessionEvent::Push { .. } | SessionEvent::Ended | SessionEvent::Rewound { .. } => {}
        }
    }
}

/// 目的：协作机制的富文本渲染：整理 / 待审 / 节点派发 / 回报 / 验收 / 交付（讨论结束与总结不打：它们有自己的转录行）。
/// 约束：这是**协作机制自己的呈现**，会话层不认识这些变体（见 src/units/business/transcript/domain/events.rs 的 Push 契约）。
fn render_collab_rich(ce: &CollabEvent) {
    match ce {
        CollabEvent::Plan(plan) => {
            term::say(&head("▸", theme::Ink::Ice2, "整理", ""));
            for row in plan.lines() {
                term::say(&format!("  {}", row));
            }
        }
        CollabEvent::PlanReview { plan, chain } => {
            term::say(&head("◈", theme::Ink::Amber, "待审", "同意之后才开工"));
            for row in plan.lines() {
                term::say(&format!("  {}", row));
            }
            for n in &chain.nodes {
                term::say(&format!(
                    "  {} {} {}",
                    term::ink(theme::Ink::Dim, &format!("[{}]", n.id)),
                    term::bold(theme::Ink::Fg2, &n.title),
                    term::ink(theme::Ink::Dim, &format!("→ {}", n.assignee))
                ));
            }
        }
        CollabEvent::NodeStarted {
            node,
            sid,
            assignee,
        } => term::say(&format!(
            "{} {} {}",
            term::ink(theme::Ink::Ice2, "→"),
            term::bold(theme::Ink::Fg2, &format!("节点 {}", node)),
            term::ink(
                theme::Ink::Dim,
                &format!("子会话 {} · 负责人 {}", sid, assignee)
            )
        )),
        CollabEvent::Report { id, text, rework } => {
            let verb = if *rework > 0 {
                format!("返工第 {} 轮", rework)
            } else {
                String::new()
            };
            term::say(&head("◆", theme::Ink::Ice2, id, &verb));
            for row in text.lines() {
                term::say(&format!("  {}", row));
            }
        }
        CollabEvent::Review { items, raw } => {
            term::say(&head("◈", theme::Ink::Ice2, "验收", ""));
            if items.is_empty() {
                term::say(&format!(
                    "  {}",
                    term::ink(theme::Ink::Dim, "（清单解析失败，原文如下）")
                ));
                for row in raw.lines() {
                    term::say(&format!("  {}", term::ink(theme::Ink::Dim, row)));
                }
            }
            for i in items {
                let (glyph, ink) = check_mark(&i.status);
                term::say(&format!(
                    "  {} {} {}",
                    term::ink(ink, glyph),
                    i.item,
                    term::ink(theme::Ink::Dim, &i.note)
                ));
            }
        }
        CollabEvent::Delivery { ok, over_rework } => {
            let (glyph, ink, text) = if *ok {
                ("✓", theme::Ink::Green, "全部通过，交付用户。")
            } else if *over_rework {
                ("◈", theme::Ink::Amber, "返工超限仍未通过，交用户裁决。")
            } else {
                ("✗", theme::Ink::Red, "未能通过，详见上面的验收清单。")
            };
            term::say(&format!(
                "{} {}",
                term::ink(ink, glyph),
                term::ink(ink, text)
            ));
        }
        // 总结有自己的一行转录（[总结]），这里不重复打。
        CollabEvent::DiscussionDone { .. } | CollabEvent::Summary(_) => {}
    }
}

/// 目的：协作机制的朴素渲染（非交互 / 管道）：只把事实逐行打出来。
fn render_collab_plain(ce: &CollabEvent) {
    match ce {
        // 总结有自己的一行转录（[总结]），这里不重复打。
        CollabEvent::DiscussionDone { .. } | CollabEvent::Summary(_) => {}
        CollabEvent::NodeStarted {
            node,
            sid,
            assignee,
        } => term::say(&format!(
            "[派发] 节点 {} → 子会话 {}（负责人 {}）",
            node, sid, assignee
        )),
        CollabEvent::Plan(p) => term::say(&format!("[整理] \n{}", p)),
        CollabEvent::PlanReview { plan, chain } => {
            term::say(&format!("[待审] 方案如下，点「同意」才开工：\n{}", plan));
            for n in &chain.nodes {
                term::say(&format!(
                    "  - {}（{}）负责人 {} 依赖 {:?}",
                    n.id, n.title, n.assignee, n.deps
                ));
            }
        }
        CollabEvent::Report { id, text, rework } => {
            if *rework > 0 {
                term::say(&format!("[执行·返工{}] [{}] {}", rework, id, text));
            } else {
                term::say(&format!("[执行] [{}] {}", id, text));
            }
        }
        CollabEvent::Review { items, raw } => {
            term::say("[验收]");
            if items.is_empty() {
                term::say(&format!("（清单解析失败，原文如下）\n{}", raw));
            }
            for i in items {
                term::say(&format!(
                    "  [{}] {} {}",
                    i.status.to_uppercase(),
                    i.item,
                    i.note
                ));
            }
        }
        CollabEvent::Delivery { ok, over_rework } => {
            if *ok {
                term::say("[交付] 全部通过，交付用户。");
            } else if *over_rework {
                term::say("[裁决] 返工超限仍未通过，交用户裁决。");
            } else {
                term::say("[交付] 未能通过。");
            }
        }
    }
}

fn check_mark(status: &str) -> (&'static str, theme::Ink) {
    let s = status.to_ascii_lowercase();
    if s.contains("pass") || s.contains("ok") || s.contains("done") || s.contains("通过") {
        ("✓", theme::Ink::Green)
    } else if s.contains("fail") || s.contains("未通过") || s.contains("错误") {
        ("✗", theme::Ink::Red)
    } else {
        ("·", theme::Ink::Dim)
    }
}

/// 目的：约定文档行在终端上的**一行摘要**（注入了哪份、多大、是否截断）；不是这种行返回 `None`。
/// 约束：正文只活在上下文里，不逐行刷进终端——一份文档就能盖掉整屏对话。
fn doc_line(l: &crate::units::business::transcript::api::LineView) -> Option<String> {
    let p = l.payload.as_ref()?;
    let name = p.get("doc")?.as_str()?;
    let bytes = p.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0);
    let cut = p
        .get("truncated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Some(format!(
        "约定文档 {} · 全文 {} 字节{}（正文只进模型，不在这里刷屏）",
        name,
        bytes,
        if cut { "，已截断" } else { "" }
    ))
}

fn render_lines(lines: &[crate::units::business::transcript::api::LineView]) {
    for l in lines {
        if l.kind == "compacted" {
            let up_to = l
                .payload
                .as_ref()
                .and_then(|p| p.get("up_to"))
                .and_then(|u| u.as_u64())
                .unwrap_or(0);
            term::say(&format!(
                "{} {}",
                term::ink(theme::Ink::Dim, "[压缩]"),
                term::ink(
                    theme::Ink::Dim,
                    &format!("第 {} 行之前已压成摘要；此后原样保留（仍可查看）：", up_to)
                )
            ));
            for row in l.line.lines() {
                term::say(&format!("  {}", term::ink(theme::Ink::Dim, row)));
            }
            continue;
        }
        if l.kind == "tool" {
            if let Some(t) = &l.tool {
                print_tool(t);
            }
            continue;
        }
        if l.kind == "user" || l.speaker == "用户" {
            term::say(&format!(
                "{} {}",
                term::ink(theme::Ink::Ice, "›"),
                term::bold(theme::Ink::Ice, &l.line)
            ));
            continue;
        }
        if l.kind == "round" {
            term::say(&format!(
                "{} {}",
                term::ink(theme::Ink::Line, "────"),
                term::ink(theme::Ink::Dim, &l.line)
            ));
            continue;
        }
        if l.system || l.kind == "system" {
            if let Some(one) = doc_line(l) {
                term::say(&term::ink(theme::Ink::Dim, &format!("· {}", one)));
                continue;
            }
            for row in l.line.lines() {
                term::say(&format!(
                    "{} {}",
                    term::ink(theme::Ink::Dim, "·"),
                    term::ink(theme::Ink::Dim, row)
                ));
            }
            continue;
        }
        if l.speaker.is_empty() {
            for row in l.line.lines() {
                term::say(&format!("  {}", row));
            }
            continue;
        }
        term::say(&head("◆", theme::Ink::Ice2, &l.speaker, &l.verb));
        for row in l.line.lines() {
            term::say(&format!("  {}", row));
        }
    }
}

fn print_tool(t: &crate::units::business::transcript::api::ToolCallView) {
    let (glyph, ink) = if t.ok {
        ("✓", theme::Ink::Green)
    } else {
        ("✗", theme::Ink::Red)
    };
    let label = t.label();
    let pad = 18usize.saturating_sub(width::cols(&label));
    term::say(&format!(
        "{} {}{} {} {}",
        term::ink(theme::Ink::Ice2, "⏺"),
        term::bold(theme::Ink::Fg2, &label),
        " ".repeat(pad),
        term::ink(theme::Ink::Dim, &arg_preview(&t.args)),
        term::ink(ink, glyph)
    ));
}

fn arg_preview(args: &str) -> String {
    let one: String = args.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() {
        return String::new();
    }
    width::cut(&one, 64)
}

fn tokens(n: u64) -> String {
    if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

pub(super) fn render_plain(events: &[SessionEvent]) {
    for e in events {
        if let Some(ce) = CollabEvent::of(e) {
            render_collab_plain(&ce);
            continue;
        }
        match e {
            SessionEvent::Notice(n) => term::say(n),
            SessionEvent::Transcript(lines) => {
                term::say("---- 转录 ----");
                for l in lines {
                    if l.kind == "compacted" {
                        let up_to = l
                            .payload
                            .as_ref()
                            .and_then(|p| p.get("up_to"))
                            .and_then(|u| u.as_u64())
                            .unwrap_or(0);
                        term::say(&format!(
                            "[压缩] 第 {} 行之前已压成摘要；此后原样保留（仍可查看）：\n{}",
                            up_to, l.line
                        ));
                        continue;
                    }
                    // 系统消息（提醒/"未回应"这类**不是谁说的**内容）标出来，别和用户/发言混在一起。
                    let mark = if l.system { "[系统] " } else { "" };
                    if let Some(one) = doc_line(l) {
                        term::say(&format!("{}{}", mark, one));
                        continue;
                    }
                    term::say(&format!("{}{}", mark, l.line));
                }
            }
            SessionEvent::Ended => {}
            // **裁决卡**：界面只认这四个字段（信封 / 消息 / 选项），不认识业务含义。
            // 交互模式下随后由 `answer_gates` 把它整张打出来并就地作答；这里只提一句，不重复整张。
            SessionEvent::DecisionCard { card, .. } => term::say(&format!(
                "[裁决] 有一张卡在等你：{}（{}）——按提示作答",
                card.message.title, card.envelope.name
            )),
            // 一次回答的记录（谁答的、选了哪个 id）：如实打出来，便于对账。
            SessionEvent::DecisionAnswer(a) => term::say(&format!(
                "[裁决] {} 答了 {}：选了 {}",
                a.by, a.card, a.option
            )),
            // 整队作废（停止 / 关闭）：如实说清作废了哪几张、为什么——等待方按"拒绝"解开。
            SessionEvent::DecisionVoid { cards, reason } => term::say(&format!(
                "[裁决] 作废 {} 张没答的卡（{}）：{}",
                cards.len(),
                cards.join("、"),
                reason
            )),
            // 流式增量与工具调用实时事件都是短暂事件，终端不在流中渲染（最终行会到）。
            // 短暂事件（流式增量 / 运行态 / 工具调用）：Web 前端用来做实时渲染，CLI 不逐条打。
            SessionEvent::Delta { .. }
            | SessionEvent::Working { .. }
            | SessionEvent::ToolCall(_)
            | SessionEvent::Push { .. }
            | SessionEvent::Rewound { .. } => {}
            // 上下文用量是状态栏事实：Web 有状态栏，终端不逐次打。
            SessionEvent::Usage { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests;
