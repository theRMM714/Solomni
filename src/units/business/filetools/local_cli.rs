//! 目的：solomni-mini 的本地 CLI 实现——命令书选取、filetools 子命令参数解析与执行。
//! 管：`local_book` / `run_filetools` 与它们的参数词法 / 帮助 / schema 投影；由 mini 与产品测试共用。
//! 不管：命令声明内容（commands.yaml）、bin 入口分发与 work 端点转发（分别在各 bin）；核心 / UI / LLM。
//! 联动：`src/mini.rs` 的 `filetools` 模块与 `src/units/business/filetools.rs`（`#[cfg(test)]`）；同一份 api / service。

use solomni_cli::{ArgFault, CommandBook, Op, OpBook, ToolSchema, parse, usage_named};

pub fn local_book() -> Result<CommandBook, String> {
    let ft = CommandBook::from_parts(super::api::commands()?, Vec::new(), Default::default())?;
    let ver = CommandBook::from_yaml(include_str!("../versions/commands.yaml"))?;
    let mut selected = Vec::new();
    for command in ft.local_cli_commands() {
        selected.push(command.clone());
    }
    for command in ver.local_cli_commands() {
        selected.push(command.clone());
    }
    CommandBook::from_parts(selected, Vec::new(), Default::default())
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
        if command.cli.iter().zip(words).all(|(a, b)| a == b)
            && best.is_none_or(|(_, used)| command.cli.len() > used)
        {
            best = Some((idx, command.cli.len()));
        }
    }
    best
}

pub fn run_filetools(raw: &[String], book: &CommandBook) -> i32 {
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
    let reply = super::api::run(&op.id, &args, cut.json);
    print!("{}", reply.text);
    reply.code
}

fn help_for(book: &CommandBook, words: &[&str]) -> Option<String> {
    if let Some((idx, used)) = resolve(book, words)
        && used == words.len()
    {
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
