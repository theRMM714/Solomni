//! 目的：命令目录的投影——手册、菜单、补全与未知命令建议都从同一条声明（Op）渲染。
//! 管：资源/动作帮助层级、单条说明、补全候选与编辑距离建议；帮助在任意前缀纯目录解析。
//! 不管：命令有哪些（在 各单元的 commands.yaml，投影见 tools/domain/op.rs）；命令怎么执行；终端渲染。
//! 联动：presentation/cli.rs 与 shell.rs 消费；命令表见 各单元的 commands.yaml，解析与投影在 `solomni_cli`。

use super::MenuRow;
use crate::units::pure::registry_model::api::ParamType;
use solomni_cli::{CommandBook, Op, OpBook, Phase, usage_named};
use std::sync::OnceLock;

/// 目的：组合根显式拼出的唯一命令簿：各业务单元的 `commands()` 交来的声明 + TUI 本地动作 + 内部协议/资源元数据。
/// 约束：只在首次用到时构建并校验整体自洽（重词在跨单元处才看得见）；此后只读共享。
fn build_book() -> Result<CommandBook, String> {
    let mut commands: Vec<solomni_cli::Command> = Vec::new();
    let parts: [Result<Vec<solomni_cli::Command>, String>; 13] = [
        crate::units::business::agentloop::api::commands(),
        crate::units::business::catalog::modules::api::commands(),
        crate::units::business::catalog::registry::api::commands(),
        crate::units::business::catalog::secrets::api::commands(),
        crate::units::business::filetools::api::commands(),
        crate::units::business::residents::api::commands(),
        crate::units::business::runtime::api::commands(),
        crate::units::business::session_ops::api::commands(),
        crate::units::business::shell::api::commands(),
        crate::units::business::system::api::commands(),
        crate::units::business::turn::turn::api::commands(),
        crate::units::business::versions::api::commands(),
        crate::units::business::workspace::api::commands(),
    ];
    for part in parts {
        commands.extend(part?);
    }
    let ui = CommandBook::from_yaml(include_str!("ui_commands.yaml"))
        .map_err(|e| format!("TUI 本地动作的 命令声明非法：{e}"))?;
    commands.extend(ui.commands().to_vec());
    let meta = CommandBook::from_yaml(include_str!("command_meta.yaml"))
        .map_err(|e| format!("命令元数据非法：{e}"))?;
    CommandBook::from_parts(commands, meta.internal().to_vec(), meta.resources().clone())
}

/// 目的：组合根的唯一命令簿（失败时给可读原因）：`--help` 与装配期自洽检查都在装配前就能取。
pub(crate) fn command_book() -> Result<&'static CommandBook, String> {
    static BOOK: OnceLock<Result<CommandBook, String>> = OnceLock::new();
    match BOOK.get_or_init(build_book) {
        Ok(book) => Ok(book),
        Err(e) => Err(e.clone()),
    }
}

fn book() -> &'static CommandBook {
    command_book().unwrap_or_else(|e| panic!("{}", e))
}

/// 目的：TUI 里由 standalone 词表认领、但仍在提示符有本地动作的两个词（菜单/补全/建议同读它们）。
fn tui_local() -> Vec<(&'static str, &'static str)> {
    ["help", "version"]
        .iter()
        .filter_map(|word| super::standalone::find(word).map(|entry| (entry.word, entry.brief)))
        .collect()
}

/// 目的：目录投影辅助函数。
pub(crate) fn ops() -> &'static OpBook {
    static OPS: OnceLock<OpBook> = OnceLock::new();
    OPS.get_or_init(|| OpBook::from_commands(book()))
}

/// 目的：目录投影辅助函数。
pub(crate) fn cli_ops() -> Vec<&'static Op> {
    ops().ops().iter().filter(|op| !op.cli.is_empty()).collect()
}

/// 目的：目录投影辅助函数。
pub(crate) fn boot(name: &str) -> Option<&'static Op> {
    ops().find(name).filter(|op| op.phase == Phase::Boot)
}

/// 目的：目录投影辅助函数。
pub(crate) fn internal() -> &'static [solomni_cli::InternalFlag] {
    book().internal()
}

fn visible(op: &Op, all: bool) -> bool {
    op.visibility != "local" && (all || op.visibility != "internal")
}

fn path_matches(path: &[String], words: &[&str]) -> bool {
    !path.is_empty() && path.len() <= words.len() && path.iter().zip(words).all(|(p, w)| p == w)
}

/// 目的：解析一段词表命中的最长命令路径：返回命令与吃掉的词数。
pub(crate) fn resolve(words: &[&str]) -> Option<(&'static Op, usize)> {
    let mut best: Option<(&'static Op, usize)> = None;
    for op in ops().ops() {
        if path_matches(&op.cli, words) {
            let n = op.cli.len();
            if best.is_none_or(|(_, bn)| n > bn) {
                best = Some((op, n));
            }
        }
    }
    best
}

fn known_node(words: &[&str]) -> usize {
    let mut best = 0usize;
    for op in ops().ops() {
        if op.cli.is_empty() {
            continue;
        }
        let max = words.len().min(op.cli.len());
        let mut k = 0usize;
        while k < max && op.cli[k] == words[k] {
            k += 1;
        }
        if k > best {
            best = k;
        }
    }
    best
}

/// 目的：目录投影辅助函数。
pub(crate) fn menu_text() -> String {
    let mut names: Vec<String> = Vec::new();
    for op in cli_ops() {
        if op.visibility == "local" || op.visibility == "internal" {
            continue;
        }
        if !names.contains(&op.cli[0]) {
            names.push(op.cli[0].clone());
        }
    }
    format!(
        "命令：{}（/help 看用法；/资源 --help 看该资源；Tab 补全）",
        names.join(" / ")
    )
}

/// 目的：这个词是不是已知的一级资源或命令首词。
pub(crate) fn is_known_top(word: &str) -> bool {
    super::standalone::find(word).is_some()
        || book()
            .resources()
            .keys()
            .any(|k| !k.contains(' ') && k == word)
        || ops()
            .ops()
            .iter()
            .any(|op| op.cli.first().is_some_and(|w| w == word))
}

/// 目的：顶层帮助：只列一级资源、一句说明、全局选项与下一层提示。
pub(crate) fn help_root(all: bool) -> String {
    let mut out = String::new();
    out.push_str("Solomni —— 终端转录工作台\n\n");
    out.push_str("用法：solomni <资源> <动作> [选项]\n");
    out.push_str("      solomni <资源> --help          查看该资源的动作\n");
    out.push_str("      solomni <资源> <动作> --help   查看该动作的参数\n\n");
    out.push_str("资源\n");
    let resources = book().resources();
    for (name, desc) in resources {
        if name.contains(' ') {
            continue;
        }
        let has_visible = ops()
            .ops()
            .iter()
            .any(|op| !op.cli.is_empty() && op.cli[0] == *name && visible(op, all));
        if !has_visible {
            continue;
        }
        out.push_str(&format!("  {:<10} {}\n", name, desc));
    }
    for entry in super::standalone::book().entries() {
        out.push_str(&format!("  {:<10} {}\n", entry.word, entry.brief));
    }
    let mut local: Vec<&Op> = ops()
        .ops()
        .iter()
        .filter(|op| op.visibility == "local" && !op.cli.is_empty())
        .collect();
    local.sort_by(|a, b| a.cli.cmp(&b.cli));
    if !local.is_empty() {
        out.push_str("\n界面与本地\n");
        for op in local {
            out.push_str(&format!("  {:<10} {}\n", op.cli.join(" "), op.brief));
        }
    }
    out.push_str("\n全局选项\n");
    for row in super::argv::flag_rows(all) {
        out.push_str(&row);
        out.push('\n');
    }
    out.push_str(
        "\n提示：solomni <资源> --help 看该资源的动作；solomni <资源> <动作> --help 看参数。\n",
    );
    out
}

/// 目的：完整手册正文（兼容旧入口）：顶层帮助 + 语法规则；--all 展开内部命令。
pub(crate) fn help_text(all: bool) -> String {
    let mut out = help_root(all);
    if all {
        let internals: Vec<&Op> = ops()
            .ops()
            .iter()
            .filter(|op| op.visibility == "internal" && !op.cli.is_empty())
            .collect();
        if !internals.is_empty() {
            out.push_str("\n内部命令（--help --all）\n");
            for op in internals {
                out.push_str(&format!("  {:<28} {}\n", op.cli.join(" "), op.brief));
            }
        }
    }
    out.push_str("\n语法规则\n");
    out.push_str(
        "  1 资源与动作只用词；旗语只出现在 solomni 主程序层，命令内部只用子命令与位置参数。\n",
    );
    out.push_str("  2 短旗只留 -h、-v；其余一律长旗，且 --x v 与 --x=v 等价。\n");
    out.push_str("  3 布尔旗不带值；关掉一个开关用对应的 --no-xxx，不写 --xxx=false。\n");
    out.push_str("  4 -- 之后全部当位置参数（参数里有空格或连字符时用）。\n");
    out.push_str("  5 未知旗语直接报错，编辑距离 ≤2 时给最近的一条建议。\n");
    out.push_str("  6 全局旗语写在命令前或后都算；命令自己的旗语按顺序接在它后面。\n");
    out
}

fn group_help(prefix: &[&str], all: bool) -> Result<String, String> {
    let mut children: Vec<(String, String)> = Vec::new();
    let mut has_visible = false;
    let resources = book().resources();
    for op in ops().ops() {
        if op.cli.len() <= prefix.len() || !visible(op, all) {
            continue;
        }
        if op.cli[..prefix.len()]
            .iter()
            .zip(prefix)
            .any(|(p, w)| p != w)
        {
            continue;
        }
        has_visible = true;
        let child = op.cli[prefix.len()].clone();
        let full = format!("{} {}", prefix.join(" "), child);
        let desc = resources
            .get(&full)
            .cloned()
            .or_else(|| {
                if op.cli.len() == prefix.len() + 1 {
                    Some(op.brief.clone())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| op.brief.clone());
        if let Some(slot) = children.iter_mut().find(|(name, _)| name == &child) {
            if slot.1.is_empty() {
                slot.1 = desc;
            }
        } else {
            children.push((child, desc));
        }
    }
    if !has_visible {
        return Err(format!(
            "没有这个资源或动作：{}（solomni --help 看一级资源）",
            prefix.join(" ")
        ));
    }
    let mut out = String::new();
    let desc = resources
        .get(&prefix.join(" "))
        .cloned()
        .unwrap_or_default();
    out.push_str(&format!(
        "用法：solomni {} <动作> [选项]\n",
        prefix.join(" ")
    ));
    if !desc.trim().is_empty() {
        out.push_str(&format!("  {}\n", desc.trim()));
    }
    out.push_str("\n动作\n");
    for (name, desc) in children {
        out.push_str(&format!("  {:<20} {}\n", name, desc));
    }
    out.push_str(&format!(
        "\n查看参数：solomni {} <动作> --help\n",
        prefix.join(" ")
    ));
    Ok(out)
}

/// 目的：帮助入口：任意前缀（资源/分组/动作）在目录里解析成该层帮助；不接触核心、不读盘。
pub(crate) fn help_for_words(raw: &[&str], all: bool) -> Result<String, String> {
    let words: Vec<&str> = raw
        .iter()
        .copied()
        .take_while(|w| !w.starts_with('-'))
        .collect();
    if words.is_empty() {
        return Ok(help_root(all));
    }
    if let Some(entry) = super::standalone::find(words[0]) {
        return Ok(entry.help_text(&words[1..]));
    }
    if let Some((op, n)) = resolve(&words) {
        let has_children = ops().ops().iter().any(|o| {
            !o.cli.is_empty() && o.cli.len() > n && o.cli[..n] == op.cli[..] && visible(o, all)
        });
        if n == words.len() {
            if has_children {
                return group_help(&words, all);
            }
            return Ok(detail_op(op));
        }
        return Ok(detail_op(op));
    }
    let known = known_node(&words);
    if known == words.len() {
        return group_help(&words, all);
    }
    if known > 0 {
        let parent = &words[..known];
        let bad = words[known];
        let mut names: Vec<String> = Vec::new();
        for op in ops().ops() {
            if op.cli.len() > known
                && visible(op, all)
                && op.cli[..known].iter().zip(parent).all(|(p, w)| p == w)
                && !names.contains(&op.cli[known])
            {
                names.push(op.cli[known].clone());
            }
        }
        if let Some(near) = names
            .iter()
            .filter_map(|n| {
                let d = super::distance(bad, n);
                (d <= 2).then_some((n.clone(), d))
            })
            .min_by_key(|(_, d)| *d)
            .map(|(n, _)| n)
        {
            return Err(format!(
                "没有子命令 {}；你是不是想用 {}？（solomni {} --help 看该资源）",
                bad,
                near,
                parent.join(" ")
            ));
        }
        return Err(format!(
            "没有子命令 {}；solomni {} --help 看该资源的动作",
            bad,
            parent.join(" ")
        ));
    }
    let mut resources: Vec<&str> = book()
        .resources()
        .keys()
        .filter_map(|k| (!k.contains(' ')).then_some(k.as_str()))
        .collect();
    resources.sort_unstable();
    if let Some(near) = resources
        .iter()
        .filter_map(|n| {
            let d = super::distance(words[0], n);
            (d <= 2).then_some((*n, d))
        })
        .min_by_key(|(_, d)| *d)
        .map(|(n, _)| n)
    {
        return Err(format!(
            "没有这个资源 {}；你是不是想用 {}？（solomni {} --help）",
            words[0], near, near
        ));
    }
    Err(format!(
        "没有这个资源 {}；solomni --help 看一级资源",
        words[0]
    ))
}

/// 目的：按名字/路径/旧写法查一条命令的说明（兼容 help <topic> 与测试入口）。
pub(crate) fn detail(raw: &str) -> Option<String> {
    let words: Vec<&str> = raw.split_whitespace().collect();
    if words.first().is_some_and(|w| !w.starts_with('-'))
        && let Ok(text) = help_for_words(&words, false)
    {
        return Some(text);
    }
    let op = ops().find(raw)?;
    Some(detail_op(op))
}

/// 目的：目录投影辅助函数。
pub(crate) fn detail_op(op: &Op) -> String {
    let head = if op.cli.is_empty() {
        op.id.clone()
    } else {
        format!("solomni {}", op.cli.join(" "))
    };
    let usage = usage_named(op, &head);
    let mut out = format!("{}\n", usage);
    if !op.brief.trim().is_empty() {
        out.push_str(&format!("  {}\n", op.brief.trim()));
    }
    let desc = book()
        .commands()
        .iter()
        .find(|c| c.name == op.id)
        .and_then(|c| c.desc.clone())
        .unwrap_or_default();
    let desc = desc.trim().to_string();
    if !desc.is_empty() && desc != op.brief.trim() {
        for line in desc.lines() {
            out.push_str("  ");
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    out.push('\n');
    let params = op.schema.params.as_ref();
    let rows: Vec<String> = params
        .map(|p| {
            p.iter()
                .map(|(name, param)| param_row(name, param))
                .collect()
        })
        .unwrap_or_default();
    if rows.is_empty() {
        out.push_str("  参数：无\n");
    } else {
        out.push_str("  参数：\n");
        for row in rows {
            out.push_str(&row);
        }
    }
    if op.confirm {
        out.push_str("  确认：有写操作，需 --yes 才算数（缺省只预览或只报状态）\n");
    }
    out.push_str("  退出码：0 成功；1 执行失败；2 用法或确认门槛不对\n");
    if let Some(json) = &op.json {
        out.push_str(&format!(
            "  等价 JSON：加 --json 得到这次调用的机器回执 {}\n",
            json
        ));
    }
    out
}

/// 目的：a sheet's public spelling with the executable prefix, or the command id when it has no CLI path.
fn schema_head(op: &Op) -> String {
    if op.cli.is_empty() {
        format!("solomni {}", op.id)
    } else {
        format!("solomni {}", op.cli.join(" "))
    }
}

/// 目的：一条命令的机器可读契约：同一份 Op 的 id / 摘要 / 用法 / 参数 / 退出码 / JSON 字段。
pub(crate) fn schema_op(op: &Op) -> serde_json::Value {
    let head = schema_head(op);
    let desc = book()
        .commands()
        .iter()
        .find(|c| c.name == op.id)
        .and_then(|c| c.desc.clone())
        .unwrap_or_else(|| op.schema.desc.clone());
    let mut doc = serde_json::json!({
        "id": op.id,
        "command": head,
        "summary": op.brief,
        "description": desc,
        "usage": usage_named(op, &head),
        "boundary": op.boundary.name(),
        "params": op.schema.params,
        "json_schema": op.schema.to_json_schema(),
        "exit_codes": {"0": "成功", "1": "执行失败", "2": "用法或确认门槛不对"},
    });
    if let Some(json) = &op.json {
        doc["json"] = serde_json::Value::String(json.clone());
    }
    doc["help"] = serde_json::Value::String(detail_op(op));
    doc
}

/// 目的：顶层 `--schema` 的资源索引：只列可见资源与可见命令的写法，不展开参数。
pub(crate) fn schema_index() -> serde_json::Value {
    let mut resources: Vec<serde_json::Value> = Vec::new();
    let mut index = serde_json::json!({"command": "solomni"});
    for (name, desc) in book().resources() {
        if name.contains(' ') {
            continue;
        }
        let children: Vec<serde_json::Value> = ops()
            .ops()
            .iter()
            .filter(|op| op.cli.first().is_some_and(|first| first == name) && visible(op, false))
            .map(|op| serde_json::json!({"usage": usage_named(op, &schema_head(op)), "summary": op.brief}))
            .collect();
        if children.is_empty() {
            continue;
        }
        resources
            .push(serde_json::json!({"resource": name, "summary": desc, "commands": children}));
    }
    index["resources"] = serde_json::Value::Array(resources);
    index["help"] = serde_json::Value::String(help_text(false));
    index
}

/// 目的：`<资源> --schema` 的该资源命令索引；未知资源返回 None。
pub(crate) fn schema_group(words: &[&str]) -> Option<serde_json::Value> {
    if words.is_empty() {
        return Some(schema_index());
    }
    let mut children: Vec<serde_json::Value> = Vec::new();
    for op in ops().ops() {
        if op.cli.len() <= words.len() || !visible(op, false) {
            continue;
        }
        if !op.cli[..words.len()].iter().zip(words).all(|(a, b)| a == b) {
            continue;
        }
        children.push(
            serde_json::json!({"usage": usage_named(op, &schema_head(op)), "summary": op.brief}),
        );
    }
    if children.is_empty() {
        return None;
    }
    let mut doc = serde_json::json!({"resource": words.join(" "), "commands": children});
    if let Ok(help) = help_for_words(words, false) {
        doc["help"] = serde_json::Value::String(help);
    }
    Some(doc)
}

/// 目的：一行参数说明（名字、取值提示、说明），从参数声明派生；位置参数也可用具名旗语给。
pub(crate) fn param_row(name: &str, p: &crate::units::pure::registry_model::api::Param) -> String {
    let spec = if p.ty == ParamType::Boolean {
        format!("  --{}", name)
    } else {
        let hint = match &p.values {
            Some(vals) => vals.join("|"),
            None => format!("<{}>", p.ty.name()),
        };
        format!("  --{} {}", name, hint)
    };
    let mut note = p.desc.trim().to_string();
    if let Some(pos) = p.positional {
        if note.is_empty() {
            note = format!("位置 {}（也可写 --{}）", pos, name);
        } else {
            note.push_str(&format!("（位置 {}，也可写 --{}）", pos, name));
        }
    }
    if p.rest {
        note.push_str("（吃光剩余位置参数）");
    }
    let used = super::width::cols(&spec);
    let pad = if used < 24 { 24 - used } else { 2 };
    format!("{}{}{}\n", spec, " ".repeat(pad), note)
}

/// 目的：Tab 补全候选：只对 / 开头的命令生效（资源与本地命令）；带空格时补该层子动作。
pub(crate) fn complete(prefix: &str) -> Vec<String> {
    let Some(rest) = prefix.strip_prefix('/') else {
        return Vec::new();
    };
    let parts: Vec<&str> = rest.split(' ').collect();
    if parts.len() == 1 {
        let word = parts[0];
        let mut out: Vec<String> = Vec::new();
        for op in cli_ops() {
            if op.visibility == "internal" {
                continue;
            }
            let first = &op.cli[0];
            if first.starts_with(word) && !out.contains(first) {
                out.push(first.clone());
            }
        }
        for (local, _) in tui_local() {
            if local.starts_with(word) && !out.contains(&local.to_string()) {
                out.push(local.to_string());
            }
        }
        out.sort();
        return out.into_iter().map(|w| format!("/{}", w)).collect();
    }
    let typed = &parts[..parts.len() - 1];
    let last = *parts.last().unwrap_or(&"");
    let matched: Vec<&Op> = ops()
        .ops()
        .iter()
        .filter(|op| {
            !op.cli.is_empty()
                && op.visibility != "internal"
                && op.cli.len() >= typed.len()
                && op.cli[..typed.len()].iter().zip(typed).all(|(p, w)| p == w)
        })
        .collect();
    if let Some(op) = matched.iter().find(|op| op.cli.len() == typed.len()) {
        let tail = format!("{} {}", typed.join(" "), last);
        let candidates = solomni_cli::complete(op, &tail);
        if !candidates.is_empty() {
            return candidates;
        }
    }
    let mut out: Vec<String> = Vec::new();
    for op in matched {
        if op.cli.len() > typed.len() {
            let child = &op.cli[typed.len()];
            if child.starts_with(last) {
                let full = format!("/{} {}", typed.join(" "), child);
                if !out.contains(&full) {
                    out.push(full);
                }
            }
        }
    }
    out.sort();
    out
}

/// 目的：输入框下方的实时菜单：/ 起头且还没敲空格时，按前缀列一级资源与本地命令。
pub(crate) fn menu(prefix: &str) -> Vec<MenuRow> {
    let Some(rest) = prefix.strip_prefix('/') else {
        return Vec::new();
    };
    if rest.contains(' ') {
        return Vec::new();
    }
    let mut rows: Vec<MenuRow> = Vec::new();
    for op in cli_ops() {
        if op.visibility == "internal" {
            continue;
        }
        let first = &op.cli[0];
        if first.starts_with(rest) && !rows.iter().any(|r| r.name == format!("/{}", first)) {
            let brief = book()
                .resources()
                .get(first)
                .cloned()
                .unwrap_or_else(|| op.brief.clone());
            rows.push(MenuRow {
                name: format!("/{}", first),
                brief,
            });
        }
    }
    for (word, brief) in tui_local() {
        let name = format!("/{}", word);
        if word.starts_with(rest) && !rows.iter().any(|row| row.name == name) {
            rows.push(MenuRow {
                name,
                brief: brief.to_string(),
            });
        }
    }
    rows
}

/// 目的：未知命令的你是不是想…建议：编辑距离 ≤2 时给最近的一条一级资源/本地命令。
pub(crate) fn suggest(word: &str) -> Option<String> {
    let mut best: Option<(String, usize)> = None;
    for op in cli_ops() {
        if op.visibility == "internal" {
            continue;
        }
        let name = op.cli[0].clone();
        consider(word, &name, &mut best);
    }
    for (local, _) in tui_local() {
        consider(word, local, &mut best);
    }
    best.map(|(name, _)| name)
}

fn consider(word: &str, name: &str, best: &mut Option<(String, usize)>) {
    let d = super::distance(word, name);
    if d <= 2 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
        *best = Some((name.to_string(), d));
    }
}

/// 目的：版本行：包版本 + 构建档位（debug / release 由编译期决定）。
pub(crate) fn version_text() -> String {
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    format!("solomni {} （{} 构建）", env!("CARGO_PKG_VERSION"), build)
}
