//! 目的：`solomni filetools` 的参数解析、命令分派与退出码——严格旗语，未知旗语与缺必填一律用法错误（2）。
//! 管：`run`（argv 不含一级词 `filetools`，stdin / stdout 由调用方注入）、通用选项解析、各命令的参数校验与回执渲染。
//! 不管：匹配与写盘规则（在 `read.rs` / `grep.rs` / `ops.rs` / `patch.rs`）；帮助文案（在 `help.rs`）。
//! 联动：`lib.rs` 重导出 `run`；`solomni filetools` 独立入口转调；`--json` 走各回执的 serde 序列化。

use crate::error::{FS_INVALID_UTF8, Fault};
use crate::{diff, grep, help, ops, patch, paths, read};
use serde::Serialize;
use solomni_fs::hash::is_content_hash;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// 目的：执行一条 filetools 命令：`args` 不含一级词 `filetools`；输出（含错误）写到 `stdout`；返回进程退出码。
/// 返回：0 成功（grep：有命中）；1 业务拒绝或 grep 无命中；2 用法 / 参数错误或 grep 错误。
pub fn run(args: &[String], stdin: &mut dyn BufRead, stdout: &mut dyn Write) -> i32 {
    ops::ensure_lock_space();
    let (text, code) = execute(args, stdin);
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush());
    if written.is_err() {
        return 1;
    }
    code
}

fn execute(args: &[String], stdin: &mut dyn BufRead) -> (String, i32) {
    let Some(first) = args.first() else {
        return (help::help(&[]), 0);
    };
    if first == "help" || first == "--help" || first == "-h" {
        let words: Vec<&str> = if first == "help" {
            args[1..].iter().map(String::as_str).collect()
        } else {
            Vec::new()
        };
        return (help::help(&words), 0);
    }
    let rest = &args[1..];
    let command = first.as_str();
    let result = match command {
        "read" => cmd_read(rest),
        "list" => cmd_list(rest),
        "grep" => cmd_grep(rest),
        "diff" => cmd_diff(rest),
        "write" => cmd_write(rest, stdin),
        "edit" => cmd_edit(rest),
        "patch" => cmd_patch(rest, stdin),
        "delete" => cmd_delete(rest),
        "move" => cmd_move(rest),
        other => Err(CliError::Usage(format!(
            "未知的 filetools 命令：{other}；可用命令：read / list / grep / diff / write / edit / patch / delete / move（help 看说明）"
        ))),
    };
    match result {
        Ok((text, code)) => (text, code),
        Err(error) => (error.render(), error.code()),
    }
}

enum CliError {
    Usage(String),
    Runtime(Fault),
    GrepError(String),
}

impl CliError {
    fn code(&self) -> i32 {
        match self {
            CliError::Runtime(_) => 1,
            CliError::Usage(_) | CliError::GrepError(_) => 2,
        }
    }

    fn render(&self) -> String {
        match self {
            CliError::Usage(message) => format!(
                "[用法] {message}\n用 \"solomni filetools help <命令>\" 查看该命令的用法。\n"
            ),
            CliError::Runtime(fault) => format!("[错误] [{}] {}\n", fault.code, fault.message),
            CliError::GrepError(message) => format!("[错误] {message}\n"),
        }
    }
}

impl From<Fault> for CliError {
    fn from(fault: Fault) -> CliError {
        CliError::Runtime(fault)
    }
}

fn render_json<T: Serialize>(value: &T) -> String {
    match serde_json::to_string_pretty(value) {
        Ok(text) => format!("{text}\n"),
        Err(error) => format!("{{\"error\":\"JSON 序列化失败：{error}\"}}\n"),
    }
}

struct Spec {
    values: &'static [&'static str],
    flags: &'static [&'static str],
    multi: &'static [&'static str],
    min_pos: usize,
    max_pos: usize,
}

struct Parsed {
    positionals: Vec<String>,
    values: BTreeMap<String, String>,
    multi: BTreeMap<String, Vec<String>>,
    flags: BTreeSet<String>,
    help: bool,
    json: bool,
}

impl Parsed {
    fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    fn multi(&self, name: &str) -> Vec<String> {
        self.multi.get(name).cloned().unwrap_or_default()
    }
}

fn parse_args(args: &[String], spec: &Spec) -> Result<Parsed, CliError> {
    let mut parsed = Parsed {
        positionals: Vec::new(),
        values: BTreeMap::new(),
        multi: BTreeMap::new(),
        flags: BTreeSet::new(),
        help: false,
        json: false,
    };
    let mut literal = false;
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        if !literal {
            if arg == "--" {
                literal = true;
                i += 1;
                continue;
            }
            if arg == "--help" || arg == "-h" {
                parsed.help = true;
                i += 1;
                continue;
            }
            if arg == "--json" {
                parsed.json = true;
                i += 1;
                continue;
            }
            if arg == "--force" {
                return Err(CliError::Usage(
                    "不支持 --force：覆盖已有文件必须带 --expect <sha256>，edit / delete 也必须带版本前置条件；没有无条件整份覆盖入口。".to_string(),
                ));
            }
            if let Some(body) = arg.strip_prefix("--") {
                let (name, inline) = match body.split_once('=') {
                    Some((head, value)) => (format!("--{head}"), Some(value.to_string())),
                    None => (arg.clone(), None),
                };
                let is_value = spec.values.contains(&name.as_str());
                let is_multi = spec.multi.contains(&name.as_str());
                if is_value || is_multi {
                    let value = match inline {
                        Some(value) => value,
                        None => {
                            i += 1;
                            match args.get(i) {
                                Some(value) => value.clone(),
                                None => {
                                    return Err(CliError::Usage(format!("{name} 缺值")));
                                }
                            }
                        }
                    };
                    if is_multi {
                        parsed.multi.entry(name).or_default().push(value);
                    } else {
                        match parsed.values.entry(name) {
                            std::collections::btree_map::Entry::Occupied(entry) => {
                                return Err(CliError::Usage(format!("选项重复：{}", entry.key())));
                            }
                            std::collections::btree_map::Entry::Vacant(slot) => {
                                slot.insert(value);
                            }
                        }
                    }
                    i += 1;
                    continue;
                }
                if spec.flags.contains(&name.as_str()) {
                    if inline.is_some() {
                        return Err(CliError::Usage(format!("{name} 不接受取值")));
                    }
                    parsed.flags.insert(name);
                    i += 1;
                    continue;
                }
                return Err(CliError::Usage(format!(
                    "未知选项：{arg}（可用 -- 结束选项；help 查看用法）"
                )));
            }
            if arg.starts_with('-') && arg != "-" {
                return Err(CliError::Usage(format!("未知选项：{arg}")));
            }
        }
        parsed.positionals.push(arg.clone());
        i += 1;
    }
    if parsed.help {
        return Ok(parsed);
    }
    let count = parsed.positionals.len();
    if count < spec.min_pos || count > spec.max_pos {
        let want = if spec.min_pos == spec.max_pos {
            format!("{} 个", spec.min_pos)
        } else {
            format!("{}..={} 个", spec.min_pos, spec.max_pos)
        };
        return Err(CliError::Usage(format!(
            "位置参数个数不对：需要 {want}，收到 {count} 个"
        )));
    }
    Ok(parsed)
}

fn parse_positive(option: &str, raw: &str) -> Result<usize, CliError> {
    match raw.trim().parse::<usize>() {
        Ok(value) if value >= 1 => Ok(value),
        _ => Err(CliError::Usage(format!(
            "{option} 必须是正整数（≥ 1）；收到：{raw:?}"
        ))),
    }
}

fn parse_bounded(option: &str, raw: &str, min: usize, max: usize) -> Result<usize, CliError> {
    match raw.trim().parse::<usize>() {
        Ok(value) if value >= min && value <= max => Ok(value),
        _ => Err(CliError::Usage(format!(
            "{option} 必须是 {min}..={max} 的整数；收到：{raw:?}"
        ))),
    }
}

fn expect_hash(raw: &str, option: &str) -> Result<String, CliError> {
    let value = raw.trim();
    if !is_content_hash(value) {
        return Err(CliError::Usage(format!(
            "{option} 必须是整份文件原始字节的 SHA-256（64 位小写十六进制）；收到：{raw:?}。可用 read 回执里的 version。"
        )));
    }
    Ok(value.to_string())
}

fn require_expect(parsed: &Parsed, command: &str) -> Result<String, CliError> {
    match parsed.value("--expect") {
        Some(raw) => expect_hash(raw, "--expect"),
        None => Err(CliError::Usage(format!(
            "{command} 必须带 --expect <sha256>：整份文件原始字节的版本（用 read 回执里的 version）；没有无版本覆盖入口。"
        ))),
    }
}

fn optional_expect(parsed: &Parsed, option: &str) -> Result<Option<String>, CliError> {
    match parsed.value(option) {
        Some(raw) => Ok(Some(expect_hash(raw, option)?)),
        None => Ok(None),
    }
}

fn read_input_bytes(path: &Path) -> Result<Vec<u8>, CliError> {
    std::fs::read(path).map_err(|error| CliError::Runtime(Fault::io(path, error)))
}

fn read_input_text(path: &Path) -> Result<String, CliError> {
    let bytes = read_input_bytes(path)?;
    String::from_utf8(bytes).map_err(|_| CliError::Runtime(Fault::invalid_utf8(path)))
}

fn read_stdin_bytes(stdin: &mut dyn BufRead) -> Result<Vec<u8>, CliError> {
    let mut bytes = Vec::new();
    stdin.read_to_end(&mut bytes).map_err(|error| {
        CliError::Runtime(Fault::new(
            solomni_fs::fs::FS_IO,
            format!("读 stdin 失败：{error}"),
        ))
    })?;
    Ok(bytes)
}

fn text_source(
    parsed: &Parsed,
    inline: &str,
    file: &str,
    what: &str,
) -> Result<Option<String>, CliError> {
    match (parsed.value(inline), parsed.value(file)) {
        (Some(_), Some(_)) => Err(CliError::Usage(format!(
            "{inline} 与 {file} 只能给一个（{what}）"
        ))),
        (Some(text), None) => Ok(Some(text.to_string())),
        (None, Some(path)) => Ok(Some(read_input_text(Path::new(path))?)),
        (None, None) => Ok(None),
    }
}

fn cmd_read(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--offset", "--limit"],
        flags: &[],
        multi: &[],
        min_pos: 1,
        max_pos: 1,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["read"]), 0));
    }
    let offset = match parsed.value("--offset") {
        Some(raw) => parse_positive("--offset", raw)?,
        None => read::DEFAULT_READ_OFFSET,
    };
    let limit = match parsed.value("--limit") {
        Some(raw) => parse_positive("--limit", raw)?,
        None => read::DEFAULT_READ_LIMIT,
    };
    let receipt = read::read_file(Path::new(&parsed.positionals[0]), offset, limit)?;
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, 0))
}

fn cmd_list(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &[],
        flags: &[],
        multi: &[],
        min_pos: 1,
        max_pos: 1,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["list"]), 0));
    }
    let receipt = read::list_dir(Path::new(&parsed.positionals[0]))?;
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, 0))
}

fn cmd_grep(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--pattern", "--context", "--max"],
        flags: &[
            "--ignore-case",
            "--fixed",
            "--files-only",
            "--hidden",
            "--no-ignore",
        ],
        multi: &["--glob"],
        min_pos: 1,
        max_pos: 1,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["grep"]), 0));
    }
    let pattern = match parsed.value("--pattern") {
        Some(pattern) if !pattern.is_empty() => pattern.to_string(),
        Some(_) => {
            return Err(CliError::Usage(
                "grep 的 --pattern 不能是空字符串".to_string(),
            ));
        }
        None => {
            return Err(CliError::Usage("grep 必须带 --pattern <p>".to_string()));
        }
    };
    let context = match parsed.value("--context") {
        Some(raw) => parse_bounded("--context", raw, 0, 10)?,
        None => 0,
    };
    let max = match parsed.value("--max") {
        Some(raw) => parse_bounded("--max", raw, 1, 500)?,
        None => 200,
    };
    let globs: Vec<String> = parsed
        .multi("--glob")
        .into_iter()
        .map(|glob| glob.trim().to_string())
        .filter(|glob| !glob.is_empty())
        .collect();
    let options = grep::GrepOptions {
        path: PathBuf::from(&parsed.positionals[0]),
        pattern,
        globs,
        ignore_case: parsed.flag("--ignore-case"),
        fixed: parsed.flag("--fixed"),
        context,
        max,
        files_only: parsed.flag("--files-only"),
        hidden: parsed.flag("--hidden"),
        no_ignore: parsed.flag("--no-ignore"),
    };
    let receipt = match grep::run_grep(&options) {
        Ok(receipt) => receipt,
        Err(fault) if fault.usage => return Err(CliError::Usage(fault.message)),
        Err(fault) => return Err(CliError::GrepError(fault.message)),
    };
    let code = if receipt.hits == 0 { 1 } else { 0 };
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, code))
}

fn cmd_write(args: &[String], stdin: &mut dyn BufRead) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--content", "--content-file", "--from-file", "--expect"],
        flags: &[],
        multi: &[],
        min_pos: 1,
        max_pos: 1,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["write"]), 0));
    }
    let content_inline = parsed.value("--content");
    let content_file = match (parsed.value("--content-file"), parsed.value("--from-file")) {
        (Some(_), Some(_)) => {
            return Err(CliError::Usage(
                "--content-file 与 --from-file 是同一选项的别名，只能给一个".to_string(),
            ));
        }
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    };
    if content_inline.is_some() && content_file.is_some() {
        return Err(CliError::Usage(
            "--content 与 --content-file 只能二选一".to_string(),
        ));
    }
    let bytes = match (content_inline, content_file) {
        (Some(text), _) => text.as_bytes().to_vec(),
        (None, Some(file)) => read_input_bytes(Path::new(file))?,
        (None, None) => read_stdin_bytes(stdin)?,
    };
    if std::str::from_utf8(&bytes).is_err() {
        return Err(CliError::Runtime(Fault::new(
            FS_INVALID_UTF8,
            "要写入的内容不是合法 UTF-8：write 只写 UTF-8 文本。",
        )));
    }
    let expect = optional_expect(&parsed, "--expect")?;
    let receipt = ops::write_file(Path::new(&parsed.positionals[0]), &bytes, expect.as_deref())?;
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, 0))
}

fn cmd_diff(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--context"],
        flags: &[],
        multi: &[],
        min_pos: 2,
        max_pos: 2,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["diff"]), 0));
    }
    let context = match parsed.value("--context") {
        Some(raw) => parse_bounded("--context", raw, 0, 50)?,
        None => diff::DEFAULT_DIFF_CONTEXT,
    };
    let receipt = diff::diff_files(
        Path::new(&parsed.positionals[0]),
        Path::new(&parsed.positionals[1]),
        context,
    )?;
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, 0))
}

fn cmd_edit(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--expect", "--old", "--new", "--old-file", "--new-file"],
        flags: &["--replace-all", "--dry-run"],
        multi: &[],
        min_pos: 1,
        max_pos: 1,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["edit"]), 0));
    }
    let expect = require_expect(&parsed, "edit")?;
    let old = text_source(&parsed, "--old", "--old-file", "edit 的锚点原文")?.ok_or_else(|| {
        CliError::Usage("edit 缺少 --old <文本> 或 --old-file <文件>".to_string())
    })?;
    let new = text_source(&parsed, "--new", "--new-file", "替换文本")?.ok_or_else(|| {
        CliError::Usage(
            "edit 缺少 --new <文本> 或 --new-file <文件>（删除锚点用 --new \"\"）".to_string(),
        )
    })?;
    if old.is_empty() {
        return Err(CliError::Usage(
            "--old 不能为空：锚点必须是非空原文".to_string(),
        ));
    }
    let outcome = ops::edit_file(
        Path::new(&parsed.positionals[0]),
        &expect,
        &old,
        &new,
        parsed.flag("--replace-all"),
        parsed.flag("--dry-run"),
    )?;
    let text = match outcome {
        ops::EditOutcome::Written(receipt) => {
            if parsed.json {
                render_json(&receipt)
            } else {
                receipt.to_text()
            }
        }
        ops::EditOutcome::Preview(preview) => {
            if parsed.json {
                render_json(&preview)
            } else {
                preview.to_text()
            }
        }
    };
    Ok((text, 0))
}

fn cmd_delete(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--expect"],
        flags: &[],
        multi: &[],
        min_pos: 1,
        max_pos: 1,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["delete"]), 0));
    }
    let expect = require_expect(&parsed, "delete")?;
    let receipt = ops::delete_file(Path::new(&parsed.positionals[0]), &expect)?;
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, 0))
}

fn cmd_move(args: &[String]) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--expect", "--expect-dest"],
        flags: &[],
        multi: &[],
        min_pos: 2,
        max_pos: 2,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["move"]), 0));
    }
    let expect = require_expect(&parsed, "move")?;
    let expect_dest = optional_expect(&parsed, "--expect-dest")?;
    let from = Path::new(&parsed.positionals[0]);
    let to = Path::new(&parsed.positionals[1]);
    if ops::is_same_path(from, to)? {
        return Err(CliError::Usage(
            "move 的源和目标不能是同一个路径".to_string(),
        ));
    }
    let receipt = ops::move_file(from, to, &expect, expect_dest.as_deref())?;
    let text = if parsed.json {
        render_json(&receipt)
    } else {
        receipt.to_text()
    };
    Ok((text, 0))
}

fn cmd_patch(args: &[String], stdin: &mut dyn BufRead) -> Result<(String, i32), CliError> {
    let spec = Spec {
        values: &["--file"],
        flags: &["--dry-run"],
        multi: &[],
        min_pos: 0,
        max_pos: 0,
    };
    let parsed = parse_args(args, &spec)?;
    if parsed.help {
        return Ok((help::help(&["patch"]), 0));
    }
    let bytes = match parsed.value("--file") {
        Some(file) => read_input_bytes(Path::new(file))?,
        None => read_stdin_bytes(stdin)?,
    };
    let body = String::from_utf8(bytes)
        .map_err(|_| CliError::Runtime(Fault::new(FS_INVALID_UTF8, "补丁正文不是合法 UTF-8。")))?;
    let blocks = patch::parse(&body).map_err(|error| CliError::Usage(error.to_string()))?;
    let mut resolved: Vec<PathBuf> = Vec::with_capacity(blocks.len());
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (index, block) in blocks.iter().enumerate() {
        let label = Path::new(block.path());
        let abs = paths::resolve(label)?;
        if let Some(first) = seen.insert(paths::key(&abs), index + 1) {
            return Err(CliError::Usage(format!(
                "同一路径在补丁里出现了两次：{}（第 {} 块与第 {} 块，第 {} 行起）；重复路径拒绝，整笔不写。",
                paths::display(label),
                first,
                index + 1,
                block.line()
            )));
        }
        resolved.push(abs);
    }
    let outcome = ops::apply_patch(&blocks, &resolved, parsed.flag("--dry-run"))?;
    let text = match outcome {
        ops::PatchOutcome::Written(receipt) => {
            if parsed.json {
                render_json(&receipt)
            } else {
                receipt.to_text()
            }
        }
        ops::PatchOutcome::Preview(preview) => {
            if parsed.json {
                render_json(&preview)
            } else {
                preview.to_text()
            }
        }
    };
    Ok((text, 0))
}
