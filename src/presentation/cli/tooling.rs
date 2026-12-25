//! 目的：统一的工具门（`solomni tool <id>` / `solomni tools`）——内置、模块与会话动作共用 canonical id 与 JSON 结果。
//! 管：id 解析、参数从 flag / --args-json / stdin 绑定、宿主内置工具执行、模块动作与人类动作转发、目录与 schema。
//! 不管：工具实现（在 tools / 模块 / runtime）、动作授权（在 CommandOps）、提示词与模式（在 agentloop）。
//! 联动：`cli::shell::run_words` 分派到这里；`Faces.book` / `host_tools` / `actions` / `modules` 是唯一入口。

use super::shell::{Outcome, tool_args, tool_op};
use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandParamView};
use crate::units::business::tools::api::{Executor, Op, Phase, Runtime, op_usage};
use serde_json::{Value, json};

pub(crate) fn cmd(faces: &Faces, tail: &[&str], json: bool, help: bool) -> Outcome {
    if tail.is_empty() {
        if help {
            print_help();
            return Outcome::Done(0);
        }
        return list(faces, json);
    }
    let id = tail[0];
    let words = &tail[1..];
    let Some((args, words)) = bind_common(words) else {
        return Outcome::Done(2);
    };
    if help || words.contains(&"--schema") {
        return schema(faces, id, json);
    }
    // 内置工具：宿主执行面；模块工具：模块动作；其余：人类动作。
    if faces.book.contains_key(id)
        && (crate::units::pure::tool_names::api::is_builtin(id)
            || crate::units::pure::tool_names::api::is_exec(id))
    {
        if crate::units::pure::tool_names::api::is_exec(id) {
            errln!("shell 请直接由终端执行；solomni tool shell 不另开一层执行面");
            return Outcome::Done(2);
        }
        let schema = faces.book.get(id).cloned();
        let Some(schema) = schema else {
            return Outcome::Done(2);
        };
        let args = match args.or_else(|| bind_builtin(&schema, &words)) {
            Some(v) => v,
            None => return Outcome::Done(2),
        };
        let text = if crate::units::pure::tool_names::api::is_freeform(id) {
            match args.get("body").and_then(|v| v.as_str()) {
                Some(body) => body.to_string(),
                None => {
                    errln!("patch 需要 args 里的 body（补丁正文）");
                    return Outcome::Done(2);
                }
            }
        } else {
            match serde_json::to_string(&args) {
                Ok(t) => t,
                Err(e) => {
                    errln!("参数序列化失败：{}", e);
                    return Outcome::Done(2);
                }
            }
        };
        let cwd = match std::env::current_dir() {
            Ok(p) => p,
            Err(e) => {
                errln!("取当前目录失败：{}", e);
                return Outcome::Done(5);
            }
        };
        match faces.host_tools.run_builtin(id, &text, &cwd) {
            Ok(v) => {
                if json {
                    outln!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                } else {
                    outln!("{}", v.get("output").and_then(|x| x.as_str()).unwrap_or(""));
                }
                return Outcome::Done(if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                    0
                } else {
                    3
                });
            }
            Err(e) => {
                errln!("[错误] {}", e);
                return Outcome::Done(3);
            }
        }
    }
    if let Some((module, tool)) = id.split_once('.')
        && let Some(m) = faces
            .modules
            .roster()
            .ok()
            .and_then(|r| r.modules.into_iter().find(|m| m.manifest.id == module))
    {
        let Some(decl) = m.manifest.tools.get(tool) else {
            errln!("模块 {} 没有工具 {}", module, tool);
            return Outcome::Done(2);
        };
        let op = tool_op(&m, tool, decl);
        let parsed = match args {
            Some(v) => v,
            None => match tool_args(decl, &op, id, &words) {
                Ok(v) => v,
                Err(e) => {
                    errln!("{}", e);
                    return Outcome::Done(2);
                }
            },
        };
        return act(faces, format!("module.{}.{}", module, tool), parsed, json);
    }
    // 人类动作：action catalog 里有的 id 直接转发；参数按目录声明绑定。
    let catalog = match faces.commands.list(&Caller::User, None) {
        Ok(v) => v,
        Err(e) => {
            errln!("[错误] {}", e);
            return Outcome::Done(2);
        }
    };
    let Some(view) = catalog.into_iter().find(|v| v.id == id) else {
        errln!("未知工具：{}（/tools 看目录）", id);
        return Outcome::Done(2);
    };
    let parsed = match args {
        Some(v) => v,
        None => match bind_action(&view.params, &words) {
            Ok(v) => v,
            Err(e) => {
                errln!("[用法] {}", e);
                return Outcome::Done(2);
            }
        },
    };
    act(faces, view.id, parsed, json)
}

fn act(faces: &Faces, id: String, args: Value, json: bool) -> Outcome {
    let code = super::commands::act_and_print(
        faces,
        CommandCall {
            id,
            args,
            caller: Caller::User,
            out: crate::units::business::turn::turn::api::Output::Final,
        },
        json,
    );
    Outcome::Done(code)
}

fn list(faces: &Faces, json: bool) -> Outcome {
    let mut rows: Vec<Value> = Vec::new();
    for (id, schema) in &faces.book {
        if crate::units::pure::tool_names::api::is_builtin(id)
            || crate::units::pure::tool_names::api::is_exec(id)
        {
            rows.push(json!({ "id": id, "kind": "builtin", "desc": schema.desc }));
        }
    }
    if let Ok(roster) = faces.modules.roster() {
        for m in roster.modules {
            for (name, decl) in &m.manifest.tools {
                rows.push(json!({
                    "id": format!("{}.{}", m.manifest.id, name),
                    "kind": "module",
                    "desc": decl.desc,
                }));
            }
        }
    }
    if let Ok(catalog) = faces.commands.list(&Caller::User, None) {
        for v in catalog {
            if v.id.starts_with("module.") {
                continue;
            }
            rows.push(json!({ "id": v.id, "kind": "action", "desc": v.desc }));
        }
    }
    rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    rows.dedup_by(|a, b| a["id"] == b["id"]);
    if json {
        outln!(
            "{}",
            serde_json::to_string_pretty(&rows).unwrap_or_default()
        );
    } else {
        for row in rows {
            outln!("{}", row["id"].as_str().unwrap_or(""));
        }
    }
    Outcome::Done(0)
}

fn schema(faces: &Faces, id: &str, json: bool) -> Outcome {
    let mut row = None;
    if let Some(schema) = faces.book.get(id).filter(|_| {
        crate::units::pure::tool_names::api::is_builtin(id)
            || crate::units::pure::tool_names::api::is_exec(id)
    }) {
        row = Some(
            json!({ "id": id, "kind": "builtin", "desc": schema.desc, "params": schema.params }),
        );
    } else if let Some((module, tool)) = id.split_once('.')
        && let Ok(roster) = faces.modules.roster()
        && let Some(m) = roster.modules.into_iter().find(|m| m.manifest.id == module)
        && let Some(decl) = m.manifest.tools.get(tool)
    {
        row = Some(json!({ "id": id, "kind": "module", "desc": decl.desc, "params": decl.params }));
    } else if let Ok(catalog) = faces.commands.list(&Caller::User, None)
        && let Some(v) = catalog.into_iter().find(|v| v.id == id)
    {
        row = Some(json!({ "id": id, "kind": "action", "desc": v.desc, "params": v.params }));
    }
    let Some(mut row) = row else {
        errln!("未知工具：{}", id);
        return Outcome::Done(2);
    };
    row["help"] = serde_json::json!(format!(
        "solomni tool run {id}\n{}\n参数契约：solomni tool run {id} --schema",
        row["desc"].as_str().unwrap_or_default()
    ));
    outln!("{}", serde_json::to_string_pretty(&row).unwrap_or_default());
    if !json {
        // 人看的同一份事实：上面就是 JSON，和 tool 的机器形状一致。
    }
    Outcome::Done(0)
}

fn print_help() {
    // 写法从命令表派生：工具门也是命令面的两条命令（tool / tools），不再手写一份。
    let book = super::catalog::ops();
    if let Some(op) = book.find("tool") {
        outln!("用法：solomni {}", op_usage(op));
    }
    if let Some(op) = book.find("tools") {
        outln!("      solomni {} [--json]", op_usage(op));
    }
    outln!("      solomni tool <id> --schema");
}

fn bind_common<'a>(words: &'a [&'a str]) -> Option<(Option<Value>, Vec<&'a str>)> {
    let mut args = None;
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if w == "--args-json" {
            let raw = words.get(i + 1)?;
            let v: Value = serde_json::from_str(raw).ok()?;
            if !v.is_object() {
                errln!("--args-json 必须是 JSON 对象");
                return None;
            }
            args = Some(v);
            i += 2;
            continue;
        }
        if w == "--args-file" {
            let raw = words.get(i + 1)?;
            let text = std::fs::read_to_string(raw).ok()?;
            // 同 shell-only 入口：Windows PowerShell 5.1 写的 UTF-8 文件可能带 BOM，不属于 JSON 正文。
            let text = text.trim_start_matches('\u{feff}');
            let v: Value = serde_json::from_str(text).ok()?;
            if !v.is_object() {
                errln!("--args-file 必须是 JSON 对象");
                return None;
            }
            args = Some(v);
            i += 2;
            continue;
        }
        if w == "--stdin" {
            let mut buf = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf).ok()?;
            let v: Value = serde_json::from_str(&buf).ok()?;
            if !v.is_object() {
                errln!("stdin 必须是 JSON 对象");
                return None;
            }
            args = Some(v);
            i += 1;
            continue;
        }
        out.push(w);
        i += 1;
    }
    Some((args, out))
}

fn bind_builtin(
    schema: &crate::units::business::tools::api::ToolSchema,
    words: &[&str],
) -> Option<Value> {
    let op = Op {
        id: String::new(),
        aliases: Vec::new(),
        group: "工具".to_string(),
        brief: schema.desc.clone(),
        phase: Phase::Core,
        executor: Executor::Core,
        confirm: false,
        cli: Vec::new(),
        tool: false,
        visibility: "user".to_string(),
        runtime: Runtime::None,
        schema: schema.clone(),
        json: None,
    };
    match crate::units::business::tools::api::parse_op(&op, words) {
        Ok(v) => Some(v),
        Err(f) => {
            errln!(
                "[用法] {}",
                crate::units::business::tools::api::arg_fault_text("", schema, &f)
            );
            None
        }
    }
}

fn bind_action(params: &[CommandParamView], words: &[&str]) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    let mut positional: Vec<&CommandParamView> =
        params.iter().filter(|p| p.positional.is_some()).collect();
    positional.sort_by_key(|p| p.positional);
    let mut pos = 0;
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if let Some(name) = w.strip_prefix("--") {
            let (name, inline) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (name, None),
            };
            let Some(p) = params.iter().find(|p| p.name == name) else {
                return Err(format!("没有旗语 --{}", name));
            };
            let value = if p.ty == "boolean" && inline.is_none() && words.get(i + 1).is_none() {
                Value::Bool(true)
            } else {
                let raw = match inline {
                    Some(v) => v.to_string(),
                    None => {
                        i += 1;
                        words
                            .get(i)
                            .map(|s| (*s).to_string())
                            .ok_or_else(|| format!("--{} 缺值", name))?
                    }
                };
                scalar(&p.ty, raw)?
            };
            if p.ty == "array" {
                let arr = out.entry(name).or_insert_with(|| Value::Array(Vec::new()));
                arr.as_array_mut()
                    .ok_or_else(|| format!("--{} 不是数组", name))?
                    .push(value);
            } else {
                out.insert(name.to_string(), value);
            }
            i += 1;
            continue;
        }
        if let Some(p) = positional.get(pos) {
            out.insert(p.name.clone(), scalar(&p.ty, w.to_string())?);
            pos += 1;
            i += 1;
            continue;
        }
        return Err(format!("多出的位置词：{}", w));
    }
    Ok(Value::Object(out))
}

fn scalar(ty: &str, raw: String) -> Result<Value, String> {
    match ty {
        "integer" => raw
            .parse::<i64>()
            .map(|v| json!(v))
            .map_err(|e| format!("不是整数：{}", e)),
        "number" => raw
            .parse::<f64>()
            .map(|v| json!(v))
            .map_err(|e| format!("不是数字：{}", e)),
        "boolean" => match raw.as_str() {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(format!("不是布尔：{}", raw)),
        },
        _ => Ok(Value::String(raw)),
    }
}
