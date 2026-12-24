//! 目的：系统工具保留名的纯词汇——十个名字常量与「内置 / 执行类 / 自由格式」的可穷举判定。
//! 管：read / write / edit / patch / delete / list / grep / shell / submit_report / work_clone 的保留名，及 is_builtin / is_exec / is_freeform / names / refuse。
//! 不管：参数校验、取缺省、拼回执、观察账本（在 tools）；预算与截断（在 kernel）；名单与 `各单元的 cli_commands.yaml` 的一致性由测试锁死。
//! 联动：由 `src/units/pure/tool_names/api.rs` 导出；tools 与 agentloop 经 api 向下取用，不再横向借 tools 的词汇。

use crate::kernel::api::types::ToolOutcome;

pub const READ: &str = "read";
pub const WRITE: &str = "write";
pub const EDIT: &str = "edit";
pub const PATCH: &str = "patch";
pub const DELETE: &str = "delete";
pub const LIST: &str = "list";
pub const GREP: &str = "grep";
/// 目的：执行类系统工具——一次性 shell（机制在 kernel 的 ProcessRunner / guest，不在 SysIo）。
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

/// 目的：把共享区工作树忠实拷进私有沙箱（`.clone/<label>`）供 shell 就地跑测试；宿主侧批量 IO，不产生提交 / 基线 / refs。
///    为什么内置：与 read / write 同一信任边界（产品进程读共享、写沙箱），不经容器围栏；`clean` 动作永久删副本、不进 GC。
pub const WORK_CLONE: &str = "work_clone";

/// 目的：内置工具名（保留名）。
///    模块工具不得占用这些名字：测试 `module_tools_may_not_take_builtin_names`（src/tests/modules.rs）锁死。
pub fn is_builtin(name: &str) -> bool {
    name == READ
        || name == WRITE
        || name == EDIT
        || name == PATCH
        || name == DELETE
        || name == LIST
        || name == GREP
        || name == REPORT
        || name == WORK_CLONE
}

/// 目的：这个系统工具名是不是执行类（shell）——不是 SysIo 内置文件工具，但同样按系统工具面发放与校验。
pub fn is_exec(name: &str) -> bool {
    name == SHELL
}

/// 目的：系统工具保留名清单（拼错误提示、模块工具不得占用）。
pub fn names() -> Vec<String> {
    vec![
        READ.to_string(),
        WRITE.to_string(),
        EDIT.to_string(),
        PATCH.to_string(),
        DELETE.to_string(),
        LIST.to_string(),
        GREP.to_string(),
        REPORT.to_string(),
        WORK_CLONE.to_string(),
        SHELL.to_string(),
        TOOL_SEARCH.to_string(),
        TOOL_HELP.to_string(),
        TOOL_CALL.to_string(),
    ]
}

/// 目的：自由格式工具：输入不是普通 JSON 参数，而是**一大段原样文本**。
///    原生通道把它放在 `body` 参数里（JSON 字符串，换行写 \n；写漏由核心兜底修补）；
///    信封通道放在信封之后的正文里（那段不转义）。
///    存在的理由：块语法本身不必逐行转义，这是真实会话里反复出事的点。
pub fn is_freeform(name: &str) -> bool {
    name == PATCH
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
    fn reserved_names_are_the_ten_literals_in_order() {
        let expected: Vec<String> = [
            "read",
            "write",
            "edit",
            "patch",
            "delete",
            "list",
            "grep",
            "submit_report",
            "work_clone",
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
    fn is_builtin_covers_file_report_and_clone_names() {
        for n in [
            READ, WRITE, EDIT, PATCH, DELETE, LIST, GREP, REPORT, WORK_CLONE,
        ] {
            assert!(is_builtin(n), "{n} 应是内置保留名");
        }
        for n in [SHELL, "", "module_tool", "readx", "Submit_Report"] {
            assert!(!is_builtin(n), "{n} 不应是内置保留名");
        }
    }

    #[test]
    fn is_exec_is_only_shell() {
        assert!(is_exec(SHELL));
        for n in [
            READ, WRITE, EDIT, PATCH, DELETE, LIST, GREP, REPORT, WORK_CLONE, "", "shellx",
        ] {
            assert!(!is_exec(n), "{n} 不应是执行类");
        }
    }

    #[test]
    fn is_freeform_is_only_patch() {
        assert!(is_freeform(PATCH));
        for n in [
            READ, WRITE, EDIT, DELETE, LIST, GREP, REPORT, WORK_CLONE, SHELL, "",
        ] {
            assert!(!is_freeform(n), "{n} 不应是自由格式");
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
