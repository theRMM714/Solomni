//! 目的：回报工具 `submit_report` 的回执：按声明校验参数后把 summary / changes / open 原样带出。
//! 管：`report_outcome`；声明在 `turn/commands.yaml`，由 runtime 的通用 `CommandHandler` 分派到动作面。
//! 不管：节点调度（`multi`）；工具面装配（`agentloop`）。
//! 联动：runtime 的 `CommandHandler` 把 `submit_report` 路由到这里；`turn::api` 导出本函数。

use crate::kernel::api::types::ToolOutcome;
use solomni_cli::{ToolSchema, fault_text};

/// 目的：回报工具的回执：按声明校验参数后把 summary / changes / open 原样带出（节点产出由它承载）。
pub fn report_outcome(schema: Option<&ToolSchema>, args_json: &str) -> ToolOutcome {
    use crate::kernel::api::note::Note;
    use crate::units::business::i18n::api::{Lang, render};
    use crate::units::pure::receipt::api as codes;
    let Some(schema) = schema else {
        return ToolOutcome::new(
            false,
            render(
                Lang::source(),
                &Note::info(codes::TOOLS_UNKNOWN_TOOL).arg("name", "submit_report"),
            ),
        );
    };
    let mut args: serde_json::Value = match serde_json::from_str(args_json) {
        Ok(v) => v,
        Err(e) => {
            return ToolOutcome::new(
                false,
                render(
                    Lang::source(),
                    &Note::info(codes::TOOLS_BAD_JSON).arg("error", e),
                ),
            );
        }
    };
    if let Err(fault) = schema.check_model(&args) {
        return ToolOutcome::new(false, fault_text("submit_report", schema, &fault));
    }
    schema.apply_model_defaults(&mut args);
    let get = |k: &str| {
        args.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let (s, c, o) = (get("summary"), get("changes"), get("open"));
    let line = |key: &str, value: &str| {
        render(
            Lang::source(),
            &Note::info(codes::TOOLS_REPORT_LINE)
                .arg("key", key)
                .arg("value", value),
        )
    };
    let mut out = format!("{}\n{}", line("summary", &s), line("changes", &c));
    if !o.trim().is_empty() {
        out.push('\n');
        out.push_str(&line("open", &o));
    }
    ToolOutcome::new(true, out)
}
