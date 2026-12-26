//! 目的：系统工具保留名的纯词汇——名字常量与「内置 / 执行类」的可穷举判定。
//! 管：shell / submit_report 的保留名，及 is_builtin / is_exec / names / refuse。
//! 不管：参数校验、取缺省、拼回执（在 tools）；预算与截断（在 kernel）；名单与 `各单元的 cli_commands.yaml` 的一致性由测试锁死。
//! 联动：由 `src/units/pure/tool_names/api.rs` 导出；tools 与 agentloop 经 api 向下取用，不再横向借 tools 的词汇。

use crate::kernel::api::types::ToolOutcome;

/// 目的：执行类系统工具——一次性 shell（机制在 kernel 的 ProcessRunner / guest）。
pub const SHELL: &str = "shell";

/// 目的：按需发现/查询/调用的元工具（不是 builtin 执行面；由 agentloop 的引擎认领）。
pub const TOOL_SEARCH: &str = "tool_search";
pub const TOOL_HELP: &str = "tool_help";
pub const TOOL_CALL: &str = "tool_call";

/// 目的：引擎认领的三个元工具——名字表外的“按需发现”入口。
pub fn is_meta(name: &str) -> bool {
    name == TOOL_SEARCH || name == TOOL_HELP || name == TOOL_CALL
}

/// 目的：执行席的**回报**工具：不碰文件，只把"做完了什么"承载成一次工具调用。
///    为什么是工具而不是正文 JSON：回报会驱动核心（判节点完成），属于核心操作（见 tools-and-roles.md）。
pub const REPORT: &str = "submit_report";

/// 目的：内置工具名（保留名）：回报工具。
///    模块工具不得占用这些名字：测试 `module_tools_may_not_take_builtin_names`（src/tests/modules.rs）锁死。
pub fn is_builtin(name: &str) -> bool {
    name == REPORT
}

/// 目的：这个系统工具名是不是执行类（shell）——同样按系统工具面发放与校验。
pub fn is_exec(name: &str) -> bool {
    name == SHELL
}

/// 目的：系统工具保留名清单（拼错误提示、模块工具不得占用）。
pub fn names() -> Vec<String> {
    vec![
        REPORT.to_string(),
        SHELL.to_string(),
        TOOL_SEARCH.to_string(),
        TOOL_HELP.to_string(),
        TOOL_CALL.to_string(),
    ]
}

/// 目的：越权调用：这一席没有这个工具（它的面由会话固定工具组决定）——**如实拒绝**，不执行。
pub fn refuse(name: &str) -> ToolOutcome {
    ToolOutcome::new(
        false,
        format!(
            "这一席没有工具 {}：机制段没发给它（越权调用一律不执行）。",
            name
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_names_are_the_five_literals_in_order() {
        let expected: Vec<String> = [
            "submit_report",
            "shell",
            "tool_search",
            "tool_help",
            "tool_call",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(names(), expected);
    }

    #[test]
    fn is_builtin_covers_report_only() {
        assert!(is_builtin(REPORT), "submit_report 应是内置保留名");
        for n in [SHELL, "", "module_tool", "reportx", "Submit_Report", "read"] {
            assert!(!is_builtin(n), "{n} 不应是内置保留名");
        }
    }

    #[test]
    fn is_exec_is_only_shell() {
        assert!(is_exec(SHELL));
        for n in [REPORT, "", "shellx", "patch"] {
            assert!(!is_exec(n), "{n} 不应是执行类");
        }
    }

    #[test]
    fn refuse_is_a_failure_outcome_naming_the_tool() {
        let out = refuse("ghost");
        assert!(!out.ok);
        assert!(out.output.contains("ghost"));
        assert!(out.notes.is_empty());
    }
}
