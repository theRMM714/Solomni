//! 目的：shell 资源的入站面：参数解析、结构化事实与命令声明。
//! 管：`ShellFacts` / `parse` / `did_run` / `place_notes` / `shared_exec_note` / `truncated` 与 `commands()`。
//! 不管：执行与围栏（`sandbox` / kernel）、工具循环（`agentloop`）。
//! 联动：agentloop 的 shell 分派、转录事件与呈现层经这里取；命令声明由组合根显式收取。

pub use crate::units::business::shell::domain::shell::{
    ShellFacts, did_run, facts as shell_facts, parse as parse_shell, place_notes, shared_exec_note,
    truncated,
};

/// 目的：本单元拥有的命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("shell 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
