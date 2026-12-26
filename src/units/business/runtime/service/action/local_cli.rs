//! 目的：产品本地 CLI 命令（filetools、独立 work CLI）的 CommandOps 适配：同一份 commands 声明，User 可执行、Role 拒。
//! 管：filetools_* 与 work_cli_* 的调用者守卫、调单元 api、回执形状。
//! 不管：参数校验/审计（action.rs 的 CommandOps::execute）、命令声明（各单元 commands.yaml）。
//! 联动：filetools 单元 api::run；versions api::work_cli_execute；runtime action execute_action。

use crate::units::business::runtime::api::{Caller, CommandResult};

/// 目的：按 id 前缀认领本地 CLI 命令；认到才有回执。
pub(super) fn try_run(
    id: &str,
    caller: &Caller,
    args: &serde_json::Value,
) -> Option<Result<CommandResult, String>> {
    if id.starts_with("filetools_") {
        if matches!(caller, Caller::Role { .. }) {
            return Some(Err(
                "filetools 是 shell 本地命令：请经 shell 的 `solomni filetools …` 执行".to_string(),
            ));
        }
        let reply = crate::units::business::filetools::api::run(id, args, false);
        if reply.code != 0 {
            return Some(Err(reply.text));
        }
        return Some(Ok(CommandResult::Done(serde_json::json!({
            "ok": true,
            "output": reply.text,
        }))));
    }
    if id.starts_with("work_cli_") {
        if matches!(caller, Caller::Role { .. }) {
            return Some(Err(
                "work_cli 是独立 work CLI：agent 只能经 shell / 受控端点，不经 CommandOps"
                    .to_string(),
            ));
        }
        let Some(outcome) =
            crate::units::business::versions::api::work_cli_execute(id, args, false)
        else {
            return Some(Err(format!("未知 work CLI 命令：{id}")));
        };
        if outcome.code != 0 {
            return Some(Err(outcome.stderr.trim_end().to_string()));
        }
        return Some(Ok(CommandResult::Done(serde_json::json!({
            "ok": true,
            "output": outcome.stdout,
        }))));
    }
    None
}
