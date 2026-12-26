//! 目的：filetools 命令的参数对象 → `solomni-filetools` CLI 功能调用的适配。
//! 管：参数到 argv 的翻译、标准输出捕获、退出码回传；执行前必需的输入检查。
//! 不管：参数类型与越界（统一 `Op` schema 已校验）、文件操作规则（solomni-filetools）。
//! 联动：api 调本模块；solomni-filetools 提供 read / list / grep / 各文件操作实现。

use super::api::Reply;
use serde_json::Value;

fn positionals(id: &str) -> &'static [&'static str] {
    match id {
        "filetools_read" | "filetools_list" | "filetools_grep" | "filetools_write"
        | "filetools_edit" | "filetools_delete" => &["path"],
        "filetools_diff" => &["old", "new"],
        "filetools_move" => &["from", "to"],
        _ => &[],
    }
}

fn flag_name(name: &str) -> String {
    name.replace('_', "-")
}

fn value_words(name: &str, value: &Value) -> Vec<String> {
    let flag = format!("--{}", flag_name(name));
    match value {
        Value::Null => Vec::new(),
        Value::Bool(true) => vec![flag],
        Value::Bool(false) => Vec::new(),
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                out.push(flag.clone());
                out.push(match item {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                });
            }
            out
        }
        Value::String(s) => vec![flag, s.clone()],
        other => vec![flag, other.to_string()],
    }
}

fn usage(message: &str) -> Reply {
    Reply {
        text: format!("[用法] {message}\n"),
        code: 2,
    }
}

pub(super) fn run(id: &str, args: &Value, json: bool) -> Reply {
    let object = match args.as_object() {
        Some(o) => o,
        None => return usage("参数必须是 JSON 对象"),
    };
    // 统一命令入口没有 stdin：写文件和打补丁必须显式带内容来源。
    if id == "filetools_write"
        && !object.contains_key("content")
        && !object.contains_key("content_file")
    {
        return usage("filetools write 需要 content 或 content_file（统一入口不读 stdin）");
    }
    if id == "filetools_patch" && !object.contains_key("file") {
        return usage("filetools patch 需要 file（统一入口不读 stdin）");
    }
    let slots = positionals(id);
    let subcommand = id.strip_prefix("filetools_").unwrap_or(id);
    let mut argv: Vec<String> = vec![subcommand.to_string()];
    for name in slots {
        let Some(value) = object.get(*name) else {
            return usage(&format!("缺少位置参数 {name}"));
        };
        match value {
            Value::String(s) => argv.push(s.clone()),
            other => argv.push(other.to_string()),
        }
    }
    for (name, value) in object {
        if slots.contains(&name.as_str()) || name == "json" {
            continue;
        }
        argv.extend(value_words(name, value));
    }
    if json {
        argv.push("--json".to_string());
    }
    let mut stdin = std::io::empty();
    let mut output = Vec::new();
    let code = solomni_filetools::run(&argv, &mut stdin, &mut output);
    Reply {
        text: String::from_utf8_lossy(&output).into_owned(),
        code,
    }
}
