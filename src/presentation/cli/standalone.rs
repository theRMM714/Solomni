//! 目的：独立入口注册表的本体适配：把不取产品根、不装配 core 就能跑的一级词登记到 `solomni-cli` 的同一张表里。
//! 管：`work`、`module-run` 与 `version` 的 `StandaloneEntry` 适配与唯一的入口分派/帮助查询；注册顺序与自洽检查。
//! 不管：各入口自己的业务与帮助正文（`work` 在 `solomni_work::cli`，`module-run` 在 `module_run`）；产品命令目录（在 `catalog`）。
//! 联动：`main.rs` 在取根前调用 `dispatch`；`catalog.rs` 的顶层帮助、`is_known_top` 与 `help_for_words` 同读 `book()`。

use solomni_cli::{StandaloneBook, StandaloneEntry};
use std::sync::OnceLock;

fn work_help(_words: &[&str]) -> String {
    solomni_work::cli::help_text()
}

fn work_run(args: &[String]) -> i32 {
    solomni_work::cli::run(args)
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
