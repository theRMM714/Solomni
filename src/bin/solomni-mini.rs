//! 目的：solomni-mini——按 commands 声明编出的本机 CLI，用于沙箱与虚拟机 guest。
//! 管：filetools 命令的本地参数解析与执行；work 命令的参数原样交给同一份宿主端点；同源 help/schema。
//! 不管：核心 / UI / LLM / 会话；也不复制第二套命令声明——本地集由 `CommandBook::local_cli_commands` 选出。
//! 联动：presentation 的 `filetools` 根前 CLI / `CommandBook` 与命令声明；vm 的 guest helper 以 `--filetools-tool-stdin` 调本入口。

pub use solomni_kernel::kernel;

#[path = "../mini.rs"]
mod mini;

use mini::filetools;

use solomni_cli::{ArgFault, CommandBook, Op, OpBook, ToolSchema, parse, usage_named};
use std::io::Read;

fn local_book() -> Result<CommandBook, String> {
    let ft = CommandBook::from_parts(filetools::api::commands()?, Vec::new(), Default::default())?;
    let ver = CommandBook::from_yaml(include_str!("../units/business/versions/commands.yaml"))?;
    let mut selected = Vec::new();
    for command in ft.local_cli_commands() {
        selected.push(command.clone());
    }
    for command in ver.local_cli_commands() {
        selected.push(command.clone());
    }
    CommandBook::from_parts(selected, Vec::new(), Default::default())
}

fn main() {
    let raw: Vec<String> = crate::kernel::api::env::args()
        .into_iter()
        .skip(1)
        .collect();
    std::process::exit(run(&raw));
}

fn run(raw: &[String]) -> i32 {
    if raw.first().map(String::as_str) == Some("--filetools-tool-stdin") {
        return filetools_stdin(raw);
    }
    let raw = skip_root(raw);
    let Some(first) = raw.first().map(String::as_str) else {
        print!("{}", top_help(&local_book().unwrap_or_default()));
        return 0;
    };
    match first {
        "--help" | "-h" => {
            print!("{}", top_help(&local_book().unwrap_or_default()));
            0
        }
        "--version" | "-v" => {
            println!("solomni-mini {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "filetools" => match local_book() {
            Ok(book) => run_filetools(raw, &book),
            Err(why) => {
                eprintln!("[错误] {why}");
                2
            }
        },
        "work" => run_work(raw),
        other => {
            eprintln!("[用法] solomni-mini 不提供 {other}；本地命令只有 filetools / work。");
            2
        }
    }
}

fn skip_root(raw: &[String]) -> &[String] {
    let mut at = 0usize;
    while at + 1 < raw.len() && raw[at] == "--root" {
        at += 2;
    }
    &raw[at..]
}

fn filetools_stdin(raw: &[String]) -> i32 {
    let id = raw.get(1).map(String::as_str).unwrap_or_default();
    let mut input = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("[用法] filetools helper 读 stdin 失败：{e}");
        return 2;
    }
    let args: serde_json::Value = match serde_json::from_str(&input) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[用法] filetools helper 的参数不是合法 JSON：{e}");
            return 2;
        }
    };
    let reply = filetools::api::run(id, &args, true);
    print!("{}", reply.text);
    reply.code
}

fn run_work(raw: &[String]) -> i32 {
    let args: Vec<String> = raw[1..].to_vec();
    match solomni_work::endpoint::try_remote(&args) {
        Some(out) => {
            print!("{}", out.stdout);
            eprint!("{}", out.stderr);
            out.code
        }
        None => {
            eprintln!(
                "solomni-mini 没有本地 work 存储：work 命令要在会话端点配置存在、且不带 --home 时经宿主端点执行。"
            );
            1
        }
    }
}

struct Cut<'a> {
    json: bool,
    help: bool,
    version: bool,
    schema: bool,
    rest: Vec<&'a str>,
}

fn cut_words<'a>(words: &[&'a str]) -> Result<Cut<'a>, String> {
    let mut cut = Cut {
        json: false,
        help: false,
        version: false,
        schema: false,
        rest: Vec::new(),
    };
    let mut flags_done = false;
    for word in words {
        if !flags_done {
            match *word {
                "--" => {
                    flags_done = true;
                    cut.rest.push(word);
                    continue;
                }
                "--json" => {
                    cut.json = true;
                    continue;
                }
                "--help" | "-h" => {
                    cut.help = true;
                    continue;
                }
                "--version" | "-v" => {
                    cut.version = true;
                    continue;
                }
                "--schema" => {
                    cut.schema = true;
                    continue;
                }
                other if other.starts_with('-') && !other.starts_with("--") && other.len() > 1 => {
                    return Err(format!("没有旗语 {other}（短旗只认 -h / -v）"));
                }
                _ => {}
            }
        }
        cut.rest.push(word);
    }
    Ok(cut)
}

fn resolve(book: &CommandBook, words: &[&str]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (idx, command) in book.commands().iter().enumerate() {
        if command.cli.is_empty() || command.cli.len() > words.len() {
            continue;
        }
        if command.cli.iter().zip(words).all(|(a, b)| a == b) {
            if best.is_none_or(|(_, used)| command.cli.len() > used) {
                best = Some((idx, command.cli.len()));
            }
        }
    }
    best
}

fn run_filetools(raw: &[String], book: &CommandBook) -> i32 {
    let words: Vec<&str> = raw.iter().map(String::as_str).collect();
    let cut = match cut_words(&words) {
        Ok(cut) => cut,
        Err(why) => {
            eprintln!("[用法] {why}");
            return 2;
        }
    };
    if cut.version {
        eprintln!("[提示] filetools 没有自己的版本；版本只有产品层 --version");
        return 2;
    }
    let rest: Vec<&str> = cut.rest.clone();
    if cut.help {
        match help_for(book, &rest) {
            Some(text) => print!("{text}"),
            None => eprintln!("[提示] 未知 filetools 命令：solomni {}", rest.join(" ")),
        }
        return 0;
    }
    let Some((idx, used)) = resolve(book, &rest) else {
        eprintln!(
            "[提示] 未知 filetools 命令：solomni {}（solomni filetools --help 看全部）",
            rest.join(" ")
        );
        return 2;
    };
    let ops = OpBook::from_commands(book);
    let command = &book.commands()[idx];
    let op = &ops.ops()[idx];
    if cut.schema {
        println!(
            "{}",
            serde_json::to_string_pretty(&schema_doc(command, op)).unwrap_or_default()
        );
        return 0;
    }
    let tail = &rest[used..];
    let args = match parse(op, tail) {
        Ok(args) => args,
        Err(fault) => {
            eprintln!("[用法] {}", arg_fault_text(&op.id, &op.schema, &fault));
            return 2;
        }
    };
    let reply = filetools::api::run(&op.id, &args, cut.json);
    print!("{}", reply.text);
    reply.code
}

fn top_help(book: &CommandBook) -> String {
    let mut out = String::from("solomni-mini——按 commands 声明编出的本地 CLI。\n\n命令：\n");
    for command in book.commands() {
        out.push_str(&format!(
            "  solomni-mini {}   {}\n",
            command.cli.join(" "),
            command.brief
        ));
    }
    out
}

fn help_for(book: &CommandBook, words: &[&str]) -> Option<String> {
    if let Some((idx, used)) = resolve(book, words) {
        if used == words.len() {
            let ops = OpBook::from_commands(book);
            let command = &book.commands()[idx];
            let op = &ops.ops()[idx];
            let head = format!("solomni-mini {}", command.cli.join(" "));
            let mut out = format!(
                "{head} — {}\n\n用法：{}\n\n",
                command.brief,
                usage_named(op, &head)
            );
            out.push_str(command.desc.as_deref().unwrap_or(&command.brief));
            out.push_str("\n\n");
            out.push_str(&op.schema.render_for_prompt());
            out.push('\n');
            return Some(out);
        }
    }
    let group: Vec<&solomni_cli::Command> = book
        .commands()
        .iter()
        .filter(|command| {
            command.cli.len() >= words.len() && command.cli.iter().zip(words).all(|(a, b)| a == b)
        })
        .collect();
    if group.is_empty() {
        return None;
    }
    let mut out = format!("solomni-mini {} — 本地命令：\n", words.join(" "));
    for command in group {
        out.push_str(&format!(
            "  solomni-mini {}   {}\n",
            command.cli.join(" "),
            command.brief
        ));
    }
    Some(out)
}

fn schema_doc(command: &solomni_cli::Command, op: &Op) -> serde_json::Value {
    let head = format!("solomni-mini {}", command.cli.join(" "));
    serde_json::json!({
        "id": op.id,
        "command": head,
        "summary": op.brief,
        "description": command.desc.clone().unwrap_or_else(|| op.brief.clone()),
        "usage": usage_named(op, &head),
        "boundary": op.boundary.name(),
        "params": op.schema.params,
        "json_schema": op.schema.to_json_schema(),
        "exit_codes": {"0": "成功", "1": "执行失败", "2": "用法或确认门槛不对"}
    })
}

fn arg_fault_text(name: &str, schema: &ToolSchema, fault: &ArgFault) -> String {
    let why = match fault {
        ArgFault::NotObject => "args 必须是一个参数对象".to_string(),
        ArgFault::Missing(n) => format!("缺少必填参数 {n}"),
        ArgFault::WrongType { name, want } => format!("参数 {name} 需要 {want}"),
        ArgFault::Empty(n) => format!("参数 {n} 不能是空字符串"),
        ArgFault::TooSmall { name, min } => format!("参数 {name} 不能小于 {min}"),
        ArgFault::TooBig { name, max } => format!("参数 {name} 不能大于 {max}"),
        ArgFault::Unknown(n) => format!("没有参数 {n}"),
        ArgFault::NotInValues { name, values } => {
            format!("参数 {name} 只能是 {}", values.join(" / "))
        }
        ArgFault::UnknownFlag(f) => format!("没有旗语 {f}"),
        ArgFault::FlagNeedsValue(f) => format!("旗语 {f} 缺值"),
        ArgFault::Duplicate(n) => format!("参数 {n} 给重了"),
        ArgFault::ExtraOperand(n) => format!("多了声明没接收的参数 {n}"),
    };
    format!("{}。{}\n{}", why, name, schema.render_for_prompt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_book_is_the_declared_local_cli_subset() {
        let book = local_book().expect("本地命令书能建");
        assert_eq!(book.commands().len(), 26);
        assert!(
            book.commands()
                .iter()
                .all(|c| c.name.starts_with("filetools_") || c.name.starts_with("work_cli_"))
        );
        assert!(!book.commands().iter().any(|c| c.name == "shell"));
    }

    #[test]
    fn filetools_read_runs_locally_without_core() {
        let dir = std::env::temp_dir().join(format!("solomni-mini-smoke-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("a.txt");
        std::fs::write(&path, "hello\n").expect("write");
        let args = vec![
            "filetools".to_string(),
            "read".to_string(),
            path.display().to_string(),
            "--json".to_string(),
        ];
        let book = local_book().expect("本地命令书能建");
        assert_eq!(run_filetools(&args, &book), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
