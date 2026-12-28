//! 目的：solomni-mini——按 commands 声明编出的本机 CLI，用于沙箱与虚拟机 guest。
//! 管：bin 入口分发与 work 端点转发；filetools 本地命令参数解析与执行在共享 `mini` 模块。
//! 不管：核心 / UI / LLM / 会话；也不复制第二套命令声明——本地集由 `CommandBook::local_cli_commands` 选出。
//! 联动：presentation 的 `filetools` 根前 CLI / `CommandBook` 与命令声明；vm 的 guest helper 以 `--filetools-tool-stdin` 调本入口。

pub use solomni_kernel::kernel;

#[path = "../mini.rs"]
mod mini;

use mini::filetools;
use mini::filetools::local_cli::{local_book, run_filetools};

use solomni_cli::CommandBook;
use std::io::Read;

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
