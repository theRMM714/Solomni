//! 目的：独立入口注册表的本体适配：把不取产品根、不装配 core 就能跑的一级词登记到 `solomni-cli` 的同一张表里。
//! 管：`work`、`filetools`、`module-run` 与 `version` 的 `StandaloneEntry` 适配与唯一的入口分派/帮助查询；注册顺序与自洽检查。
//! 不管：各入口自己的业务与帮助正文（`work` 在 `solomni_work::cli`，`filetools` 在 `solomni_filetools`，`module-run` 在 `module_run`）；产品命令目录（在 `catalog`）。
//! 联动：`main.rs` 在取根前调用 `dispatch`；`catalog.rs` 的顶层帮助、`is_known_top` 与 `help_for_words` 同读 `book()`。

use solomni_cli::{StandaloneBook, StandaloneEntry};
use std::sync::OnceLock;

fn work_help(_words: &[&str]) -> String {
    solomni_work::cli::help_text()
}

fn work_run(args: &[String]) -> i32 {
    solomni_work::cli::run(args)
}

fn filetools_help(words: &[&str]) -> String {
    solomni_filetools::help(words)
}

fn filetools_run(args: &[String]) -> i32 {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    solomni_filetools::run(args, &mut input, &mut output)
}

const HELP_DETAIL: &str = "solomni help [topic…] [--all]\n  命令手册与旗语规范\n\n  参数：\n  --all                 连内部协议旗语一起列出（启动命令本来就在手册里）\n  --topic <string>      要看的那条命令 / 模块 / 工具（省略 = 全部；help <模块> <工具> 看工具参数）（吃光剩余位置参数）\n  退出码：0 成功；1 执行失败；2 用法或确认门槛不对\n";

/// 目的：`help` 这一条自己的详情（`--help help` / `help --help` 与 TUI 的同名路径）。
pub(crate) fn help_detail_text() -> &'static str {
    HELP_DETAIL
}

/// 目的：help 词表里去掉全局旗语之后的唯一事实：`--all` 与 topic 词。
pub(crate) struct HelpWords {
    pub all: bool,
    pub topic: Vec<String>,
}

/// 目的：解析 help 自己的 `--all` / `--no-all` 与 topic；不碰产品目录、不触产品根。
pub(crate) fn help_words(args: &[String]) -> Result<HelpWords, String> {
    let mut all = false;
    let mut topic = Vec::new();
    let mut literal = false;
    for word in args {
        if !literal {
            match word.as_str() {
                "--" => {
                    literal = true;
                    continue;
                }
                "--all" => {
                    all = true;
                    continue;
                }
                "--no-all" => {
                    all = false;
                    continue;
                }
                "--json" => continue,
                other if other.starts_with('-') && other != "-" => {
                    return Err(format!("help 不认这个旗语：{}", other));
                }
                _ => {}
            }
        }
        topic.push(word.clone());
    }
    Ok(HelpWords { all, topic })
}

fn help_help(_words: &[&str]) -> String {
    HELP_DETAIL.to_string()
}

fn help_run(args: &[String]) -> i32 {
    let mut help = false;
    let mut version = false;
    let mut rest: Vec<String> = Vec::new();
    let mut literal = false;
    for word in args {
        if !literal {
            match word.as_str() {
                "--" => {
                    literal = true;
                    rest.push(word.clone());
                    continue;
                }
                "--help" | "-h" => {
                    help = true;
                    continue;
                }
                "--version" | "-v" => {
                    version = true;
                    continue;
                }
                "--json" => continue,
                _ => {}
            }
        }
        rest.push(word.clone());
    }
    if help {
        print!("{}", HELP_DETAIL);
        return 0;
    }
    if version {
        eprintln!(
            "[提示] 版本只有两层：solomni --version（产品）与 <模块> --version（模块）；help 没有自己的版本"
        );
        return 2;
    }
    let parsed = match help_words(&rest) {
        Ok(parsed) => parsed,
        Err(msg) => {
            eprintln!("[用法] {}", msg);
            return 2;
        }
    };
    if parsed.topic.is_empty() {
        print!("{}", super::catalog::help_text(parsed.all));
        return 0;
    }
    let words: Vec<&str> = parsed.topic.iter().map(String::as_str).collect();
    match super::catalog::help_for_words(&words, parsed.all) {
        Ok(text) => {
            print!("{}", text);
            0
        }
        Err(msg) => {
            eprintln!("[提示] {}", msg);
            2
        }
    }
}

fn version_help(_words: &[&str]) -> String {
    "solomni version\n  版本与构建档位\n\n  参数：无\n  退出码：0 成功；1 执行失败；2 用法或确认门槛不对\n".to_string()
}

fn version_run(_args: &[String]) -> i32 {
    println!("{}", super::catalog::version_text());
    0
}

fn module_run_help(words: &[&str]) -> String {
    super::module_run::help(words)
}

fn module_run_run(args: &[String]) -> i32 {
    super::module_run::run(args)
}

fn entries() -> Vec<StandaloneEntry> {
    vec![
        StandaloneEntry {
            word: "work",
            brief: "独立版本控制：work 一级资源（不启动产品）",
            help: work_help,
            run: work_run,
        },
        StandaloneEntry {
            word: "filetools",
            brief: "文件工具：read / list / grep / diff / write / edit / patch / delete / move（版本令牌）",
            help: filetools_help,
            run: filetools_run,
        },
        StandaloneEntry {
            word: "module-run",
            brief: "模块直跑器：不启动产品，直跑 module.yaml 的工具",
            help: module_run_help,
            run: module_run_run,
        },
        StandaloneEntry {
            word: "version",
            brief: "版本与构建档位（不启动产品）",
            help: version_help,
            run: version_run,
        },
        StandaloneEntry {
            word: "help",
            brief: "命令手册与旗语规范（不启动产品）",
            help: help_help,
            run: help_run,
        },
    ]
}

/// 目的：唯一一份独立入口注册表；装配期自洽检查（重词/空词）当场硬失败。
pub(crate) fn book() -> &'static StandaloneBook {
    static BOOK: OnceLock<StandaloneBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        let book = StandaloneBook::new(entries());
        let problems = book.problems();
        assert!(
            problems.is_empty(),
            "独立入口注册表不自洽：{}",
            problems.join("；")
        );
        book
    })
}

/// 目的：按一级词找独立入口（顶层帮助/建议与分派共用这一处）。
pub(crate) fn find(word: &str) -> Option<&'static StandaloneEntry> {
    book().find(word)
}

/// 目的：取根之前的第一道分派：只有在**第一个参数**就是已注册的一级词时才接住，其余返回 None 交给产品入口。
pub(crate) fn dispatch(raw: &[String]) -> Option<i32> {
    let word = raw.first()?;
    let entry = book().find(word)?;
    Some(entry.run_words(&raw[1..]))
}
