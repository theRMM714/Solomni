//! 目的：动作审计记录的唯一格式化——人经呈现层的动作与模型经工具调用共用同一措辞。
//! 管：`action_audit`（谁、调了什么、成没成）。
//! 不管：审计落盘与呈现（各自调用方）；工具执行本身（sandbox / agentloop）。
//! 联动：runtime 的动作分派与 agentloop 的工具循环都经 `exec_model::api` 取。

/// 目的：一次动作的审计记录（谁、调了什么、成没成）——人经呈现层的动作与模型经工具调用共用同一处格式化。
pub fn action_audit(caller: &str, action: &str, ok: bool, detail: &str) -> String {
    let tail = if ok {
        "成功".to_string()
    } else {
        format!("失败：{}", detail)
    };
    format!("[动作] {} 调 {}：{}", caller, action, tail)
}
