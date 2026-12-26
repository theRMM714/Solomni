//! 目的：filetools 命令的参数对象 → solomni-filetools 类型化功能 API 的适配。
//! 管：统一 schema 已校验的 JSON 参数拆成调用参数、文本或 JSON 回执的选择、退出码回传。
//! 不管：参数类型与越界（统一 `Op` schema 已校验）、文件操作规则（solomni-filetools）。
//! 联动：api 调本模块；solomni-filetools::api 提供 read / list / grep / 各文件操作实现。

use super::api::Reply;
use serde_json::Value;
use solomni_filetools::api as ft;
use std::path::Path;

fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

fn flag(args: &Value, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn number(args: &Value, name: &str, default: usize) -> usize {
    args.get(name)
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(default)
}

fn path<'a>(args: &'a Value, name: &str) -> Option<&'a Path> {
    text(args, name).map(Path::new)
}

fn greps(args: &Value) -> ft::GrepRequest {
    let globs = args
        .get("glob")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    ft::GrepRequest {
        path: text(args, "path").unwrap_or_default().into(),
        pattern: text(args, "pattern").unwrap_or_default().to_string(),
        globs,
        ignore_case: flag(args, "ignore_case"),
        fixed: flag(args, "fixed"),
        context: number(args, "context", 0),
        max: number(args, "max", 200),
        files_only: flag(args, "files_only"),
        hidden: flag(args, "hidden"),
        no_ignore: flag(args, "no_ignore"),
    }
}

fn call(id: &str, args: &Value) -> Result<ft::Reply, ft::Failure> {
    match id {
        "filetools_read" => ft::read(
            path(args, "path").unwrap_or(Path::new("")),
            number(args, "offset", 1),
            number(args, "limit", 2000),
        ),
        "filetools_list" => ft::list(path(args, "path").unwrap_or(Path::new(""))),
        "filetools_grep" => ft::grep(&greps(args)),
        "filetools_diff" => ft::diff(
            path(args, "old").unwrap_or(Path::new("")),
            path(args, "new").unwrap_or(Path::new("")),
            number(args, "context", 3),
        ),
        "filetools_write" => {
            let has_content = text(args, "content").is_some();
            let has_file = text(args, "content_file").is_some();
            if !has_content && !has_file {
                return Err(ft::Failure {
                    code: 2,
                    text: "[用法] filetools write 需要 content 或 content_file（统一入口不读 stdin）\n".to_string(),
                });
            }
            ft::write(
                path(args, "path").unwrap_or(Path::new("")),
                text(args, "content"),
                path(args, "content_file"),
                text(args, "expect"),
            )
        }
        "filetools_edit" => ft::edit(
            path(args, "path").unwrap_or(Path::new("")),
            text(args, "expect").unwrap_or(""),
            text(args, "old"),
            text(args, "new"),
            path(args, "old_file"),
            path(args, "new_file"),
            flag(args, "replace_all"),
            flag(args, "dry_run"),
        ),
        "filetools_delete" => ft::delete(
            path(args, "path").unwrap_or(Path::new("")),
            text(args, "expect").unwrap_or(""),
        ),
        "filetools_move" => ft::move_file(
            path(args, "from").unwrap_or(Path::new("")),
            path(args, "to").unwrap_or(Path::new("")),
            text(args, "expect").unwrap_or(""),
            text(args, "expect_dest"),
        ),
        "filetools_patch" => {
            let Some(file) = path(args, "file") else {
                return Err(ft::Failure {
                    code: 2,
                    text: "[用法] filetools patch 需要 file（统一入口不读 stdin）\n".to_string(),
                });
            };
            ft::patch(file, flag(args, "dry_run"))
        }
        other => Err(ft::Failure {
            code: 2,
            text: format!("[用法] 未知 filetools 命令：{other}\n"),
        }),
    }
}

pub(super) fn run(id: &str, args: &Value, json: bool) -> Reply {
    match call(id, args) {
        Ok(reply) => Reply {
            text: if json {
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&reply.json).unwrap_or_default()
                )
            } else {
                reply.text
            },
            code: reply.code,
        },
        Err(failure) => Reply {
            text: failure.text,
            code: failure.code,
        },
    }
}
