//! 目的：filetools 单元的对外契约——命令声明与执行入口。
//! 管：声明读入（commands.yaml）、按命令 id 执行（参数对象已由统一 schema 校验）。
//! 不管：参数词法（crates/cli）、文件操作事务（solomni-filetools）、终端排版（presentation）。
//! 联动：presentation/cli 的 catalog 与 handlers 读 commands / run；CommandBook 的命令簿由 catalog 收本单元声明。

use serde_json::Value;

/// 目的：本单元拥有的命令声明（`commands.yaml`），由组合根的命令簿唯一收取。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("filetools 的命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}

/// 目的：一条 filetools 命令的一次调用结果——终端只负责原样输出 text。
pub struct Reply {
    pub text: String,
    pub code: i32,
}

/// 目的：按命令 id 执行一条 filetools 命令；args 是统一 schema 解析并校验后的对象。
/// 约束：不读 stdin；write 必须给 content / content_file，patch 必须给 file。
pub fn run(id: &str, args: &Value, json: bool) -> Reply {
    super::service::run(id, args, json)
}
