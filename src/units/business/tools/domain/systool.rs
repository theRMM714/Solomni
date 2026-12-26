//! 目的：工具单元共用的纯规则——参数不符回执与工具说明块素材。
//! 管：`arg_fault_text`（按声明拼参数错误回执）、`ToolNotes`（模块工具与参数说明素材）。
//! 不管：哪些工具可调（在 `tool_names` 与装配机）；外部进程执行与围栏（在 kernel）。
//! 联动：由 `service/shell` 与 `agentloop` 的装配调用；路径一律按本席工作环境写法。

use crate::units::business::prompt::api::Prompt;
use crate::units::business::tools::api::{ArgFault, ToolSchema};

/// 目的：一次工具执行结果的形状：**归 kernel 共享**——模块与核心自有工具同一形状（R6）。
pub use crate::kernel::api::types::ToolOutcome;

/// 目的：工具说明块的**素材**（装配期算一次，随回合注入）：模块工具清单、模块工具参数。
///    为什么在这里算：它们只与这个 agent 的沙箱与模块有关、与回合无关；而回合执行路径上拿不到提示词册。
#[derive(Debug, Clone, Default)]
pub struct ToolNotes {
    pub module_tools: String,
    /// 目的：模块工具与**已就绪服务操作的参数合并成一段**；标题只出现一次（服务行由装配方传入）。
    pub module_tool_params: String,
}

pub fn tool_notes(
    prompt: &dyn Prompt,
    modules: &[crate::units::business::catalog::modules::api::Module],
    service_param_sections: &[String],
) -> ToolNotes {
    ToolNotes {
        module_tools: crate::units::business::tools::domain::module_tools::module_tools(modules),
        module_tool_params: crate::units::business::tools::domain::module_tools::module_tool_params(
            prompt,
            modules,
            service_param_sections,
        ),
    }
}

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
        return ToolOutcome::new(false, arg_fault_text("submit_report", schema, &fault));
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

/// 目的：参数不符的回执：说清是哪一条不合（由声明判定），再把工具签名原样发回去。
pub fn arg_fault_text(name: &str, schema: &ToolSchema, fault: &ArgFault) -> String {
    let why = match fault {
        ArgFault::NotObject => "args 必须是一个参数对象".to_string(),
        ArgFault::Missing(n) => format!("缺少必填参数 {}", n),
        ArgFault::WrongType { name, want } => format!("参数 {} 需要 {}", name, want),
        ArgFault::Empty(n) => format!("参数 {} 不能是空字符串", n),
        ArgFault::TooSmall { name, min } => format!("参数 {} 不能小于 {}", name, min),
        ArgFault::TooBig { name, max } => format!("参数 {} 不能大于 {}", name, max),
        ArgFault::Unknown(n) => format!("没有参数 {}", n),
        ArgFault::NotInValues { name, values } => {
            format!("参数 {} 只能是 {}", name, values.join(" / "))
        }
        ArgFault::UnknownFlag(f) => format!("没有旗语 {}", f),
        ArgFault::FlagNeedsValue(f) => format!("旗语 {} 缺值", f),
        ArgFault::Duplicate(n) => format!("参数 {} 给重了", n),
        ArgFault::ExtraOperand(n) => format!("多了声明没接收的参数 {}", n),
    };
    let signature = format!("{}\n{}", name, schema.render_for_prompt());
    format!("{}。{}", why, signature)
}
