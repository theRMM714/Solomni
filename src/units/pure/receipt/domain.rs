//! 目的：用户态回执的稳定码表——工具、会话、虚拟机与呈现层共用的产品词汇，内核不认识它们。
//! 管：产品侧的稳定码常量与 `ALL`（码表顺序即目录顺序）。
//! 不管：码的含义与渲染（在 i18n）；内核机制自己的诊断码（在 kernel 的 note 契约里）。
//! 联动：i18n 的目录覆盖检查把本表与 kernel 的码表并起来判。

/// 目的：信封通道收到原生调用日志（count/finish）。
pub const AGENT_ENVELOPE_NATIVE_LOG: &str = "agent.envelope-native-log";
/// 目的：信封通道拒绝原生调用（name/finish/example）。
pub const AGENT_ENVELOPE_NATIVE_REFUSED: &str = "agent.envelope-native-refused";
/// 目的：核心修过手写信封后如实标注在回执最前（`what` = 修了什么的机制原样说明）。
pub const AGENT_ENVELOPE_REPAIRED: &str = "agent.envelope-repaired";
/// 目的：长度截断日志（finish/round/chars）。
pub const AGENT_LENGTH_TRUNCATED_LOG: &str = "agent.length-truncated-log";
/// 目的： malformed 截断注记。
pub const AGENT_MALFORMED_TRUNCATED_NOTE: &str = "agent.malformed-truncated-note";
/// 目的：原生通道拒绝信封。
pub const AGENT_NATIVE_ENVELOPE_REFUSED: &str = "agent.native-envelope-refused";
/// 目的：连续失败建议·通用。
pub const AGENT_REPEAT_ADVICE_GENERIC: &str = "agent.repeat-advice-generic";
/// 目的：连续失败建议·shell（按错误类别纠正，不误导去重复取证）。
pub const AGENT_REPEAT_ADVICE_SHELL: &str = "agent.repeat-advice-shell";
/// 目的：连续失败注记（name/streak/advice）。
pub const AGENT_REPEAT_FAILURE_NOTE: &str = "agent.repeat-failure-note";
/// 目的：用户已停止·整批未执行。
pub const AGENT_STOPPED_BATCH: &str = "agent.stopped-batch";
/// 目的：见 `LABEL_OK`。
pub const LABEL_ERROR: &str = "cli.error";
/// 目的：三档分级的中文标签（CLI 归成「成功 / 警告 / 失败」时用；界面用图标与颜色）。
pub const LABEL_OK: &str = "cli.ok";
/// 目的：见 `LABEL_OK`。
pub const LABEL_WARNING: &str = "cli.warning";
/// 目的：清理完成的逐行包装（line）。
pub const FENCE_CLEAN_DONE_LINE: &str = "fence.clean.done-line";
/// 目的：清理未完成的逐行包装（line）。
pub const FENCE_CLEAN_FAILED_LINE: &str = "fence.clean.failed-line";
/// 目的：产品根内没有台账外孤儿授权（无参）。
pub const FENCE_CLEAN_NO_ORPHAN_ACES: &str = "fence.clean.no-orphan-aces";
/// 目的：没有残留的视图盘盘符映射（无参）。
pub const FENCE_CLEAN_NO_VIEW_DRIVES: &str = "fence.clean.no-view-drives";
/// 目的：产品根内孤儿授权清扫回执（count）。
pub const FENCE_CLEAN_ORPHAN_ACES: &str = "fence.clean.orphan-aces";
/// 目的：孤儿授权清扫未完成（detail）。
pub const FENCE_CLEAN_ORPHAN_ACES_FAILED: &str = "fence.clean.orphan-aces-failed";
/// 目的：容器 profile 清扫回执（count）。
pub const FENCE_CLEAN_PROFILES: &str = "fence.clean.profiles";
/// 目的：容器 profile 清扫未完成（detail）。
pub const FENCE_CLEAN_PROFILES_FAILED: &str = "fence.clean.profiles-failed";
/// 目的：--fence-clean 的台账回收未完成（detail）。
pub const FENCE_CLEAN_RECLAIM_FAILED: &str = "fence.clean.reclaim-failed";
/// 目的：视图盘盘符映射清扫回执（count）。
pub const FENCE_CLEAN_VIEW_DRIVES: &str = "fence.clean.view-drives";
/// 目的：条目的盘上显式包授权后缀（sids）。
pub const FENCE_LEDGER_ACE_SIDS: &str = "fence.ledger.ace-sids";
/// 目的：台账清单为空（无参）。
pub const FENCE_LEDGER_EMPTY: &str = "fence.ledger.empty";
/// 目的：台账清单的授权条目（sid/path/rights/at/state）。
pub const FENCE_LEDGER_GRANT: &str = "fence.ledger.grant";
/// 目的：条目的注记后缀（note）。
pub const FENCE_LEDGER_NOTE: &str = "fence.ledger.note";
/// 目的：归属进程行·无会话（pid/start）。
pub const FENCE_LEDGER_OWNER: &str = "fence.ledger.owner";
/// 目的：归属进程行·带会话（pid/start/lease）。
pub const FENCE_LEDGER_OWNER_LEASE: &str = "fence.ledger.owner-lease";
/// 目的：条目的归属集合后缀（who）。
pub const FENCE_LEDGER_OWNERS: &str = "fence.ledger.owners";
/// 目的：台账清单的 profile 条目（path/at/state）。
pub const FENCE_LEDGER_PROFILE: &str = "fence.ledger.profile";
/// 目的：台账序列化失败（detail）。
pub const FENCE_LEDGER_SERIALIZE_FAILED: &str = "fence.ledger.serialize-failed";
/// 目的：台账清单的快照条目（path/at/state）。
pub const FENCE_LEDGER_SNAPSHOT: &str = "fence.ledger.snapshot";
/// 目的：维护输出的 [围栏] 前缀包装（line）。
pub const FENCE_MECH_LINE: &str = "fence.mech.line";
/// 目的：--fence-profile-rm 用法行（无参）。
pub const FENCE_USAGE_PROFILE_RM: &str = "fence.usage.profile-rm";
/// 目的：--fence-restore 用法行（无参）。
pub const FENCE_USAGE_RESTORE: &str = "fence.usage.restore";
/// 目的：--fence-revoke 用法行（无参）。
pub const FENCE_USAGE_REVOKE: &str = "fence.usage.revoke";
/// 目的：proc-watchdog 用法行（flag）。
pub const FENCE_USAGE_WATCHDOG: &str = "fence.usage.watchdog";
/// 目的：shell 命令太长（count/limit）。
pub const SHELL_COMMAND_TOO_LONG: &str = "shell.command-too-long";
/// 目的：本机档围栏准备的耗时（`prep` = 秒）。
pub const SHELL_PLACE_PREP: &str = "shell.place.prep";
/// 目的：shell 端口非整数（value）。
pub const SHELL_PORT_NOT_NUMBER: &str = "shell.port-not-number";
/// 目的：shell 端口越界（port）。
pub const SHELL_PORT_OUT_OF_RANGE: &str = "shell.port-out-of-range";
/// 目的：shell local_ports 过多（limit/given）。
pub const SHELL_PORTS_TOO_MANY: &str = "shell.ports-too-many";
/// 目的：共享区不承载执行位（`script` = 被拒的命令首词）。
pub const SHELL_SHARED_EXEC: &str = "shell.shared-exec";
/// 目的：参数不是合法 JSON（`error`）。
pub const TOOLS_BAD_JSON: &str = "tools.bad-json";
/// 目的：report 单行（key/value）。
pub const TOOLS_REPORT_LINE: &str = "tools.report-line";
/// 目的：转录里一条工具行的状态句（`label` = 调用视图标签，`status` = ok/fail 枚举）。
pub const TOOLS_RESULT: &str = "tools.result";
/// 目的：发给模型的工具结果消息抬头（`label` = 调用视图标签）。
pub const TOOLS_RESULT_HEADER: &str = "tools.result-header";
/// 目的：未知内置工具（`name`）。
pub const TOOLS_UNKNOWN_TOOL: &str = "tools.unknown-tool";
/// 目的：转录正文行被中断的行尾标记。
pub const TRANSCRIPT_CUT: &str = "transcript.cut";
/// 目的：转录正文行被输出长度截断的行尾标记。
pub const TRANSCRIPT_TRUNCATED: &str = "transcript.truncated";
/// 目的：虚拟机进程已退出（status）。
pub const VM_GUEST_EXITED: &str = "vm.guest-exited";
/// 目的：VM 传输护栏只保留开头（`total` / `kept`）。
pub const VM_OUTPUT_CAPPED: &str = "vm.output-capped";
/// 目的：VM 传输护栏保留开头与结尾（`total` / `head` / `tail`）。
pub const VM_OUTPUT_CAPPED_HEAD_TAIL: &str = "vm.output-capped-head-tail";
/// 目的：QGA 回包非 JSON（error）。
pub const VM_QGA_BAD_JSON: &str = "vm.qga-bad-json";
/// 目的：QGA 通道标签。
pub const VM_QGA_CHANNEL: &str = "vm.qga-channel";
/// 目的：QGA 通道断了。
pub const VM_QGA_DISCONNECTED: &str = "vm.qga-disconnected";
/// 目的：等 guest 命令超时。
pub const VM_QGA_EXEC_TIMEOUT: &str = "vm.qga-exec-timeout";
/// 目的：写 guest 围栏失败（error）。
pub const VM_QGA_FENCE_WRITE_FAILED: &str = "vm.qga-fence-write-failed";
/// 目的：QGA 没给出文件句柄。
pub const VM_QGA_NO_FILE_HANDLE: &str = "vm.qga-no-file-handle";
/// 目的：QGA 没给出进程号（reply）。
pub const VM_QGA_NO_PID: &str = "vm.qga-no-pid";
/// 目的：QGA 回包无 return。
pub const VM_QGA_NO_RETURN: &str = "vm.qga-no-return";
/// 目的：QGA 读文件回包无 return。
pub const VM_QGA_READ_NO_RETURN: &str = "vm.qga-read-no-return";
/// 目的：QGA 设读超时失败（error）。
pub const VM_QGA_READ_TIMEOUT_FAILED: &str = "vm.qga-read-timeout-failed";
/// 目的：QGA 同步不上。
pub const VM_QGA_SYNC_FAILED: &str = "vm.qga-sync-failed";
/// 目的：QGA 写文件返回 0 字节。
pub const VM_QGA_WRITE_ZERO: &str = "vm.qga-write-zero";

/// 目的：本表全部码（按码值排序）——目录覆盖检查与界面遍历用。
pub const ALL: &[&str] = &[
    AGENT_ENVELOPE_NATIVE_LOG,
    AGENT_ENVELOPE_NATIVE_REFUSED,
    AGENT_ENVELOPE_REPAIRED,
    AGENT_LENGTH_TRUNCATED_LOG,
    AGENT_MALFORMED_TRUNCATED_NOTE,
    AGENT_NATIVE_ENVELOPE_REFUSED,
    AGENT_REPEAT_ADVICE_GENERIC,
    AGENT_REPEAT_ADVICE_SHELL,
    AGENT_REPEAT_FAILURE_NOTE,
    AGENT_STOPPED_BATCH,
    LABEL_ERROR,
    LABEL_OK,
    LABEL_WARNING,
    FENCE_CLEAN_DONE_LINE,
    FENCE_CLEAN_FAILED_LINE,
    FENCE_CLEAN_NO_ORPHAN_ACES,
    FENCE_CLEAN_NO_VIEW_DRIVES,
    FENCE_CLEAN_ORPHAN_ACES,
    FENCE_CLEAN_ORPHAN_ACES_FAILED,
    FENCE_CLEAN_PROFILES,
    FENCE_CLEAN_PROFILES_FAILED,
    FENCE_CLEAN_RECLAIM_FAILED,
    FENCE_CLEAN_VIEW_DRIVES,
    FENCE_LEDGER_ACE_SIDS,
    FENCE_LEDGER_EMPTY,
    FENCE_LEDGER_GRANT,
    FENCE_LEDGER_NOTE,
    FENCE_LEDGER_OWNER,
    FENCE_LEDGER_OWNER_LEASE,
    FENCE_LEDGER_OWNERS,
    FENCE_LEDGER_PROFILE,
    FENCE_LEDGER_SERIALIZE_FAILED,
    FENCE_LEDGER_SNAPSHOT,
    FENCE_MECH_LINE,
    FENCE_USAGE_PROFILE_RM,
    FENCE_USAGE_RESTORE,
    FENCE_USAGE_REVOKE,
    FENCE_USAGE_WATCHDOG,
    SHELL_COMMAND_TOO_LONG,
    SHELL_PLACE_PREP,
    SHELL_PORT_NOT_NUMBER,
    SHELL_PORT_OUT_OF_RANGE,
    SHELL_PORTS_TOO_MANY,
    SHELL_SHARED_EXEC,
    TOOLS_BAD_JSON,
    TOOLS_REPORT_LINE,
    TOOLS_RESULT,
    TOOLS_RESULT_HEADER,
    TOOLS_UNKNOWN_TOOL,
    TRANSCRIPT_CUT,
    TRANSCRIPT_TRUNCATED,
    VM_GUEST_EXITED,
    VM_OUTPUT_CAPPED,
    VM_OUTPUT_CAPPED_HEAD_TAIL,
    VM_QGA_BAD_JSON,
    VM_QGA_CHANNEL,
    VM_QGA_DISCONNECTED,
    VM_QGA_EXEC_TIMEOUT,
    VM_QGA_FENCE_WRITE_FAILED,
    VM_QGA_NO_FILE_HANDLE,
    VM_QGA_NO_PID,
    VM_QGA_NO_RETURN,
    VM_QGA_READ_NO_RETURN,
    VM_QGA_READ_TIMEOUT_FAILED,
    VM_QGA_SYNC_FAILED,
    VM_QGA_WRITE_ZERO,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：码表不重复、非空、按码值有序。
    #[test]
    fn all_is_sorted_and_unique() {
        assert!(!ALL.is_empty());
        assert!(
            ALL.windows(2).all(|pair| pair[0] <= pair[1]),
            "码表要按码值有序"
        );
        let mut values: Vec<&str> = ALL.to_vec();
        values.sort();
        values.dedup();
        assert_eq!(values.len(), ALL.len(), "码表不能重复");
    }
}
