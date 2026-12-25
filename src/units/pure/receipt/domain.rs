//! 目的：用户态回执的稳定码表——工具、会话、虚拟机与呈现层共用的产品词汇，内核不认识它们。
//! 管：产品侧的稳定码常量与 `ALL`（码表顺序即目录顺序）。
//! 不管：码的含义与渲染（在 i18n）；内核机制自己的诊断码（在 kernel 的 note 契约里）。
//! 联动：i18n 的目录覆盖检查把本表与 kernel 的码表并起来判。

/// 目的：核心操作参数非 JSON（tool/error/args）。
pub const AGENT_CORE_OP_BAD_JSON: &str = "agent.core-op-bad-json";
/// 目的：没有调用入口工具（tool/raw）。
pub const AGENT_CORE_OP_NO_CALL: &str = "agent.core-op-no-call";
/// 目的：核心操作入口工具不在清单（tool）。
pub const AGENT_CORE_OP_UNKNOWN_TOOL: &str = "agent.core-op-unknown-tool";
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
/// 目的：连续失败建议·patch。
pub const AGENT_REPEAT_ADVICE_PATCH: &str = "agent.repeat-advice-patch";
/// 目的：连续失败建议·shell（按错误类别纠正，不误导去重复取证）。
pub const AGENT_REPEAT_ADVICE_SHELL: &str = "agent.repeat-advice-shell";
/// 目的：连续失败注记（name/streak/advice）。
pub const AGENT_REPEAT_FAILURE_NOTE: &str = "agent.repeat-failure-note";
/// 目的：已停止。
pub const AGENT_STOPPED: &str = "agent.stopped";
/// 目的：用户已停止·整批未执行。
pub const AGENT_STOPPED_BATCH: &str = "agent.stopped-batch";
/// 目的：见 `LABEL_OK`。
pub const LABEL_ERROR: &str = "cli.error";
/// 目的：三档分级的中文标签（CLI 归成「成功 / 警告 / 失败」时用；界面用图标与颜色）。
pub const LABEL_OK: &str = "cli.ok";
/// 目的：见 `LABEL_OK`。
pub const LABEL_WARNING: &str = "cli.warning";
/// 目的：协作发言缺信封、按发言收录的行尾标记。
pub const COLLAB_ENVELOPE_MISSING: &str = "collab.envelope-missing";
/// 目的：讨论成员本轮未回应（id）。
pub const COLLAB_MEMBER_UNANSWERED: &str = "collab.member-unanswered";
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
/// 目的：grep 预算截断。
pub const GREP_CUT_BUDGET: &str = "grep.cut-budget";
/// 目的：grep 文件数截断（walked/limit）。
pub const GREP_CUT_FILES: &str = "grep.cut-files";
/// 目的：grep max 截断（max）。
pub const GREP_CUT_MAX: &str = "grep.cut-max";
/// 目的：grep 单文件命中截断（limit）。
pub const GREP_CUT_PER_FILE: &str = "grep.cut-per-file";
/// 目的：grep 命中文件抬头（`display` / `hits`）。
pub const GREP_FILE_HEADER: &str = "grep.file-header";
/// 目的：glob 不合法（`glob` / `error`）。
pub const GREP_GLOB_INVALID: &str = "grep.glob-invalid";
/// 目的：glob 不合法（`error`）。
pub const GREP_GLOB_INVALID_SIMPLE: &str = "grep.glob-invalid-simple";
/// 目的：grep glob 注记（globs）。
pub const GREP_GLOB_NOTE: &str = "grep.glob-note";
/// 目的：grep 匹配抬头（spec/pattern/mode/glob）。
pub const GREP_HEADER: &str = "grep.header";
/// 目的：grep 排除注记。
pub const GREP_IGNORE_NOTE: &str = "grep.ignore-note";
/// 目的：grep 长行注记（count）。
pub const GREP_LONG_LINES: &str = "grep.long-lines";
/// 目的：grep 编码注记。
pub const GREP_LOSSY_NOTE: &str = "grep.lossy-note";
/// 目的：grep 缺少 pattern。
pub const GREP_MISSING_PATTERN: &str = "grep.missing-pattern";
/// 目的：grep 匹配模式（mode/fold）。
pub const GREP_MODE: &str = "grep.mode";
/// 目的：grep 没有命中行。
pub const GREP_NO_HITS: &str = "grep.no-hits";
/// 目的：grep 关闭忽略注记。
pub const GREP_NO_IGNORE_NOTE: &str = "grep.no-ignore-note";
/// 目的：grep 非法正则（error）。
pub const GREP_PATTERN_INVALID: &str = "grep.pattern-invalid";
/// 目的：扫描失败（`display` / `error`）。
pub const GREP_SCAN_FAILED: &str = "grep.scan-failed";
/// 目的：grep 命中统计（hits/files/scanned/binary/denied）。
pub const GREP_STATS: &str = "grep.stats";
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
/// 目的：清理 clone 副本失败（`dir` / `label` / `error`）。
pub const TOOLS_CLEANUP_FAILED: &str = "tools.cleanup-failed";
/// 目的：clone 副本不存在无需清理（`dir` / `label`）。
pub const TOOLS_CLONE_ABSENT: &str = "tools.clone-absent";
/// 目的：clone label 不是单层目录名。
pub const TOOLS_CLONE_BAD_LABEL: &str = "tools.clone-bad-label";
/// 目的：已清理 clone 副本（`dir` / `label`）。
pub const TOOLS_CLONE_CLEANED: &str = "tools.clone-cleaned";
/// 目的：clone 复制中断（rel/error）。
pub const TOOLS_CLONE_COPY_INTERRUPTED: &str = "tools.clone-copy-interrupted";
/// 目的：clone label 非法（`error`）。
pub const TOOLS_CLONE_LABEL_INVALID: &str = "tools.clone-label-invalid";
/// 目的：clone 磁盘余量不足（estimate/free/total/percent）。
pub const TOOLS_CLONE_LOW_DISK: &str = "tools.clone-low-disk";
/// 目的：未命中 paths 的后缀（`missing`）。
pub const TOOLS_CLONE_MISSING_PATHS: &str = "tools.clone-missing-paths";
/// 目的：清理旧副本失败（`dir` / `label` / `error`）。
pub const TOOLS_CLONE_OLD_CLEANUP_FAILED: &str = "tools.clone-old-cleanup-failed";
/// 目的：clone paths 非数组。
pub const TOOLS_CLONE_PATHS_NOT_ARRAY: &str = "tools.clone-paths-not-array";
/// 目的：跳过无读权限文件的后缀（`skipped`）。
pub const TOOLS_CLONE_SKIPPED: &str = "tools.clone-skipped";
/// 目的：clone 测试入口注记（dir/label）。
pub const TOOLS_CLONE_TEST_ENTRY: &str = "tools.clone-test-entry";
/// 目的：未知 work_clone 动作（`other`）。
pub const TOOLS_CLONE_UNKNOWN_ACTION: &str = "tools.clone-unknown-action";
/// 目的：已克隆到沙箱（`dir` / `label` / `copied` / `bytes` / `method`）。
pub const TOOLS_CLONED: &str = "tools.cloned";
/// 目的：目标是目录、需 recursive（`spec`）。
pub const TOOLS_DELETE_DIR: &str = "tools.delete-dir";
/// 目的：delete 中断（spec/error）。
pub const TOOLS_DELETE_INTERRUPTED: &str = "tools.delete-interrupted";
pub const TOOLS_DELETE_MODULE: &str = "tools.delete-module";
/// 目的：delete 拒绝（`spec` / `why` 机制原样）。
pub const TOOLS_DELETE_REFUSED: &str = "tools.delete-refused";
/// 目的：delete 单行（spec/kind）。
pub const TOOLS_DELETE_ROW: &str = "tools.delete-row";
pub const TOOLS_DELETE_SHARED_REDIRECT: &str = "tools.delete-shared-redirect";
/// 目的：delete 回执抬头。
pub const TOOLS_DELETED_HEADER: &str = "tools.deleted-header";
/// 目的：edit 拒绝·超读取上限（spec）。
pub const TOOLS_EDIT_CUT_REFUSED: &str = "tools.edit-cut-refused";
/// 目的：edit 回执（spec/count/total）。
pub const TOOLS_EDIT_DONE: &str = "tools.edit-done";
/// 目的：edit 拒绝·非法 UTF-8（spec）。
pub const TOOLS_EDIT_LOSSY_REFUSED: &str = "tools.edit-lossy-refused";
/// 目的：edit 命中多处（count/lines）。
pub const TOOLS_EDIT_MANY_HITS: &str = "tools.edit-many-hits";
/// 目的：edit 没找到 old_string（total）。
pub const TOOLS_EDIT_NOT_FOUND: &str = "tools.edit-not-found";
/// 目的：edit 拒绝·新旧相同。
pub const TOOLS_EDIT_SAME_STRINGS: &str = "tools.edit-same-strings";
/// 目的：edit 成功摘要行（`spec` / `count`）。
pub const TOOLS_EDIT_SUMMARY: &str = "tools.edit-summary";
/// 目的：edit 目标行只差空白（`line` / `actual`）。
pub const TOOLS_EDIT_WS_DIFF: &str = "tools.edit-ws-diff";
/// 目的：list 空目录回执。
pub const TOOLS_LIST_EMPTY: &str = "tools.list-empty";
/// 目的：list 结果抬头（`spec` / `count`）。
pub const TOOLS_LIST_HEADER: &str = "tools.list-header";
/// 目的：list 单行（name/suffix/bytes）。
pub const TOOLS_LIST_ROW: &str = "tools.list-row";
/// 目的：缺少必填参数 path。
pub const TOOLS_MISSING_PATH: &str = "tools.missing-path";
/// 目的：缺少必填参数 paths。
pub const TOOLS_MISSING_PATHS: &str = "tools.missing-paths";
/// 目的：patch 新建行（spec/chars）。
pub const TOOLS_PATCH_ADD_ROW: &str = "tools.patch-add-row";
/// 目的：patch 回执抬头（blocks/files）。
pub const TOOLS_PATCH_DONE_HEADER: &str = "tools.patch-done-header";
/// 目的：patch 某处改动不成立（block/edit/why/spec）。
pub const TOOLS_PATCH_EDIT_FAILED: &str = "tools.patch-edit-failed";
/// 目的：patch 空正文拒绝。
pub const TOOLS_PATCH_EMPTY: &str = "tools.patch-empty";
/// 目的：patch 整份覆盖行（spec/chars）。
pub const TOOLS_PATCH_OVERWRITE_ROW: &str = "tools.patch-overwrite-row";
/// 目的：patch 写盘事务失败（error）。
pub const TOOLS_PATCH_TRANSACT_FAILED: &str = "tools.patch-transact-failed";
/// 目的：patch Update 目标不存在（spec）。
pub const TOOLS_PATCH_UPDATE_MISSING: &str = "tools.patch-update-missing";
/// 目的：paths 为空。
pub const TOOLS_PATHS_EMPTY: &str = "tools.paths-empty";
/// 目的：paths 项不是路径字符串。
pub const TOOLS_PATHS_NOT_STRING: &str = "tools.paths-not-string";
/// 目的：已到文件末尾（`total`）。
pub const TOOLS_READ_AT_END: &str = "tools.read-at-end";
/// 目的：写前读失败但文件确实存在（`spec` / `error`）。
pub const TOOLS_READ_FAILED_EXISTS: &str = "tools.read-failed-exists";
/// 目的：写前读失败且无法确认存在（`spec` / `error` / `fallback`）。
pub const TOOLS_READ_FAILED_UNKNOWN: &str = "tools.read-failed-unknown";
/// 目的：read 结果抬头（`spec` / `bytes`）。
pub const TOOLS_READ_HEADER: &str = "tools.read-header";
/// 目的：read 目标是目录（spec）。
pub const TOOLS_READ_IS_DIR: &str = "tools.read-is-dir";
/// 目的：单行超本次预算被截断的行尾标记。
pub const TOOLS_READ_LINE_CAPPED: &str = "tools.read-line-capped";
/// 目的：read 单行截断注记（limit）。
pub const TOOLS_READ_LINE_CUT: &str = "tools.read-line-cut";
/// 目的：read 编码注记。
pub const TOOLS_READ_LOSSY_NOTE: &str = "tools.read-lossy-note";
/// 目的：read 继续读注记（from/to/total/offset）。
pub const TOOLS_READ_MORE: &str = "tools.read-more";
/// 目的：read 继续读注记·到上限（from/to/total/offset）。
pub const TOOLS_READ_MORE_WINDOW: &str = "tools.read-more-window";
/// 目的：read offset 越界。
pub const TOOLS_READ_NOTHING: &str = "tools.read-nothing";
/// 目的：offset 超出末行（`total`）。
pub const TOOLS_READ_PAST_END: &str = "tools.read-past-end";
/// 目的：只读了部分行（`from` / `to` / `total`）。
pub const TOOLS_READ_RANGE: &str = "tools.read-range";
/// 目的：read 单行截断原因。
pub const TOOLS_READ_WHY_LINE_CUT: &str = "tools.read-why-line-cut";
/// 目的：read 非法 UTF-8 原因。
pub const TOOLS_READ_WHY_LOSSY: &str = "tools.read-why-lossy";
/// 目的：read 窗口原因（from/to/total）。
pub const TOOLS_READ_WHY_WINDOW: &str = "tools.read-why-window";
/// 目的：找不到工作树相对路径（`spec`）。
pub const TOOLS_REL_NOT_FOUND: &str = "tools.rel-not-found";
/// 目的：report 单行（key/value）。
pub const TOOLS_REPORT_LINE: &str = "tools.report-line";
/// 目的：转录里一条工具行的状态句（`label` = 调用视图标签，`status` = ok/fail 枚举）。
pub const TOOLS_RESULT: &str = "tools.result";
/// 目的：发给模型的工具结果消息抬头（`label` = 调用视图标签）。
pub const TOOLS_RESULT_HEADER: &str = "tools.result-header";
/// 目的：找不到落点对应的根（`spec`）。
pub const TOOLS_ROOT_NOT_FOUND: &str = "tools.root-not-found";
/// 目的：共享区读取被拒（会话无读权限）。
pub const TOOLS_SHARED_READ_DENIED: &str = "tools.shared-read-denied";
/// 目的：遍历共享区失败（`error`）。
pub const TOOLS_SHARED_WALK_FAILED: &str = "tools.shared-walk-failed";
/// 目的：未知内置工具（`name`）。
pub const TOOLS_UNKNOWN_TOOL: &str = "tools.unknown-tool";
/// 目的：write 回执（spec/chars）。
pub const TOOLS_WRITE_DONE: &str = "tools.write-done";
/// 目的：write/edit 拒绝·无相对路径（spec）。
pub const TOOLS_WRITE_REL_NOT_FOUND: &str = "tools.write-rel-not-found";
/// 目的：write 拒绝·读不到（spec）。
pub const TOOLS_WRITE_UNREADABLE: &str = "tools.write-unreadable";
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
    AGENT_CORE_OP_BAD_JSON,
    AGENT_CORE_OP_NO_CALL,
    AGENT_CORE_OP_UNKNOWN_TOOL,
    AGENT_ENVELOPE_NATIVE_LOG,
    AGENT_ENVELOPE_NATIVE_REFUSED,
    AGENT_ENVELOPE_REPAIRED,
    AGENT_LENGTH_TRUNCATED_LOG,
    AGENT_MALFORMED_TRUNCATED_NOTE,
    AGENT_NATIVE_ENVELOPE_REFUSED,
    AGENT_REPEAT_ADVICE_GENERIC,
    AGENT_REPEAT_ADVICE_PATCH,
    AGENT_REPEAT_ADVICE_SHELL,
    AGENT_REPEAT_FAILURE_NOTE,
    AGENT_STOPPED,
    AGENT_STOPPED_BATCH,
    LABEL_ERROR,
    LABEL_OK,
    LABEL_WARNING,
    COLLAB_ENVELOPE_MISSING,
    COLLAB_MEMBER_UNANSWERED,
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
    GREP_CUT_BUDGET,
    GREP_CUT_FILES,
    GREP_CUT_MAX,
    GREP_CUT_PER_FILE,
    GREP_FILE_HEADER,
    GREP_GLOB_INVALID,
    GREP_GLOB_INVALID_SIMPLE,
    GREP_GLOB_NOTE,
    GREP_HEADER,
    GREP_IGNORE_NOTE,
    GREP_LONG_LINES,
    GREP_LOSSY_NOTE,
    GREP_MISSING_PATTERN,
    GREP_MODE,
    GREP_NO_HITS,
    GREP_NO_IGNORE_NOTE,
    GREP_PATTERN_INVALID,
    GREP_SCAN_FAILED,
    GREP_STATS,
    SHELL_COMMAND_TOO_LONG,
    SHELL_PLACE_PREP,
    SHELL_PORT_NOT_NUMBER,
    SHELL_PORT_OUT_OF_RANGE,
    SHELL_PORTS_TOO_MANY,
    SHELL_SHARED_EXEC,
    TOOLS_BAD_JSON,
    TOOLS_CLEANUP_FAILED,
    TOOLS_CLONE_ABSENT,
    TOOLS_CLONE_BAD_LABEL,
    TOOLS_CLONE_CLEANED,
    TOOLS_CLONE_COPY_INTERRUPTED,
    TOOLS_CLONE_LABEL_INVALID,
    TOOLS_CLONE_LOW_DISK,
    TOOLS_CLONE_MISSING_PATHS,
    TOOLS_CLONE_OLD_CLEANUP_FAILED,
    TOOLS_CLONE_PATHS_NOT_ARRAY,
    TOOLS_CLONE_SKIPPED,
    TOOLS_CLONE_TEST_ENTRY,
    TOOLS_CLONE_UNKNOWN_ACTION,
    TOOLS_CLONED,
    TOOLS_DELETE_DIR,
    TOOLS_DELETE_INTERRUPTED,
    TOOLS_DELETE_MODULE,
    TOOLS_DELETE_REFUSED,
    TOOLS_DELETE_ROW,
    TOOLS_DELETE_SHARED_REDIRECT,
    TOOLS_DELETED_HEADER,
    TOOLS_EDIT_CUT_REFUSED,
    TOOLS_EDIT_DONE,
    TOOLS_EDIT_LOSSY_REFUSED,
    TOOLS_EDIT_MANY_HITS,
    TOOLS_EDIT_NOT_FOUND,
    TOOLS_EDIT_SAME_STRINGS,
    TOOLS_EDIT_SUMMARY,
    TOOLS_EDIT_WS_DIFF,
    TOOLS_LIST_EMPTY,
    TOOLS_LIST_HEADER,
    TOOLS_LIST_ROW,
    TOOLS_MISSING_PATH,
    TOOLS_MISSING_PATHS,
    TOOLS_PATCH_ADD_ROW,
    TOOLS_PATCH_DONE_HEADER,
    TOOLS_PATCH_EDIT_FAILED,
    TOOLS_PATCH_EMPTY,
    TOOLS_PATCH_OVERWRITE_ROW,
    TOOLS_PATCH_TRANSACT_FAILED,
    TOOLS_PATCH_UPDATE_MISSING,
    TOOLS_PATHS_EMPTY,
    TOOLS_PATHS_NOT_STRING,
    TOOLS_READ_AT_END,
    TOOLS_READ_FAILED_EXISTS,
    TOOLS_READ_FAILED_UNKNOWN,
    TOOLS_READ_HEADER,
    TOOLS_READ_IS_DIR,
    TOOLS_READ_LINE_CAPPED,
    TOOLS_READ_LINE_CUT,
    TOOLS_READ_LOSSY_NOTE,
    TOOLS_READ_MORE,
    TOOLS_READ_MORE_WINDOW,
    TOOLS_READ_NOTHING,
    TOOLS_READ_PAST_END,
    TOOLS_READ_RANGE,
    TOOLS_READ_WHY_LINE_CUT,
    TOOLS_READ_WHY_LOSSY,
    TOOLS_READ_WHY_WINDOW,
    TOOLS_REL_NOT_FOUND,
    TOOLS_REPORT_LINE,
    TOOLS_RESULT,
    TOOLS_RESULT_HEADER,
    TOOLS_ROOT_NOT_FOUND,
    TOOLS_SHARED_READ_DENIED,
    TOOLS_SHARED_WALK_FAILED,
    TOOLS_UNKNOWN_TOOL,
    TOOLS_WRITE_DONE,
    TOOLS_WRITE_REL_NOT_FOUND,
    TOOLS_WRITE_UNREADABLE,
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
        let mut values: Vec<&str> = ALL.to_vec();
        values.sort();
        values.dedup();
        assert_eq!(values.len(), ALL.len(), "码表不能重复");
    }
}
