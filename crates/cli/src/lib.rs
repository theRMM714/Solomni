//! 目的：Solomni 的业务无关 CLI 内核——不依赖任何业务单元的命令注册表。
//! 管：`StandaloneEntry` / `StandaloneBook`（不取产品根、不装配 core 就能分派的一级入口）、命令声明与参数契约，
//!   以及 `HandlerRegistry<C, A>` 的 handler 契约（按规范命令 id 查表、结果 `Outcome` 给前端）。
//! 不管：业务语义、产品根、设置、`Faces`、LLM、会话与服务；入口的行为由注册它的业务适配器给出。
//! 联动：组合根把独立入口登记进一个 `StandaloneBook`；顶层帮助、入口分派与后续命令目录都读同一份注册表。

pub mod commands;
pub mod handler;
pub mod op;
pub mod params;
pub mod schema;

pub use commands::{Boundary, Command, CommandBook, InternalFlag, Phase, Runtime};
pub use handler::{HandlerRegistry, Outcome};
pub use op::{
    Executor, Op, OpBook, complete, parse, required_param_labels, required_usage_named, usage,
    usage_named,
};
pub use params::{Param, ParamType};
pub use schema::{ArgFault, ToolBook, ToolSchema, fault_text, json_schema_lines};

/// 目的：一个独立入口的四件事：一级词、一句话说明、自己的帮助与自己的分派。
/// 约束：`help` 与 `run` 都只拿这条入口自己的词（不含一级词）与参数；它们不得依赖产品总装。
#[derive(Debug, Clone, Copy)]
pub struct StandaloneEntry {
    /// 目的：一级词（例如 `work`）。
    pub word: &'static str,
    /// 目的：顶层帮助里的一行说明。
    pub brief: &'static str,
    /// 目的：自己的子命令/参数帮助；参数是不含一级词的剩余词。
    pub help: fn(&[&str]) -> String,
    /// 目的：接住一级词之后的整段 argv，返回进程退出码。
    pub run: fn(&[String]) -> i32,
}

impl StandaloneEntry {
    /// 目的：取这条入口在给定词表下的帮助文本。
    pub fn help_text(&self, words: &[&str]) -> String {
        (self.help)(words)
    }

    /// 目的：按这条入口分派已去掉一级词的参数。
    pub fn run_words(&self, args: &[String]) -> i32 {
        (self.run)(args)
    }
}

/// 目的：独立入口的固定注册表——启动时由组合根一次构建，之后只读。
/// 约束：同一个词只能注册一次；一级词不得为空或含空白。
#[derive(Debug, Clone, Default)]
pub struct StandaloneBook {
    entries: Vec<StandaloneEntry>,
}

impl StandaloneBook {
    /// 目的：建立一份注册表；自洽问题由 `problems` 暴露，装配期硬失败由调用方判。
    pub fn new(entries: Vec<StandaloneEntry>) -> StandaloneBook {
        StandaloneBook { entries }
    }

    /// 目的：全部入口（按登记顺序）。
    pub fn entries(&self) -> &[StandaloneEntry] {
        &self.entries
    }

    /// 目的：按一级词找入口；找不到就是产品命令或未知词。
    pub fn find(&self, word: &str) -> Option<&StandaloneEntry> {
        self.entries.iter().find(|entry| entry.word == word)
    }

    /// 目的：注册表自洽检查（空 = 正常）：一级词不能空、不能含空白、不能重复。
    pub fn problems(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for entry in &self.entries {
            if entry.word.trim().is_empty() {
                out.push("独立入口没有一级词".to_string());
                continue;
            }
            if entry.word.chars().any(char::is_whitespace) {
                out.push(format!("独立入口的一级词 {} 含空白", entry.word));
            }
            if seen.contains(&entry.word) {
                out.push(format!("独立入口的一级词 {} 重复注册", entry.word));
            } else {
                seen.push(entry.word);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(word: &'static str) -> StandaloneEntry {
        StandaloneEntry {
            word,
            brief: "一句话",
            help: |_| "帮助".to_string(),
            run: |_| 7,
        }
    }

    #[test]
    fn registry_finds_registered_word_and_runs_its_handler() {
        let book = StandaloneBook::new(vec![entry("first"), entry("second")]);
        assert!(book.problems().is_empty());
        let found = book.find("second").expect("已注册的入口");
        assert_eq!(found.brief, "一句话");
        assert_eq!(found.help_text(&[]), "帮助");
        assert_eq!(found.run_words(&[]), 7);
        assert!(book.find("unknown").is_none());
    }

    #[test]
    fn registry_rejects_duplicate_or_malformed_words() {
        let book = StandaloneBook::new(vec![
            entry("same"),
            entry("same"),
            entry(" "),
            entry("two words"),
        ]);
        let problems = book.problems().join("；");
        assert!(problems.contains("same"), "{problems}");
        assert!(problems.contains("没有一级词"), "{problems}");
        assert!(problems.contains("含空白"), "{problems}");
    }
}
