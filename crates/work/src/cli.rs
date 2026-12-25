//! 目的：`solomni work` 独立 CLI 的参数解析、用例调用与文本/JSON 回执；不依赖产品启动。
//! 管：init / set-upstream / info / status / add / commit / push / pull / log / show / diff / restore / ignore / sync / help。
//! 不管：产品命令目录（由产品顶层分派合并）、产品会话与工作区；不带产品根、设置或服务。
//! 联动：service.rs 的 WorkService；api.rs 的回执形状。

use crate::api::*;
use crate::cli_schema;
use crate::service::WorkService;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 目的：一次 CLI 执行的结果（供二进制与测试捕获，不直接打印）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliOutcome {
    fn ok(stdout: String) -> Self {
        CliOutcome {
            code: 0,
            stdout,
            stderr: String::new(),
        }
    }
    fn err(code: i32, msg: String) -> Self {
        CliOutcome {
            code,
            stdout: String::new(),
            stderr: msg,
        }
    }
}

/// 目的：入口：执行 args（不含 `solomni work` 前缀）并按结果退出。
pub fn run(args: &[String]) -> i32 {
    let out = execute(args);
    if !out.stdout.is_empty() {
        print!("{}", out.stdout);
    }
    if !out.stderr.is_empty() {
        eprint!("{}", out.stderr);
    }
    out.code
}

/// 目的：纯函数入口：解析并执行一条 work 命令，返回回执。
pub fn execute(args: &[String]) -> CliOutcome {
    if let Some(out) = crate::endpoint::try_remote(args) {
        return out;
    }
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(e) => return CliOutcome::err(2, format!("参数错误：{e}\n\n{}", help_text())),
    };
    run_parsed(&WorkService::local(), None, parsed)
}

/// 目的：宿主端点侧按绑定好的 home 执行同一条 CLI（不做 home 解析，也不接受 --home）。
pub fn execute_with(service: &WorkService, home: &Path, args: &[String]) -> CliOutcome {
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(e) => return CliOutcome::err(2, format!("参数错误：{e}\n\n{}", help_text())),
    };
    if parsed.options.contains_key("--home") {
        return CliOutcome::err(2, "受控端点不接受 --home：home 由产品绑定\n".to_string());
    }
    run_parsed(service, Some(home), parsed)
}

fn run_parsed(service: &WorkService, fixed_home: Option<&Path>, parsed: Parsed) -> CliOutcome {
    if parsed.schema {
        let command = parsed.positionals.first().map(String::as_str);
        return match cli_schema::schema(command) {
            Ok(value) => CliOutcome::ok(format!(
                "{}\n",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            )),
            Err(e) => CliOutcome::err(2, format!("{e}\n{}", help_text())),
        };
    }
    if parsed.help {
        let cmd = parsed.positionals.first().map(String::as_str);
        return CliOutcome::ok(command_help(cmd));
    }
    let Some(command) = parsed.positionals.first().cloned() else {
        return CliOutcome::ok(help_text());
    };
    let rest: Vec<String> = parsed.positionals[1..].to_vec();
    let home = match fixed_home {
        Some(h) => h.to_path_buf(),
        None => match resolve_home(&parsed.options) {
            Ok(h) => h,
            Err(e) => return CliOutcome::err(2, e),
        },
    };
    let result = dispatch(service, &command, &home, &rest, &parsed);
    match result {
        Ok(value) => {
            if parsed.json {
                let text = match serde_json::to_string_pretty(&value.data) {
                    Ok(t) => t,
                    Err(e) => return CliOutcome::err(1, format!("序列化 JSON 失败：{e}\n")),
                };
                CliOutcome::ok(format!("{text}\n"))
            } else {
                CliOutcome::ok(value.text)
            }
        }
        Err((code, msg)) => CliOutcome::err(code, format!("{msg}\n")),
    }
}

struct Parsed {
    positionals: Vec<String>,
    options: BTreeMap<String, Vec<String>>,
    json: bool,
    help: bool,
    schema: bool,
    clean: bool,
    all: bool,
}

fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut positionals = Vec::new();
    let mut options: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut json = false;
    let mut help = false;
    let mut schema = false;
    let mut clean = false;
    let mut all = false;
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--home" | "--root" | "--message" | "-m" | "--author" | "--limit" | "--before"
            | "--commit" | "--label" | "--paths" | "--last" | "--range" => {
                let name = normalize_opt(arg);
                let Some(v) = args.get(i + 1) else {
                    return Err(format!("{arg} 缺值"));
                };
                options.entry(name).or_default().push(v.clone());
                i += 2;
            }
            "--json" => {
                json = true;
                i += 1;
            }
            "--help" | "-h" => {
                help = true;
                i += 1;
            }
            "--schema" => {
                schema = true;
                i += 1;
            }
            "--clean" => {
                clean = true;
                i += 1;
            }
            "--all" => {
                all = true;
                i += 1;
            }
            other if other.starts_with('-') => return Err(format!("未知选项：{other}")),
            _ => {
                positionals.push(arg.clone());
                i += 1;
            }
        }
    }
    // 选项名允许统一存成 --long 形式，-m 归并到 --message。
    if let Some(v) = options.remove("-m") {
        options
            .entry("--message".to_string())
            .or_default()
            .extend(v);
    }
    Ok(Parsed {
        positionals,
        options,
        json,
        help,
        schema,
        clean,
        all,
    })
}

fn normalize_opt(arg: &str) -> String {
    match arg {
        "-m" => "--message".to_string(),
        other => other.to_string(),
    }
}

fn resolve_home(options: &BTreeMap<String, Vec<String>>) -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("取当前目录失败：{e}"))?;
    if let Some(v) = options.get("--home").and_then(|v| v.last()) {
        let p = PathBuf::from(v);
        return if p.is_absolute() {
            Ok(p)
        } else {
            Ok(cwd.join(p))
        };
    }
    Ok(cwd.join(".work"))
}

fn option<'a>(parsed: &'a Parsed, name: &str) -> Option<&'a str> {
    parsed
        .options
        .get(name)
        .and_then(|v| v.last())
        .map(String::as_str)
}

struct Rendered {
    text: String,
    data: serde_json::Value,
}

fn dispatch(
    service: &WorkService,
    command: &str,
    home: &Path,
    rest: &[String],
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    match command {
        "init" => cmd_init(service, home, rest, parsed),
        "set-upstream" => cmd_set_upstream(service, home, rest, parsed),
        "info" => cmd_info(service, home),
        "status" => cmd_status(service, home),
        "add" => cmd_add(service, home, rest),
        "commit" => cmd_commit(service, home, parsed),
        "push" => cmd_push(service, home),
        "pull" => cmd_pull(service, home),
        "history" => cmd_history(service, home, rest, parsed),
        "log" => cmd_log(service, home, parsed),
        "show" => cmd_show(service, home, rest),
        "diff" => cmd_diff(service, home, rest, parsed),
        "restore" => cmd_restore(service, home, rest),
        "ignore" => cmd_ignore(service, home, rest),
        "sync" => cmd_sync(service, home, rest, parsed),
        "clone" => cmd_clone(service, home, rest, parsed),
        "version" => Ok(Rendered {
            text: format!("solomni-work {}\n", env!("CARGO_PKG_VERSION")),
            data: serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }),
        }),
        other => Err((2, format!("未知的 work 命令：{other}\n\n{}", help_text()))),
    }
}

fn cmd_init(
    service: &WorkService,
    home: &Path,
    rest: &[String],
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    let cwd = std::env::current_dir().map_err(|e| (1, format!("取当前目录失败：{e}")))?;
    let root = match option(parsed, "--root").or_else(|| rest.first().map(String::as_str)) {
        Some(v) => {
            let p = PathBuf::from(v);
            if p.is_absolute() { p } else { cwd.join(p) }
        }
        None => cwd,
    };
    let meta = service.init(home, &root).map_err(io_err)?;
    let info = service.info(home).map_err(io_err)?;
    let text = format!(
        "已初始化 work：{}\n实例 id：{}\n本分支根目录：{}\n上游：{}\n",
        info.home,
        info.id,
        info.root,
        info.upstream.as_deref().unwrap_or("（未设置）")
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&info).unwrap_or(serde_json::json!({ "meta": meta })),
    })
}

fn cmd_set_upstream(
    service: &WorkService,
    home: &Path,
    rest: &[String],
    _parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    if rest.is_empty() {
        return Err((
            2,
            "用法：solomni work set-upstream <上游 .work 地址> 或 --clear".to_string(),
        ));
    }
    let meta = service.set_upstream(home, Some(&rest[0])).map_err(io_err)?;
    let info = service.info(home).map_err(io_err)?;
    let text = format!(
        "上游已设置：{}\n本分支根目录：{}\n",
        meta.upstream.as_deref().unwrap_or("（未设置）"),
        meta.root
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&info).unwrap(),
    })
}

fn cmd_info(service: &WorkService, home: &Path) -> Result<Rendered, (i32, String)> {
    let info = service.info(home).map_err(io_err)?;
    let text = format!(
        "实例：{}\n实例 id：{}\n本分支根目录：{}\n上游：{}\n本分支 head：{}\n上游 head：{}\n",
        info.home,
        info.id,
        info.root,
        info.upstream.as_deref().unwrap_or("（未设置）"),
        fmt_id(info.head),
        fmt_id(info.upstream_head)
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&info).unwrap(),
    })
}

fn cmd_status(service: &WorkService, home: &Path) -> Result<Rendered, (i32, String)> {
    let st = service.status(home).map_err(io_err)?;
    let mut text = String::new();
    text.push_str(&format!(
        "本分支 head：{}\n上游 head：{}\n领先/落后：{} / {}\n",
        fmt_id(st.local_head),
        fmt_id(st.upstream_head),
        st.ahead,
        st.behind
    ));
    if let Some(replay) = &st.replay {
        text.push_str(&format!(
            "进行中的 {} 冲突：剩 {} 条提交；冲突路径：{}；已 add：{}\n",
            replay.direction,
            replay.remaining,
            if replay.conflicts.is_empty() {
                "无".to_string()
            } else {
                replay.conflicts.join("、")
            },
            if replay.resolved.is_empty() {
                "无".to_string()
            } else {
                replay.resolved.join("、")
            }
        ));
    }
    text.push_str(&format!("暂存改动（{}）：\n", st.staged.len()));
    for c in &st.staged {
        text.push_str(&format!(
            "  {} {} {}\n",
            change_mark(c.kind),
            c.path,
            short_hash(&c.hash)
        ));
    }
    text.push_str(&format!("未暂存改动（{}）：\n", st.unstaged.len()));
    for c in &st.unstaged {
        text.push_str(&format!(
            "  {} {} {}\n",
            change_mark(c.kind),
            c.path,
            short_hash(&c.hash)
        ));
    }
    text.push_str(&format!("未跟踪（{}）：\n", st.untracked.len()));
    for p in &st.untracked {
        text.push_str(&format!("  ? {}\n", p));
    }
    Ok(Rendered {
        text,
        data: serde_json::to_value(&st).unwrap(),
    })
}

fn cmd_add(service: &WorkService, home: &Path, rest: &[String]) -> Result<Rendered, (i32, String)> {
    if rest.is_empty() {
        return Err((2, "用法：solomni work add <路径…>".to_string()));
    }
    let report = service.add(home, rest).map_err(io_err)?;
    let text = format!(
        "已暂存：{}；暂存删除：{}；未变：{}\n",
        if report.staged.is_empty() {
            "无".to_string()
        } else {
            report.staged.join("、")
        },
        if report.deleted.is_empty() {
            "无".to_string()
        } else {
            report.deleted.join("、")
        },
        report.unchanged
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_commit(
    service: &WorkService,
    home: &Path,
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    let message = option(parsed, "--message")
        .filter(|m| !m.trim().is_empty())
        .ok_or_else(|| {
            (
                2,
                "用法：solomni work commit -m <提交说明> [--author <作者>]".to_string(),
            )
        })?;
    let author = option(parsed, "--author")
        .map(str::to_string)
        .or_else(|| std::env::var("SOLOMNI_WORK_AUTHOR").ok())
        .unwrap_or_else(|| "user".to_string());
    let report = service
        .commit(
            home,
            &CommitRequest {
                message: message.to_string(),
                author,
                time: now(),
            },
        )
        .map_err(io_err)?;
    let text = format!("已提交：{}（{} 条改动）\n", report.id, report.changes.len());
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_push(service: &WorkService, home: &Path) -> Result<Rendered, (i32, String)> {
    let report = service
        .push(home, &PushRequest::default())
        .map_err(io_err)?;
    let text = format!(
        "推送完成：上游 head {}，重放 {} 条提交，净改动 {} 条，未推送 {}\n",
        fmt_id(report.upstream_head),
        report.replayed,
        report.changes.len(),
        report.unpushed
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_pull(service: &WorkService, home: &Path) -> Result<Rendered, (i32, String)> {
    let report = service.pull(home).map_err(io_err)?;
    let text = format!(
        "拉取完成：本分支 head {}，上游 head {}，重放 {} 条{}，\n",
        fmt_id(report.local_head),
        fmt_id(report.upstream_head),
        report.replayed,
        if report.aligned { "，已对齐" } else { "" }
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_history(
    service: &WorkService,
    home: &Path,
    rest: &[String],
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    if rest.first().map(String::as_str) != Some("squash") || rest.len() > 1 {
        return Err((2, "用法：solomni work history squash (--all | --last N | --range BASE..TIP) --message <说明>".to_string()));
    }
    let selected = [
        parsed.all,
        parsed.options.contains_key("--last"),
        parsed.options.contains_key("--range"),
    ]
    .into_iter()
    .filter(|v| *v)
    .count();
    if selected != 1 {
        return Err((2, "--all、--last、--range 必须且只能给一个".to_string()));
    }
    let range = if parsed.all {
        HistorySquashRange::All
    } else if let Some(n) = option(parsed, "--last") {
        let n = n
            .parse::<usize>()
            .map_err(|_| (2, format!("--last 不是数字：{n}")))?;
        HistorySquashRange::Last(n)
    } else {
        let raw = option(parsed, "--range").unwrap_or_default();
        let Some((base, tip)) = raw.split_once("..") else {
            return Err((2, "--range 必须写成 BASE..TIP".to_string()));
        };
        if tip.contains("..") {
            return Err((2, "--range 只能写一个 BASE..TIP".to_string()));
        }
        HistorySquashRange::Range {
            base: parse_id(base).map_err(|e| (2, e))?,
            tip: parse_id(tip).map_err(|e| (2, e))?,
        }
    };
    let message = option(parsed, "--message")
        .filter(|m| !m.trim().is_empty())
        .ok_or_else(|| (2, "history squash 需要非空的 --message".to_string()))?;
    let author = option(parsed, "--author")
        .map(str::to_string)
        .or_else(|| std::env::var("SOLOMNI_WORK_AUTHOR").ok())
        .unwrap_or_else(|| "user".to_string());
    let report = service
        .squash_history(
            home,
            &HistorySquashRequest {
                range,
                message: message.to_string(),
                author,
                time: now(),
            },
        )
        .map_err(io_err)?;
    let text = format!(
        "已重建历史：{} 个提交合并成 #{}（旧 head #{}）\n",
        report.folded, report.head, report.previous_head
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_log(service: &WorkService, home: &Path, parsed: &Parsed) -> Result<Rendered, (i32, String)> {
    let limit = option(parsed, "--limit")
        .map(|v| {
            v.parse::<usize>()
                .map_err(|_| (2, format!("--limit 不是数字：{v}")))
        })
        .transpose()?
        .unwrap_or(20);
    let before = option(parsed, "--before")
        .map(parse_id)
        .transpose()
        .map_err(|e| (2, e))?;
    let log = service.log(home, limit, before).map_err(io_err)?;
    let mut text = String::new();
    if let Some(h) = &log.head {
        text.push_str(&format!("当前 head：{} {} {}\n", h.id, h.author, h.message));
    }
    for c in &log.commits {
        text.push_str(&format!(
            "{} {}{}{} {} · {}（{} 条改动）\n",
            c.id,
            if c.on_head { "*" } else { " " },
            if c.in_upstream { "↑" } else { " " },
            " ",
            c.author,
            c.message,
            c.changes
        ));
    }
    if log.truncated {
        text.push_str("…（还有更早提交）\n");
    }
    Ok(Rendered {
        text,
        data: serde_json::to_value(&log).unwrap(),
    })
}

fn cmd_show(
    service: &WorkService,
    home: &Path,
    rest: &[String],
) -> Result<Rendered, (i32, String)> {
    let Some(raw_id) = rest.first() else {
        return Err((2, "用法：solomni work show <提交号> [路径]".to_string()));
    };
    let id = parse_id(raw_id).map_err(|e| (2, e))?;
    if let Some(path) = rest.get(1) {
        let f = service.commit_file(home, id, path).map_err(io_err)?;
        let text = format!(
            "{} @ {}（{} 字节，{}）\n{}",
            f.path,
            f.hash,
            f.size,
            f.media_type.as_deref().unwrap_or("未知类型"),
            f.text.as_deref().unwrap_or("（二进制或无法按文本预览）")
        );
        return Ok(Rendered {
            text,
            data: serde_json::to_value(&f).unwrap(),
        });
    }
    let detail = service.commit_view(home, id).map_err(io_err)?;
    let mut text = format!(
        "提交 {} 作者 {} 时间 {}\n{}\n",
        detail.id, detail.author, detail.time, detail.message
    );
    for c in &detail.changes {
        text.push_str(&format!(
            "  {} {} {}\n",
            change_mark(c.kind),
            c.path,
            short_hash(&c.hash)
        ));
    }
    if detail.changes_truncated {
        text.push_str("…（改动清单已截断）\n");
    }
    Ok(Rendered {
        text,
        data: serde_json::to_value(&detail).unwrap(),
    })
}

fn cmd_diff(
    service: &WorkService,
    home: &Path,
    rest: &[String],
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    let mut rest = rest.to_vec();
    let scope = if let Some(first) = rest.first() {
        if matches!(first.as_str(), "working" | "staged" | "branch" | "commit") {
            let s = rest.remove(0);
            DiffScope::parse(&s).map_err(|e| (2, e))?
        } else {
            DiffScope::Working
        }
    } else {
        DiffScope::Working
    };
    let commit = option(parsed, "--commit")
        .map(parse_id)
        .transpose()
        .map_err(|e| (2, e))?;
    let report = service
        .diff(
            home,
            &DiffRequest {
                scope,
                paths: rest,
                commit,
            },
        )
        .map_err(io_err)?;
    let mut text = String::new();
    for e in &report.entries {
        text.push_str(&format!(
            "{} {}（{} 字节）\n",
            change_mark(e.kind),
            e.path,
            e.size
        ));
        if let Some(d) = &e.diff {
            text.push_str(d);
            text.push('\n');
        } else if e.binary {
            text.push_str("  （二进制，无文本差异）\n");
        } else if e.too_large {
            text.push_str("  （文件过大，无文本差异）\n");
        }
    }
    if report.total == 0 {
        text.push_str("无差异\n");
    }
    if report.truncated {
        text.push_str(&format!("…（共 {} 条差异，已截断）\n", report.total));
    }
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_restore(
    service: &WorkService,
    home: &Path,
    rest: &[String],
) -> Result<Rendered, (i32, String)> {
    if rest.is_empty() {
        return Err((2, "用法：solomni work restore <路径…>".to_string()));
    }
    let report = service.restore(home, rest).map_err(io_err)?;
    let text = format!(
        "已恢复：{}；未变：{}\n",
        if report.restored.is_empty() {
            "无".to_string()
        } else {
            report.restored.join("、")
        },
        report.unchanged
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_ignore(
    service: &WorkService,
    home: &Path,
    rest: &[String],
) -> Result<Rendered, (i32, String)> {
    let op = rest.first().map(String::as_str).unwrap_or("list");
    let patterns: Vec<String> = if rest.len() > 1 {
        rest[1..].to_vec()
    } else {
        Vec::new()
    };
    let report = service.ignore(home, op, &patterns).map_err(io_err)?;
    let text = format!("{}\n", report.rules.join("\n"));
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_sync(
    service: &WorkService,
    home: &Path,
    rest: &[String],
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    let message = option(parsed, "--message").unwrap_or("同步工作树");
    let author = option(parsed, "--author")
        .map(str::to_string)
        .or_else(|| std::env::var("SOLOMNI_WORK_AUTHOR").ok())
        .unwrap_or_else(|| "user".to_string());
    let report = service
        .commit_working(
            home,
            rest,
            &[],
            &CommitRequest {
                message: message.to_string(),
                author,
                time: now(),
            },
        )
        .map_err(io_err)?;
    let text = format!(
        "同步完成：{}（{} 条改动）\n",
        report
            .commit
            .map(|id| id.to_string())
            .unwrap_or_else(|| "无新改动".to_string()),
        report.changes.len()
    );
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn cmd_clone(
    service: &WorkService,
    home: &Path,
    rest: &[String],
    parsed: &Parsed,
) -> Result<Rendered, (i32, String)> {
    if !rest.is_empty() {
        return Err((
            2,
            "用法：solomni work clone [--label 名] [--paths 路径…] [--clean]".to_string(),
        ));
    }
    let paths: Vec<String> = parsed.options.get("--paths").cloned().unwrap_or_default();
    let report = crate::clone::run(
        service,
        home,
        option(parsed, "--label"),
        &paths,
        parsed.clean,
    )
    .map_err(io_err)?;
    let text = if parsed.clean {
        if report.cleaned {
            format!(
                "已清理 .clone/{}（直接删文件系统，不可找回）\n",
                report.label
            )
        } else {
            format!(".clone/{} 不存在（已是清理状态）\n", report.label)
        }
    } else {
        let mut s = format!(
            "已把 upstream 工作树拷到 .clone/{}：{} 个文件，{} 字节（{}）。不产生提交或 refs。\n",
            report.label, report.copied, report.bytes, report.method
        );
        if report.skipped > 0 {
            s.push_str(&format!("跳过 {} 个读不到的条目。\n", report.skipped));
        }
        if !report.missing.is_empty() {
            s.push_str(&format!(
                "paths 里有未匹配到：{}\n",
                report.missing.join("、")
            ));
        }
        s
    };
    Ok(Rendered {
        text,
        data: serde_json::to_value(&report).unwrap(),
    })
}

fn io_err(e: String) -> (i32, String) {
    (1, format!("错误：{e}"))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_id(raw: &str) -> Result<u64, String> {
    let t = raw.trim();
    if let Ok(v) = t.parse::<u64>() {
        return Ok(v);
    }
    let hex = t.strip_prefix("0x").unwrap_or(t);
    if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return u64::from_str_radix(hex, 16).map_err(|e| format!("提交号不合法：{raw}（{e}）"));
    }
    Err(format!("提交号不合法：{raw}"))
}

fn fmt_id(id: Option<u64>) -> String {
    id.map(|v| v.to_string())
        .unwrap_or_else(|| "（无）".to_string())
}

fn short_hash(hash: &str) -> &str {
    &hash[..hash.len().min(12)]
}

fn change_mark(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Add => "+",
        ChangeKind::Modify => "~",
        ChangeKind::Delete => "-",
    }
}

/// 目的：独立 CLI 的根帮助（产品顶层帮助另行引用）。
pub fn help_text() -> String {
    [
        "Solomni work —— 轻量版本控制",
        "",
        "用法：solomni work <命令> [选项]",
        "      solomni work [--home <目录>] <命令> [参数]",
        "",
        "命令：",
        "  init [根目录] [--root <目录>]   创建 work；默认根 = 当前目录，.work = 当前目录/.work",
        "  set-upstream <地址>             把另一个分支的 .work（或包含 .work 的工作根）设为上游",
        "  info                            显示实例、根、上游与提交头",
        "  status                          本分支 / 暂存 / 工作树 / 上游状态",
        "  add <路径…>                     暂存文件或目录（不存在的受管路径 = 暂存删除）",
        "  commit -m <说明>                提交暂存区；--author 指定作者",
        "  push                            把本分支本地提交重放到上游并更新上游；冲突时暂停，解决并 add 后重试",
        "  pull                            把上游变化合并进本分支（保留本地提交）；冲突暂停同 push",
        "  history squash (--all|--last N|--range A..B) --message <说明>  把当前 HEAD 的连续历史合并成一个新提交",
        "  log [--limit N] [--before ID]   提交历史",
        "  show <提交号> [路径]            提交详情或文件预览",
        "  diff [working|staged|branch|commit] [--commit ID] [路径…]",
        "  restore <路径…>                 把工作树路径恢复成本分支 head",
        "  ignore [list|add|remove] [规则…]  读写 .workignore",
        "  sync [路径…]                    把工作树当前内容记成一条提交（不经过暂存）",
        "  clone [--label 名] [--paths 路径…] [--clean]  把 upstream 工作树忠实拷进 .clone/<label>，或清理该副本",
        "  version / help",
        "",
        "通用选项：--home <目录> 指向 .work；--json 输出机器可读 JSON；--schema 输出结构化命令契约。",
    ]
    .join("\n")
        + "\n"
}

fn command_help(command: Option<&str>) -> String {
    match command {
        Some(c) if !c.is_empty() => format!("{}\n\n{}", c, help_text()),
        _ => help_text(),
    }
}
