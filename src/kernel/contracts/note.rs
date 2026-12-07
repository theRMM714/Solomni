//! 目的：回执的**结构化说明**——稳定码 + 轻重分级 + 类型化参数；码是契约，文案在边缘按语言渲染。
//! 管：轻重三档（`Severity`）、说明形状（`Note`）、跨单元共用的码表（`codes`）与按说明汇总分级。
//! 不管：具体文案（在 `locales/<lang>.ftl`，由 `kernel::detail::i18n` 渲染）；谁展示（模型通道 / 界面 / 日志各自决定）。
//! 联动：`ToolOutcome` 与 `RunOutcome` 都带它；工具执行层、会话引擎与 Web/CLI 按 `code` 取目录文案。

use std::collections::BTreeMap;

/// 目的：一条回执的轻重——界面按它分图标与颜色，不靠读文案猜。
/// 约束：序即优先级（`Info < Warning < Error`）；一次回执的分级取全部说明里最重的那条。
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// 目的：完成且可用——缺省值（没有说明时按它算）。
    #[default]
    Info,
    /// 目的：完成但需留意（非零退出、输出截断、围栏收窄、用户主动停止）。
    Warning,
    /// 目的：没完成（未执行、启动失败、超时、被信号终止）。
    Error,
}

/// 目的：一条回执说明——`code` 是稳定契约，`severity` 是轻重，`args` 是它的类型化参数。
/// 约束：`code` 只写 ASCII 点分标识（认 `codes` 里的常量），不写任何自然语言；缺目录项时渲染出码本身。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    /// 目的：稳定标识（`shell.exit` 这类）；改文案不改它。
    pub code: String,
    /// 目的：这条说明的轻重。
    pub severity: Severity,
    /// 目的：参数——键是模板里的占位名，值是数据（数字、路径、原样错误文本），不是文案。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub args: BTreeMap<String, String>,
}

impl Note {
    /// 目的：按码与轻重造一条空参说明。
    pub fn new(code: &str, severity: Severity) -> Note {
        Note {
            code: code.to_string(),
            severity,
            args: BTreeMap::new(),
        }
    }

    /// 目的：一条「完成且可用」的说明。
    pub fn info(code: &str) -> Note {
        Note::new(code, Severity::Info)
    }

    /// 目的：一条「完成但需留意」的说明。
    pub fn warning(code: &str) -> Note {
        Note::new(code, Severity::Warning)
    }

    /// 目的：一条「没完成」的说明。
    pub fn error(code: &str) -> Note {
        Note::new(code, Severity::Error)
    }

    /// 目的：补一个模板参数（同名覆盖）。
    pub fn arg(mut self, key: &str, value: impl ToString) -> Note {
        self.args.insert(key.to_string(), value.to_string());
        self
    }
}

/// 目的：按一组说明汇总分级——没有说明时是 `Info`，否则取最重的一条。
pub fn severity_of(notes: &[Note]) -> Severity {
    notes
        .iter()
        .map(|n| n.severity)
        .max()
        .unwrap_or(Severity::Info)
}

/// 目的：跨单元共用的回执码表——稳定 ASCII 点分标识，任何一档都不许在这里写自然语言。
/// 约束：`locales/<lang>.ftl` 每个码一条；Web 按 `ALL` 导出目录（缺一条由测试点名）。
pub mod codes {
    /// 目的：shell 正常退出（`code` = 退出码；0 是 info，非零是 warning）。
    pub const SHELL_EXIT: &str = "shell.exit";
    /// 目的：shell 被信号结束，拿不到退出码。
    pub const SHELL_SIGNAL: &str = "shell.signal";
    /// 目的：shell 到点被杀（`secs` = 本次上限秒数）。
    pub const SHELL_TIMEOUT: &str = "shell.timeout";
    /// 目的：shell 被用户停止。
    pub const SHELL_CANCELLED: &str = "shell.cancelled";
    /// 目的：本次执行的落点与耗时（`cwd` / `secs`）。
    pub const SHELL_PLACE: &str = "shell.place";
    /// 目的：本机档围栏准备的耗时（`prep` = 秒）。
    pub const SHELL_PLACE_PREP: &str = "shell.place.prep";
    /// 目的：共享区不承载执行位（`script` = 被拒的命令首词）。
    pub const SHELL_SHARED_EXEC: &str = "shell.shared-exec";
    /// 目的：模块工具到点被杀（非 shell 通道）。
    pub const RUN_TIMEOUT: &str = "run.timeout";
    /// 目的：工具进程没起来（`error` = 机制原样错误）。
    pub const RUN_SPAWN_FAILED: &str = "run.spawn-failed";
    /// 目的：围栏机制没装上，命令没有执行（守门进程没把工具进程拉起来）。
    pub const FENCE_FAILED: &str = "fence.failed";
    /// 目的：按本次执行的围栏要求拒绝执行（`piece` = 哪一块，`cause` = 机制侧的稳定原因 id）。
    pub const FENCE_REFUSED: &str = "fence.refused";
    /// 目的：文件系统围栏没装上，按如实降级继续执行（`cause` = 机制侧的稳定原因 id）。
    pub const FENCE_DEGRADED_FS: &str = "fence.degraded.fs";
    /// 目的：网络围栏没装上，按如实降级继续执行（`cause` = 机制侧的稳定原因 id）。
    pub const FENCE_DEGRADED_NET: &str = "fence.degraded.net";
    /// 目的：进程树围栏没装上，按如实降级继续执行（`cause` = 机制侧的稳定原因 id）。
    pub const FENCE_DEGRADED_TREE: &str = "fence.degraded.tree";
    /// 目的：这次确实在围栏里跑过，附上可达范围（`write` = 可写根，`read` = 只读根个数，`net` = 网络档）。
    /// 约束：只陈述范围，不断言因果——工具非零退出与「越界被拒」在这里仍是同一件事。
    pub const FENCE_SCOPE: &str = "fence.scope";
    /// 目的：会话的围栏要求未满足、机制不可用或未获授权，本次拒绝执行（`missing` = 缺哪几块的稳定 id 列表）。
    /// 约束：只陈述要求未满足，不断言工具失败因果；要无围栏运行由创建会话时选「无沙箱」。
    pub const FENCE_UNMET: &str = "fence.unmet";
    /// 目的：机制层自检判「本机环境不允许装围栏」（`reason` = 稳定原因 id，`detail` = 机制原样错误，可空）。
    pub const FENCE_MECH_UNAVAILABLE: &str = "fence.mech.unavailable";
    /// 目的：机制层自检判「机制有效却装不上 = 我们写错了」（`reason` = 稳定原因 id，`detail` = 机制原样错误，可空）。
    pub const FENCE_MECH_BROKEN: &str = "fence.mech.broken";
    /// 目的：回执被 head+tail 预算截断（`total` / `head` / `tail` 字符数）。
    pub const RESULT_TRUNCATED: &str = "result.truncated";
    /// 目的：截断后怎么接着取——执行类（stdout 不是文件）。
    pub const RESULT_TRUNCATED_COMMAND: &str = "result.truncated.command";
    /// 目的：截断后怎么接着取——文件类（能按 offset/limit 续读）。
    pub const RESULT_TRUNCATED_READ: &str = "result.truncated.read";
    /// 目的：本批预算按剩余上下文收紧过，截断后要继续就得先压缩会话（`limit` = 本次字符上限）。
    pub const RESULT_TRUNCATED_CONTEXT: &str = "result.truncated.context";
    /// 目的：三档分级的中文标签（CLI 归成「成功 / 警告 / 失败」时用；界面用图标与颜色）。
    pub const LABEL_OK: &str = "cli.ok";
    /// 目的：见 `LABEL_OK`。
    pub const LABEL_WARNING: &str = "cli.warning";
    /// 目的：见 `LABEL_OK`。
    pub const LABEL_ERROR: &str = "cli.error";
    /// 目的：转录里一条工具行的状态句（`label` = 调用视图标签，`status` = ok/fail 枚举）。
    pub const TOOLS_RESULT: &str = "tools.result";
    /// 目的：发给模型的工具结果消息抬头（`label` = 调用视图标签）。
    pub const TOOLS_RESULT_HEADER: &str = "tools.result-header";
    /// 目的：核心修过手写信封后如实标注在回执最前（`what` = 修了什么的机制原样说明）。
    pub const AGENT_ENVELOPE_REPAIRED: &str = "agent.envelope-repaired";
    /// 目的：转录正文行被中断的行尾标记。
    pub const TRANSCRIPT_CUT: &str = "transcript.cut";
    /// 目的：转录正文行被输出长度截断的行尾标记。
    pub const TRANSCRIPT_TRUNCATED: &str = "transcript.truncated";
    /// 目的：协作发言缺信封、按发言收录的行尾标记。
    pub const COLLAB_ENVELOPE_MISSING: &str = "collab.envelope-missing";
    /// 目的：未知内置工具（`name`）。
    pub const TOOLS_UNKNOWN_TOOL: &str = "tools.unknown-tool";
    /// 目的：参数不是合法 JSON（`error`）。
    pub const TOOLS_BAD_JSON: &str = "tools.bad-json";
    /// 目的：缺少必填参数 path。
    pub const TOOLS_MISSING_PATH: &str = "tools.missing-path";
    /// 目的：找不到落点对应的根（`spec`）。
    pub const TOOLS_ROOT_NOT_FOUND: &str = "tools.root-not-found";
    /// 目的：list 结果抬头（`spec` / `count`）。
    pub const TOOLS_LIST_HEADER: &str = "tools.list-header";
    /// 目的：缺少必填参数 paths。
    pub const TOOLS_MISSING_PATHS: &str = "tools.missing-paths";
    /// 目的：paths 为空。
    pub const TOOLS_PATHS_EMPTY: &str = "tools.paths-empty";
    /// 目的：paths 项不是路径字符串。
    pub const TOOLS_PATHS_NOT_STRING: &str = "tools.paths-not-string";
    /// 目的：delete 拒绝（`spec` / `why` 机制原样）。
    pub const TOOLS_DELETE_REFUSED: &str = "tools.delete-refused";
    pub const TOOLS_DELETE_SHARED_REDIRECT: &str = "tools.delete-shared-redirect";
    pub const TOOLS_DELETE_MODULE: &str = "tools.delete-module";
    /// 目的：目标是目录、需 recursive（`spec`）。
    pub const TOOLS_DELETE_DIR: &str = "tools.delete-dir";
    /// 目的：read 结果抬头（`spec` / `bytes`）。
    pub const TOOLS_READ_HEADER: &str = "tools.read-header";
    /// 目的：offset 超出末行（`total`）。
    pub const TOOLS_READ_PAST_END: &str = "tools.read-past-end";
    /// 目的：单行超本次预算被截断的行尾标记。
    pub const TOOLS_READ_LINE_CAPPED: &str = "tools.read-line-capped";
    /// 目的：只读了部分行（`from` / `to` / `total`）。
    pub const TOOLS_READ_RANGE: &str = "tools.read-range";
    /// 目的：已到文件末尾（`total`）。
    pub const TOOLS_READ_AT_END: &str = "tools.read-at-end";
    /// 目的：edit 目标行只差空白（`line` / `actual`）。
    pub const TOOLS_EDIT_WS_DIFF: &str = "tools.edit-ws-diff";
    /// 目的：写前读失败但文件确实存在（`spec` / `error`）。
    pub const TOOLS_READ_FAILED_EXISTS: &str = "tools.read-failed-exists";
    /// 目的：写前读失败且无法确认存在（`spec` / `error` / `fallback`）。
    pub const TOOLS_READ_FAILED_UNKNOWN: &str = "tools.read-failed-unknown";
    /// 目的：找不到工作树相对路径（`spec`）。
    pub const TOOLS_REL_NOT_FOUND: &str = "tools.rel-not-found";
    /// 目的：edit 成功摘要行（`spec` / `count`）。
    pub const TOOLS_EDIT_SUMMARY: &str = "tools.edit-summary";
    /// 目的：共享区读取被拒（会话无读权限）。
    pub const TOOLS_SHARED_READ_DENIED: &str = "tools.shared-read-denied";
    /// 目的：遍历共享区失败（`error`）。
    pub const TOOLS_SHARED_WALK_FAILED: &str = "tools.shared-walk-failed";
    /// 目的：clone label 不是单层目录名。
    pub const TOOLS_CLONE_BAD_LABEL: &str = "tools.clone-bad-label";
    /// 目的：clone label 非法（`error`）。
    pub const TOOLS_CLONE_LABEL_INVALID: &str = "tools.clone-label-invalid";
    /// 目的：未知 work_clone 动作（`other`）。
    pub const TOOLS_CLONE_UNKNOWN_ACTION: &str = "tools.clone-unknown-action";
    /// 目的：clone 副本不存在无需清理（`dir` / `label`）。
    pub const TOOLS_CLONE_ABSENT: &str = "tools.clone-absent";
    /// 目的：已清理 clone 副本（`dir` / `label`）。
    pub const TOOLS_CLONE_CLEANED: &str = "tools.clone-cleaned";
    /// 目的：清理 clone 副本失败（`dir` / `label` / `error`）。
    pub const TOOLS_CLEANUP_FAILED: &str = "tools.cleanup-failed";
    /// 目的：清理旧副本失败（`dir` / `label` / `error`）。
    pub const TOOLS_CLONE_OLD_CLEANUP_FAILED: &str = "tools.clone-old-cleanup-failed";
    /// 目的：已克隆到沙箱（`dir` / `label` / `copied` / `bytes` / `method`）。
    pub const TOOLS_CLONED: &str = "tools.cloned";
    /// 目的：跳过无读权限文件的后缀（`skipped`）。
    pub const TOOLS_CLONE_SKIPPED: &str = "tools.clone-skipped";
    /// 目的：未命中 paths 的后缀（`missing`）。
    pub const TOOLS_CLONE_MISSING_PATHS: &str = "tools.clone-missing-paths";
    /// 目的：glob 不合法（`glob` / `error`）。
    pub const GREP_GLOB_INVALID: &str = "grep.glob-invalid";
    /// 目的：glob 不合法（`error`）。
    pub const GREP_GLOB_INVALID_SIMPLE: &str = "grep.glob-invalid-simple";
    /// 目的：扫描失败（`display` / `error`）。
    pub const GREP_SCAN_FAILED: &str = "grep.scan-failed";
    /// 目的：grep 命中文件抬头（`display` / `hits`）。
    pub const GREP_FILE_HEADER: &str = "grep.file-header";
    /// 目的：VM 传输护栏只保留开头（`total` / `kept`）。
    pub const VM_OUTPUT_CAPPED: &str = "vm.output-capped";
    /// 目的：VM 传输护栏保留开头与结尾（`total` / `head` / `tail`）。
    pub const VM_OUTPUT_CAPPED_HEAD_TAIL: &str = "vm.output-capped-head-tail";
    /// 目的：list 空目录回执。
    pub const TOOLS_LIST_EMPTY: &str = "tools.list-empty";
    /// 目的：list 单行（name/suffix/bytes）。
    pub const TOOLS_LIST_ROW: &str = "tools.list-row";
    /// 目的：delete 回执抬头。
    pub const TOOLS_DELETED_HEADER: &str = "tools.deleted-header";
    /// 目的：delete 单行（spec/kind）。
    pub const TOOLS_DELETE_ROW: &str = "tools.delete-row";
    /// 目的：delete 中断（spec/error）。
    pub const TOOLS_DELETE_INTERRUPTED: &str = "tools.delete-interrupted";
    /// 目的：read 目标是目录（spec）。
    pub const TOOLS_READ_IS_DIR: &str = "tools.read-is-dir";
    /// 目的：read offset 越界。
    pub const TOOLS_READ_NOTHING: &str = "tools.read-nothing";
    /// 目的：read 单行截断注记（limit）。
    pub const TOOLS_READ_LINE_CUT: &str = "tools.read-line-cut";
    /// 目的：read 非法 UTF-8 原因。
    pub const TOOLS_READ_WHY_LOSSY: &str = "tools.read-why-lossy";
    /// 目的：read 单行截断原因。
    pub const TOOLS_READ_WHY_LINE_CUT: &str = "tools.read-why-line-cut";
    /// 目的：read 窗口原因（from/to/total）。
    pub const TOOLS_READ_WHY_WINDOW: &str = "tools.read-why-window";
    /// 目的：read 继续读注记·到上限（from/to/total/offset）。
    pub const TOOLS_READ_MORE_WINDOW: &str = "tools.read-more-window";
    /// 目的：read 继续读注记（from/to/total/offset）。
    pub const TOOLS_READ_MORE: &str = "tools.read-more";
    /// 目的：read 编码注记。
    pub const TOOLS_READ_LOSSY_NOTE: &str = "tools.read-lossy-note";
    /// 目的：write 拒绝·读不到（spec）。
    pub const TOOLS_WRITE_UNREADABLE: &str = "tools.write-unreadable";
    /// 目的：write/edit 拒绝·无相对路径（spec）。
    pub const TOOLS_WRITE_REL_NOT_FOUND: &str = "tools.write-rel-not-found";
    /// 目的：write 回执（spec/chars）。
    pub const TOOLS_WRITE_DONE: &str = "tools.write-done";
    /// 目的：edit 拒绝·新旧相同。
    pub const TOOLS_EDIT_SAME_STRINGS: &str = "tools.edit-same-strings";
    /// 目的：edit 拒绝·超读取上限（spec）。
    pub const TOOLS_EDIT_CUT_REFUSED: &str = "tools.edit-cut-refused";
    /// 目的：edit 拒绝·非法 UTF-8（spec）。
    pub const TOOLS_EDIT_LOSSY_REFUSED: &str = "tools.edit-lossy-refused";
    /// 目的：edit 没找到 old_string（total）。
    pub const TOOLS_EDIT_NOT_FOUND: &str = "tools.edit-not-found";
    /// 目的：edit 命中多处（count/lines）。
    pub const TOOLS_EDIT_MANY_HITS: &str = "tools.edit-many-hits";
    /// 目的：edit 回执（spec/count/total）。
    pub const TOOLS_EDIT_DONE: &str = "tools.edit-done";
    /// 目的：patch 空正文拒绝。
    pub const TOOLS_PATCH_EMPTY: &str = "tools.patch-empty";
    /// 目的：patch 整份覆盖行（spec/chars）。
    pub const TOOLS_PATCH_OVERWRITE_ROW: &str = "tools.patch-overwrite-row";
    /// 目的：patch 新建行（spec/chars）。
    pub const TOOLS_PATCH_ADD_ROW: &str = "tools.patch-add-row";
    /// 目的：patch Update 目标不存在（spec）。
    pub const TOOLS_PATCH_UPDATE_MISSING: &str = "tools.patch-update-missing";
    /// 目的：patch 某处改动不成立（block/edit/why/spec）。
    pub const TOOLS_PATCH_EDIT_FAILED: &str = "tools.patch-edit-failed";
    /// 目的：patch 写盘事务失败（error）。
    pub const TOOLS_PATCH_TRANSACT_FAILED: &str = "tools.patch-transact-failed";
    /// 目的：patch 回执抬头（blocks/files）。
    pub const TOOLS_PATCH_DONE_HEADER: &str = "tools.patch-done-header";
    /// 目的：report 单行（key/value）。
    pub const TOOLS_REPORT_LINE: &str = "tools.report-line";
    /// 目的：clone 磁盘余量不足（estimate/free/total/percent）。
    pub const TOOLS_CLONE_LOW_DISK: &str = "tools.clone-low-disk";
    /// 目的：clone 复制中断（rel/error）。
    pub const TOOLS_CLONE_COPY_INTERRUPTED: &str = "tools.clone-copy-interrupted";
    /// 目的：clone 测试入口注记（dir/label）。
    pub const TOOLS_CLONE_TEST_ENTRY: &str = "tools.clone-test-entry";
    /// 目的：clone paths 非数组。
    pub const TOOLS_CLONE_PATHS_NOT_ARRAY: &str = "tools.clone-paths-not-array";
    /// 目的：grep 非法正则（error）。
    pub const GREP_PATTERN_INVALID: &str = "grep.pattern-invalid";
    /// 目的：grep 缺少 pattern。
    pub const GREP_MISSING_PATTERN: &str = "grep.missing-pattern";
    /// 目的：grep 匹配模式（mode/fold）。
    pub const GREP_MODE: &str = "grep.mode";
    /// 目的：grep glob 注记（globs）。
    pub const GREP_GLOB_NOTE: &str = "grep.glob-note";
    /// 目的：grep 匹配抬头（spec/pattern/mode/glob）。
    pub const GREP_HEADER: &str = "grep.header";
    /// 目的：grep 没有命中行。
    pub const GREP_NO_HITS: &str = "grep.no-hits";
    /// 目的：grep 命中统计（hits/files/scanned/binary/denied）。
    pub const GREP_STATS: &str = "grep.stats";
    /// 目的：grep 排除注记。
    pub const GREP_IGNORE_NOTE: &str = "grep.ignore-note";
    /// 目的：grep 文件数截断（walked/limit）。
    pub const GREP_CUT_FILES: &str = "grep.cut-files";
    /// 目的：grep 单文件命中截断（limit）。
    pub const GREP_CUT_PER_FILE: &str = "grep.cut-per-file";
    /// 目的：grep max 截断（max）。
    pub const GREP_CUT_MAX: &str = "grep.cut-max";
    /// 目的：grep 预算截断。
    pub const GREP_CUT_BUDGET: &str = "grep.cut-budget";
    /// 目的：grep 长行注记（count）。
    pub const GREP_LONG_LINES: &str = "grep.long-lines";
    /// 目的：grep 编码注记。
    pub const GREP_LOSSY_NOTE: &str = "grep.lossy-note";
    /// 目的：grep 关闭忽略注记。
    pub const GREP_NO_IGNORE_NOTE: &str = "grep.no-ignore-note";
    /// 目的：shell 命令太长（count/limit）。
    pub const SHELL_COMMAND_TOO_LONG: &str = "shell.command-too-long";
    /// 目的：shell local_ports 过多（limit/given）。
    pub const SHELL_PORTS_TOO_MANY: &str = "shell.ports-too-many";
    /// 目的：shell 端口非整数（value）。
    pub const SHELL_PORT_NOT_NUMBER: &str = "shell.port-not-number";
    /// 目的：shell 端口越界（port）。
    pub const SHELL_PORT_OUT_OF_RANGE: &str = "shell.port-out-of-range";
    /// 目的：虚拟机进程已退出（status）。
    pub const VM_GUEST_EXITED: &str = "vm.guest-exited";
    /// 目的：QGA 通道标签。
    pub const VM_QGA_CHANNEL: &str = "vm.qga-channel";
    /// 目的：QGA 设读超时失败（error）。
    pub const VM_QGA_READ_TIMEOUT_FAILED: &str = "vm.qga-read-timeout-failed";
    /// 目的：QGA 通道断了。
    pub const VM_QGA_DISCONNECTED: &str = "vm.qga-disconnected";
    /// 目的：QGA 回包非 JSON（error）。
    pub const VM_QGA_BAD_JSON: &str = "vm.qga-bad-json";
    /// 目的：QGA 同步不上。
    pub const VM_QGA_SYNC_FAILED: &str = "vm.qga-sync-failed";
    /// 目的：QGA 没给出文件句柄。
    pub const VM_QGA_NO_FILE_HANDLE: &str = "vm.qga-no-file-handle";
    /// 目的：写 guest 围栏失败（error）。
    pub const VM_QGA_FENCE_WRITE_FAILED: &str = "vm.qga-fence-write-failed";
    /// 目的：QGA 没给出进程号（reply）。
    pub const VM_QGA_NO_PID: &str = "vm.qga-no-pid";
    /// 目的：QGA 回包无 return。
    pub const VM_QGA_NO_RETURN: &str = "vm.qga-no-return";
    /// 目的：等 guest 命令超时。
    pub const VM_QGA_EXEC_TIMEOUT: &str = "vm.qga-exec-timeout";
    /// 目的：QGA 写文件返回 0 字节。
    pub const VM_QGA_WRITE_ZERO: &str = "vm.qga-write-zero";
    /// 目的：QGA 读文件回包无 return。
    pub const VM_QGA_READ_NO_RETURN: &str = "vm.qga-read-no-return";
    /// 目的：核心操作入口工具不在清单（tool）。
    pub const AGENT_CORE_OP_UNKNOWN_TOOL: &str = "agent.core-op-unknown-tool";
    /// 目的：已停止。
    pub const AGENT_STOPPED: &str = "agent.stopped";
    /// 目的：核心操作参数非 JSON（tool/error/args）。
    pub const AGENT_CORE_OP_BAD_JSON: &str = "agent.core-op-bad-json";
    /// 目的：没有调用入口工具（tool/raw）。
    pub const AGENT_CORE_OP_NO_CALL: &str = "agent.core-op-no-call";
    /// 目的：用户已停止·整批未执行。
    pub const AGENT_STOPPED_BATCH: &str = "agent.stopped-batch";
    /// 目的：连续失败建议·patch。
    pub const AGENT_REPEAT_ADVICE_PATCH: &str = "agent.repeat-advice-patch";
    /// 目的：连续失败建议·通用。
    pub const AGENT_REPEAT_ADVICE_GENERIC: &str = "agent.repeat-advice-generic";
    /// 目的：连续失败注记（name/streak/advice）。
    pub const AGENT_REPEAT_FAILURE_NOTE: &str = "agent.repeat-failure-note";
    /// 目的：长度截断日志（finish/round/chars）。
    pub const AGENT_LENGTH_TRUNCATED_LOG: &str = "agent.length-truncated-log";
    /// 目的：信封通道收到原生调用日志（count/finish）。
    pub const AGENT_ENVELOPE_NATIVE_LOG: &str = "agent.envelope-native-log";
    /// 目的：信封通道拒绝原生调用（name/finish/example）。
    pub const AGENT_ENVELOPE_NATIVE_REFUSED: &str = "agent.envelope-native-refused";
    /// 目的：原生通道拒绝信封。
    pub const AGENT_NATIVE_ENVELOPE_REFUSED: &str = "agent.native-envelope-refused";
    /// 目的： malformed 截断注记。
    pub const AGENT_MALFORMED_TRUNCATED_NOTE: &str = "agent.malformed-truncated-note";
    /// 目的：讨论成员本轮未回应（id）。
    pub const COLLAB_MEMBER_UNANSWERED: &str = "collab.member-unanswered";
    /// 目的：--fence-revoke 用法行（无参）。
    pub const FENCE_USAGE_REVOKE: &str = "fence.usage.revoke";
    /// 目的：proc-watchdog 用法行（flag）。
    pub const FENCE_USAGE_WATCHDOG: &str = "fence.usage.watchdog";
    /// 目的：--fence-restore 用法行（无参）。
    pub const FENCE_USAGE_RESTORE: &str = "fence.usage.restore";
    /// 目的：--fence-profile-rm 用法行（无参）。
    pub const FENCE_USAGE_PROFILE_RM: &str = "fence.usage.profile-rm";
    /// 目的：维护输出的 [围栏] 前缀包装（line）。
    pub const FENCE_MECH_LINE: &str = "fence.mech.line";
    /// 目的：本次执行无围栏的如实注记（无参）。
    pub const FENCE_MECH_UNFENCED: &str = "fence.mech.unfenced";
    /// 目的：可选落点授不上、本次照常执行的提示（note）。
    pub const FENCE_MECH_OPTIONAL_NOTE: &str = "fence.mech.optional-note";
    /// 目的：外部工具的容器围栏未启用提示（无参）。
    pub const FENCE_MECH_UNAUTHORIZED: &str = "fence.mech.unauthorized";
    /// 目的：常驻服务的容器围栏未启用提示（无参）。
    pub const FENCE_MECH_UNAUTHORIZED_SERVICE: &str = "fence.mech.unauthorized-service";
    /// 目的：常驻服务因必要落点授不上起不来（detail）。
    pub const FENCE_MECH_SERVICE_BLOCKED: &str = "fence.mech.service-blocked";
    /// 目的：台账序列化失败（detail）。
    pub const FENCE_LEDGER_SERIALIZE_FAILED: &str = "fence.ledger.serialize-failed";
    /// 目的：台账清单的快照条目（path/at/state）。
    pub const FENCE_LEDGER_SNAPSHOT: &str = "fence.ledger.snapshot";
    /// 目的：台账清单的授权条目（sid/path/rights/at/state）。
    pub const FENCE_LEDGER_GRANT: &str = "fence.ledger.grant";
    /// 目的：台账清单的 profile 条目（path/at/state）。
    pub const FENCE_LEDGER_PROFILE: &str = "fence.ledger.profile";
    /// 目的：归属进程行·无会话（pid/start）。
    pub const FENCE_LEDGER_OWNER: &str = "fence.ledger.owner";
    /// 目的：归属进程行·带会话（pid/start/lease）。
    pub const FENCE_LEDGER_OWNER_LEASE: &str = "fence.ledger.owner-lease";
    /// 目的：条目的归属集合后缀（who）。
    pub const FENCE_LEDGER_OWNERS: &str = "fence.ledger.owners";
    /// 目的：条目的盘上显式包授权后缀（sids）。
    pub const FENCE_LEDGER_ACE_SIDS: &str = "fence.ledger.ace-sids";
    /// 目的：条目的注记后缀（note）。
    pub const FENCE_LEDGER_NOTE: &str = "fence.ledger.note";
    /// 目的：台账清单为空（无参）。
    pub const FENCE_LEDGER_EMPTY: &str = "fence.ledger.empty";
    /// 目的：对账摘要的台账外 profile 注记（count）。
    pub const FENCE_LEDGER_ORPHAN_PROFILES: &str = "fence.ledger.orphan-profiles";
    /// 目的：对账未完成的跳过条数后缀（count）。
    pub const FENCE_LEDGER_SKIPPED_SUFFIX: &str = "fence.ledger.skipped-suffix";
    /// 目的：对账未完成摘要（errors/restored/reclaimed/deleted/suffix/orphan）。
    pub const FENCE_LEDGER_RECONCILE_FAILED: &str = "fence.ledger.reconcile-failed";
    /// 目的：对账摘要·注记加台账外注记（note/orphan）。
    pub const FENCE_LEDGER_RECONCILE_NOTE: &str = "fence.ledger.reconcile-note";
    /// 目的：无可回收但有判不了的条目（count）。
    pub const FENCE_LEDGER_RECONCILE_UNJUDGEABLE: &str = "fence.ledger.reconcile-unjudgeable";
    /// 目的：没有陈旧授权无需回收（无参）。
    pub const FENCE_LEDGER_RECONCILE_NOTHING: &str = "fence.ledger.reconcile-nothing";
    /// 目的：对账成功的跳过条数括注（count）。
    pub const FENCE_LEDGER_SKIPPED_PAREN: &str = "fence.ledger.skipped-paren";
    /// 目的：对账成功摘要（restored/reclaimed/deleted/kept/suffix/orphan）。
    pub const FENCE_LEDGER_RECONCILE_DONE: &str = "fence.ledger.reconcile-done";
    /// 目的：授权台账落盘失败（detail）。
    pub const FENCE_LEDGER_SAVE_FAILED: &str = "fence.ledger.save-failed";
    /// 目的：读原始安全描述符失败（detail）。
    pub const FENCE_LEDGER_READ_SD_FAILED: &str = "fence.ledger.read-sd-failed";
    /// 目的：部分成功后的台账更新失败后缀（detail）。
    pub const FENCE_LEDGER_UPDATE_FAILED_SUFFIX: &str = "fence.ledger.update-failed-suffix";
    /// 目的：台账进程内锁被毒化（无参）。
    pub const FENCE_LEDGER_LOCK_POISONED: &str = "fence.ledger.lock-poisoned";
    /// 目的：建台账目录失败（detail）。
    pub const FENCE_LEDGER_MKDIR_FAILED: &str = "fence.ledger.mkdir-failed";
    /// 目的：建台账备份目录失败（detail）。
    pub const FENCE_LEDGER_BACKUP_MKDIR_FAILED: &str = "fence.ledger.backup-mkdir-failed";
    /// 目的：备份台账失败（detail）。
    pub const FENCE_LEDGER_BACKUP_FAILED: &str = "fence.ledger.backup-failed";
    /// 目的：旧台账备份未清理提示（name/detail）。
    pub const FENCE_LEDGER_BACKUP_PRUNE_FAILED: &str = "fence.ledger.backup-prune-failed";
    /// 目的：布局认不出的 ACE 条数（count）。
    pub const FENCE_LEDGER_UNPARSED_ACES: &str = "fence.ledger.unparsed-aces";
    /// 目的：台账加锁失败（detail）。
    pub const FENCE_LEDGER_LOCK_FAILED: &str = "fence.ledger.lock-failed";
    /// 目的：本机没有台账（无参）。
    pub const FENCE_LEDGER_NO_RECORD: &str = "fence.ledger.no-record";
    /// 目的：条目路径现在不在了（无参）。
    pub const FENCE_LEDGER_PATH_ABSENT: &str = "fence.ledger.path-absent";
    /// 目的：台账有授权而盘上已无 ACE（无参）。
    pub const FENCE_LEDGER_ACE_GONE: &str = "fence.ledger.ace-gone";
    /// 目的：机器级授权的注记（无参）。
    pub const FENCE_LEDGER_MACHINE_SCOPE: &str = "fence.ledger.machine-scope";
    /// 目的：profile 现在不在了（无参）。
    pub const FENCE_LEDGER_PROFILE_ABSENT: &str = "fence.ledger.profile-absent";
    /// 目的：台账里没有该路径的快照（path）。
    pub const FENCE_LEDGER_RESTORE_NO_SNAPSHOT: &str = "fence.ledger.restore-no-snapshot";
    /// 目的：路径现在不在了·带路径（path）。
    pub const FENCE_LEDGER_PATH_GONE: &str = "fence.ledger.path-gone";
    /// 目的：还原未完成（path/detail）。
    pub const FENCE_LEDGER_RESTORE_FAILED: &str = "fence.ledger.restore-failed";
    /// 目的：已还原但台账更新失败（detail）。
    pub const FENCE_LEDGER_RESTORED_UPDATE_FAILED: &str = "fence.ledger.restored-update-failed";
    /// 目的：已按台账还原快照（path）。
    pub const FENCE_LEDGER_RESTORED: &str = "fence.ledger.restored";
    /// 目的：撤销未完成（sid/path/detail）。
    pub const FENCE_LEDGER_REVOKE_FAILED: &str = "fence.ledger.revoke-failed";
    /// 目的：已撤 ACE 但台账更新失败（detail）。
    pub const FENCE_LEDGER_REVOKED_UPDATE_FAILED: &str = "fence.ledger.revoked-update-failed";
    /// 目的：已按台账撤销授权（sid/path）。
    pub const FENCE_LEDGER_REVOKED: &str = "fence.ledger.revoked";
    /// 目的：已撤台账外残留 ACE（sid/path）。
    pub const FENCE_LEDGER_REVOKED_ORPHAN: &str = "fence.ledger.revoked-orphan";
    /// 目的：盘上已无 ACE、台账条目已删（sid/path）。
    pub const FENCE_LEDGER_REVOKE_ACE_GONE: &str = "fence.ledger.revoke-ace-gone";
    /// 目的：盘上与台账都没有这一条（sid/path）。
    pub const FENCE_LEDGER_REVOKE_NOTHING: &str = "fence.ledger.revoke-nothing";
    /// 目的：删不掉容器 profile（name）。
    pub const FENCE_LEDGER_PROFILE_UNDELETABLE: &str = "fence.ledger.profile-undeletable";
    /// 目的：已删 profile 但台账更新失败（detail）。
    pub const FENCE_LEDGER_PROFILE_DELETED_UPDATE_FAILED: &str =
        "fence.ledger.profile-deleted-update-failed";
    /// 目的：已按台账删容器 profile（name）。
    pub const FENCE_LEDGER_PROFILE_DELETED: &str = "fence.ledger.profile-deleted";
    /// 目的：已删台账外容器 profile（name）。
    pub const FENCE_LEDGER_PROFILE_DELETED_ORPHAN: &str = "fence.ledger.profile-deleted-orphan";
    /// 目的：profile 已不在、台账条目已删（name）。
    pub const FENCE_LEDGER_PROFILE_GONE: &str = "fence.ledger.profile-gone";
    /// 目的：profile 与台账都没有这一条（name）。
    pub const FENCE_LEDGER_PROFILE_NOTHING: &str = "fence.ledger.profile-nothing";
    /// 目的：台账回收未完成（errors/restored/removed/deleted）。
    pub const FENCE_LEDGER_CLEAN_FAILED: &str = "fence.ledger.clean-failed";
    /// 目的：权限已清但删台账失败（detail）。
    pub const FENCE_LEDGER_CLEAN_DROP_FAILED: &str = "fence.ledger.clean-drop-failed";
    /// 目的：授权台账更新失败（detail）。
    pub const FENCE_LEDGER_UPDATE_FAILED: &str = "fence.ledger.update-failed";
    /// 目的：全量回收回执（restored/removed/deleted）。
    pub const FENCE_LEDGER_CLEANED_ALL: &str = "fence.ledger.cleaned-all";
    /// 目的：按次 / 会话回收回执（restored/removed/deleted/kept）。
    pub const FENCE_LEDGER_CLEANED: &str = "fence.ledger.cleaned";
    /// 目的：按会话释放需要租约（无参）。
    pub const FENCE_LEDGER_LEASE_REQUIRED: &str = "fence.ledger.lease-required";
    /// 目的：删除容器 profile 失败（name）。
    pub const FENCE_LEDGER_PROFILE_DELETE_FAILED: &str = "fence.ledger.profile-delete-failed";
    /// 目的：列举容器 profile 失败（detail）。
    pub const FENCE_LEDGER_LIST_PROFILES_FAILED: &str = "fence.ledger.list-profiles-failed";
    /// 目的：台账备份失败但继续回收（detail）。
    pub const FENCE_LEDGER_BACKUP_FAILED_CONTINUE: &str = "fence.ledger.backup-failed-continue";
    /// 目的：对账删不掉容器 profile（name）。
    pub const FENCE_LEDGER_RECONCILE_PROFILE_FAILED: &str = "fence.ledger.reconcile-profile-failed";
    /// 目的：对账的台账更新失败（detail）。
    pub const FENCE_LEDGER_RECORD_UPDATE_FAILED: &str = "fence.ledger.record-update-failed";
    /// 目的：容器 profile 台账加锁失败（detail）。
    pub const FENCE_LEDGER_PROFILE_LOCK_FAILED: &str = "fence.ledger.profile-lock-failed";
    /// 目的：容器 profile 台账落盘失败（detail）。
    pub const FENCE_LEDGER_PROFILE_SAVE_FAILED: &str = "fence.ledger.profile-save-failed";
    /// 目的：取不到 LOCALAPPDATA（无参）。
    pub const FENCE_LEDGER_NO_LOCALAPPDATA: &str = "fence.ledger.no-localappdata";
    /// 目的：某容器的孤儿扫描跳过（detail）。
    pub const FENCE_LEDGER_ORPHAN_SCAN_SKIP: &str = "fence.ledger.orphan-scan-skip";
    /// 目的：孤儿撤权未完成（path/detail）。
    pub const FENCE_LEDGER_ORPHAN_REVOKE_FAILED: &str = "fence.ledger.orphan-revoke-failed";
    /// 目的：孤儿撤权未完成·带 SID（path/sid/detail）。
    pub const FENCE_LEDGER_ORPHAN_REVOKE_SID_FAILED: &str = "fence.ledger.orphan-revoke-sid-failed";
    /// 目的：删按次临时目录失败（path/detail）。
    pub const FENCE_LEDGER_CALL_DIR_DELETE_FAILED: &str = "fence.ledger.call-dir-delete-failed";
    /// 目的：其它平台没有台账可对账（无参）。
    pub const FENCE_LEDGER_OTHER_NO_RECONCILE: &str = "fence.ledger.other-no-reconcile";
    /// 目的：其它平台没有台账（无参）。
    pub const FENCE_LEDGER_OTHER_NO_RECORD: &str = "fence.ledger.other-no-record";
    /// 目的：其它平台没有可还原的快照（无参）。
    pub const FENCE_LEDGER_OTHER_NO_RESTORE: &str = "fence.ledger.other-no-restore";
    /// 目的：其它平台没有可撤销的授权（无参）。
    pub const FENCE_LEDGER_OTHER_NO_REVOKE: &str = "fence.ledger.other-no-revoke";
    /// 目的：其它平台没有容器 profile（无参）。
    pub const FENCE_LEDGER_OTHER_NO_PROFILE: &str = "fence.ledger.other-no-profile";
    /// 目的：其它平台无需清理（无参）。
    pub const FENCE_LEDGER_OTHER_NO_CLEAN: &str = "fence.ledger.other-no-clean";
    /// 目的：--fence-clean 的台账回收未完成（detail）。
    pub const FENCE_CLEAN_RECLAIM_FAILED: &str = "fence.clean.reclaim-failed";
    /// 目的：产品根内没有台账外孤儿授权（无参）。
    pub const FENCE_CLEAN_NO_ORPHAN_ACES: &str = "fence.clean.no-orphan-aces";
    /// 目的：产品根内孤儿授权清扫回执（count）。
    pub const FENCE_CLEAN_ORPHAN_ACES: &str = "fence.clean.orphan-aces";
    /// 目的：孤儿授权清扫未完成（detail）。
    pub const FENCE_CLEAN_ORPHAN_ACES_FAILED: &str = "fence.clean.orphan-aces-failed";
    /// 目的：容器 profile 清扫回执（count）。
    pub const FENCE_CLEAN_PROFILES: &str = "fence.clean.profiles";
    /// 目的：容器 profile 清扫未完成（detail）。
    pub const FENCE_CLEAN_PROFILES_FAILED: &str = "fence.clean.profiles-failed";
    /// 目的：没有残留的视图盘盘符映射（无参）。
    pub const FENCE_CLEAN_NO_VIEW_DRIVES: &str = "fence.clean.no-view-drives";
    /// 目的：视图盘盘符映射清扫回执（count）。
    pub const FENCE_CLEAN_VIEW_DRIVES: &str = "fence.clean.view-drives";
    /// 目的：清理未完成的逐行包装（line）。
    pub const FENCE_CLEAN_FAILED_LINE: &str = "fence.clean.failed-line";
    /// 目的：清理完成的逐行包装（line）。
    pub const FENCE_CLEAN_DONE_LINE: &str = "fence.clean.done-line";
    /// 目的：建不出落点授权互斥体（name = 互斥体名，detail = 机制原样错误）。
    pub const FENCE_GATE_MUTEX_FAILED: &str = "fence.gate.mutex-failed";
    /// 目的：等另一处授权让出超时（name = 互斥体名，wait = 等待结果十六进制）。
    pub const FENCE_GATE_WAIT_TIMEOUT: &str = "fence.gate.wait-timeout";
    /// 目的：PS 包装定位失败提示（p0/p1 是 PS -f 占位符，运行时填）。
    pub const SHELL_PS_LOCATE_FAILED: &str = "shell.ps-locate-failed";
    /// 目的：shell 没有可写的私有沙箱（无参）。
    pub const SHELL_NO_SANDBOX: &str = "shell.no-sandbox";
    /// 目的：写 shell 临时脚本失败（detail）。
    pub const SHELL_WRITE_SCRIPT_FAILED: &str = "shell.write-script-failed";
    /// 目的：建 shell 临时脚本失败（detail）。
    pub const SHELL_CREATE_SCRIPT_FAILED: &str = "shell.create-script-failed";
    /// 目的：建 shell 临时脚本的名字用完了（无参）。
    pub const SHELL_CREATE_SCRIPT_EXHAUSTED: &str = "shell.create-script-exhausted";

    /// 目的：全部码（目录完整性检查与 Web 导出按它遍历）。
    pub const ALL: &[&str] = &[
        SHELL_EXIT,
        SHELL_SIGNAL,
        SHELL_TIMEOUT,
        SHELL_CANCELLED,
        SHELL_PLACE,
        SHELL_PLACE_PREP,
        SHELL_SHARED_EXEC,
        RUN_TIMEOUT,
        RUN_SPAWN_FAILED,
        FENCE_FAILED,
        FENCE_REFUSED,
        FENCE_DEGRADED_FS,
        FENCE_DEGRADED_NET,
        FENCE_DEGRADED_TREE,
        FENCE_SCOPE,
        FENCE_UNMET,
        FENCE_MECH_UNAVAILABLE,
        FENCE_MECH_BROKEN,
        RESULT_TRUNCATED,
        RESULT_TRUNCATED_COMMAND,
        RESULT_TRUNCATED_READ,
        RESULT_TRUNCATED_CONTEXT,
        LABEL_OK,
        LABEL_WARNING,
        LABEL_ERROR,
        TOOLS_RESULT,
        TOOLS_RESULT_HEADER,
        AGENT_ENVELOPE_REPAIRED,
        TRANSCRIPT_CUT,
        TRANSCRIPT_TRUNCATED,
        COLLAB_ENVELOPE_MISSING,
        TOOLS_UNKNOWN_TOOL,
        TOOLS_BAD_JSON,
        TOOLS_MISSING_PATH,
        TOOLS_ROOT_NOT_FOUND,
        TOOLS_LIST_HEADER,
        TOOLS_MISSING_PATHS,
        TOOLS_PATHS_EMPTY,
        TOOLS_PATHS_NOT_STRING,
        TOOLS_DELETE_REFUSED,
        TOOLS_DELETE_SHARED_REDIRECT,
        TOOLS_DELETE_MODULE,
        TOOLS_DELETE_DIR,
        TOOLS_READ_HEADER,
        TOOLS_READ_PAST_END,
        TOOLS_READ_LINE_CAPPED,
        TOOLS_READ_RANGE,
        TOOLS_READ_AT_END,
        TOOLS_EDIT_WS_DIFF,
        TOOLS_READ_FAILED_EXISTS,
        TOOLS_READ_FAILED_UNKNOWN,
        TOOLS_REL_NOT_FOUND,
        TOOLS_EDIT_SUMMARY,
        TOOLS_SHARED_READ_DENIED,
        TOOLS_SHARED_WALK_FAILED,
        TOOLS_CLONE_BAD_LABEL,
        TOOLS_CLONE_LABEL_INVALID,
        TOOLS_CLONE_UNKNOWN_ACTION,
        TOOLS_CLONE_ABSENT,
        TOOLS_CLONE_CLEANED,
        TOOLS_CLEANUP_FAILED,
        TOOLS_CLONE_OLD_CLEANUP_FAILED,
        TOOLS_CLONED,
        TOOLS_CLONE_SKIPPED,
        TOOLS_CLONE_MISSING_PATHS,
        GREP_GLOB_INVALID,
        GREP_GLOB_INVALID_SIMPLE,
        GREP_SCAN_FAILED,
        GREP_FILE_HEADER,
        VM_OUTPUT_CAPPED,
        VM_OUTPUT_CAPPED_HEAD_TAIL,
        TOOLS_LIST_EMPTY,
        TOOLS_LIST_ROW,
        TOOLS_DELETED_HEADER,
        TOOLS_DELETE_ROW,
        TOOLS_DELETE_INTERRUPTED,
        TOOLS_READ_IS_DIR,
        TOOLS_READ_NOTHING,
        TOOLS_READ_LINE_CUT,
        TOOLS_READ_WHY_LOSSY,
        TOOLS_READ_WHY_LINE_CUT,
        TOOLS_READ_WHY_WINDOW,
        TOOLS_READ_MORE_WINDOW,
        TOOLS_READ_MORE,
        TOOLS_READ_LOSSY_NOTE,
        TOOLS_WRITE_UNREADABLE,
        TOOLS_WRITE_REL_NOT_FOUND,
        TOOLS_WRITE_DONE,
        TOOLS_EDIT_SAME_STRINGS,
        TOOLS_EDIT_CUT_REFUSED,
        TOOLS_EDIT_LOSSY_REFUSED,
        TOOLS_EDIT_NOT_FOUND,
        TOOLS_EDIT_MANY_HITS,
        TOOLS_EDIT_DONE,
        TOOLS_PATCH_EMPTY,
        TOOLS_PATCH_OVERWRITE_ROW,
        TOOLS_PATCH_ADD_ROW,
        TOOLS_PATCH_UPDATE_MISSING,
        TOOLS_PATCH_EDIT_FAILED,
        TOOLS_PATCH_TRANSACT_FAILED,
        TOOLS_PATCH_DONE_HEADER,
        TOOLS_REPORT_LINE,
        TOOLS_CLONE_LOW_DISK,
        TOOLS_CLONE_COPY_INTERRUPTED,
        TOOLS_CLONE_TEST_ENTRY,
        TOOLS_CLONE_PATHS_NOT_ARRAY,
        GREP_PATTERN_INVALID,
        GREP_MISSING_PATTERN,
        GREP_MODE,
        GREP_GLOB_NOTE,
        GREP_HEADER,
        GREP_NO_HITS,
        GREP_STATS,
        GREP_IGNORE_NOTE,
        GREP_CUT_FILES,
        GREP_CUT_PER_FILE,
        GREP_CUT_MAX,
        GREP_CUT_BUDGET,
        GREP_LONG_LINES,
        GREP_LOSSY_NOTE,
        GREP_NO_IGNORE_NOTE,
        SHELL_COMMAND_TOO_LONG,
        SHELL_PORTS_TOO_MANY,
        SHELL_PORT_NOT_NUMBER,
        SHELL_PORT_OUT_OF_RANGE,
        VM_GUEST_EXITED,
        VM_QGA_CHANNEL,
        VM_QGA_READ_TIMEOUT_FAILED,
        VM_QGA_DISCONNECTED,
        VM_QGA_BAD_JSON,
        VM_QGA_SYNC_FAILED,
        VM_QGA_NO_FILE_HANDLE,
        VM_QGA_FENCE_WRITE_FAILED,
        VM_QGA_NO_PID,
        VM_QGA_NO_RETURN,
        VM_QGA_EXEC_TIMEOUT,
        VM_QGA_WRITE_ZERO,
        VM_QGA_READ_NO_RETURN,
        AGENT_CORE_OP_UNKNOWN_TOOL,
        AGENT_STOPPED,
        AGENT_CORE_OP_BAD_JSON,
        AGENT_CORE_OP_NO_CALL,
        AGENT_STOPPED_BATCH,
        AGENT_REPEAT_ADVICE_PATCH,
        AGENT_REPEAT_ADVICE_GENERIC,
        AGENT_REPEAT_FAILURE_NOTE,
        AGENT_LENGTH_TRUNCATED_LOG,
        AGENT_ENVELOPE_NATIVE_LOG,
        AGENT_ENVELOPE_NATIVE_REFUSED,
        AGENT_NATIVE_ENVELOPE_REFUSED,
        AGENT_MALFORMED_TRUNCATED_NOTE,
        COLLAB_MEMBER_UNANSWERED,
        FENCE_USAGE_REVOKE,
        FENCE_USAGE_WATCHDOG,
        FENCE_USAGE_RESTORE,
        FENCE_USAGE_PROFILE_RM,
        FENCE_MECH_LINE,
        FENCE_MECH_UNFENCED,
        FENCE_MECH_OPTIONAL_NOTE,
        FENCE_MECH_UNAUTHORIZED,
        FENCE_MECH_UNAUTHORIZED_SERVICE,
        FENCE_MECH_SERVICE_BLOCKED,
        FENCE_LEDGER_SERIALIZE_FAILED,
        FENCE_LEDGER_SNAPSHOT,
        FENCE_LEDGER_GRANT,
        FENCE_LEDGER_PROFILE,
        FENCE_LEDGER_OWNER,
        FENCE_LEDGER_OWNER_LEASE,
        FENCE_LEDGER_OWNERS,
        FENCE_LEDGER_ACE_SIDS,
        FENCE_LEDGER_NOTE,
        FENCE_LEDGER_EMPTY,
        FENCE_LEDGER_ORPHAN_PROFILES,
        FENCE_LEDGER_SKIPPED_SUFFIX,
        FENCE_LEDGER_RECONCILE_FAILED,
        FENCE_LEDGER_RECONCILE_NOTE,
        FENCE_LEDGER_RECONCILE_UNJUDGEABLE,
        FENCE_LEDGER_RECONCILE_NOTHING,
        FENCE_LEDGER_SKIPPED_PAREN,
        FENCE_LEDGER_RECONCILE_DONE,
        FENCE_LEDGER_SAVE_FAILED,
        FENCE_LEDGER_READ_SD_FAILED,
        FENCE_LEDGER_UPDATE_FAILED_SUFFIX,
        FENCE_LEDGER_LOCK_POISONED,
        FENCE_LEDGER_MKDIR_FAILED,
        FENCE_LEDGER_BACKUP_MKDIR_FAILED,
        FENCE_LEDGER_BACKUP_FAILED,
        FENCE_LEDGER_BACKUP_PRUNE_FAILED,
        FENCE_LEDGER_UNPARSED_ACES,
        FENCE_LEDGER_LOCK_FAILED,
        FENCE_LEDGER_NO_RECORD,
        FENCE_LEDGER_PATH_ABSENT,
        FENCE_LEDGER_ACE_GONE,
        FENCE_LEDGER_MACHINE_SCOPE,
        FENCE_LEDGER_PROFILE_ABSENT,
        FENCE_LEDGER_RESTORE_NO_SNAPSHOT,
        FENCE_LEDGER_PATH_GONE,
        FENCE_LEDGER_RESTORE_FAILED,
        FENCE_LEDGER_RESTORED_UPDATE_FAILED,
        FENCE_LEDGER_RESTORED,
        FENCE_LEDGER_REVOKE_FAILED,
        FENCE_LEDGER_REVOKED_UPDATE_FAILED,
        FENCE_LEDGER_REVOKED,
        FENCE_LEDGER_REVOKED_ORPHAN,
        FENCE_LEDGER_REVOKE_ACE_GONE,
        FENCE_LEDGER_REVOKE_NOTHING,
        FENCE_LEDGER_PROFILE_UNDELETABLE,
        FENCE_LEDGER_PROFILE_DELETED_UPDATE_FAILED,
        FENCE_LEDGER_PROFILE_DELETED,
        FENCE_LEDGER_PROFILE_DELETED_ORPHAN,
        FENCE_LEDGER_PROFILE_GONE,
        FENCE_LEDGER_PROFILE_NOTHING,
        FENCE_LEDGER_CLEAN_FAILED,
        FENCE_LEDGER_CLEAN_DROP_FAILED,
        FENCE_LEDGER_UPDATE_FAILED,
        FENCE_LEDGER_CLEANED_ALL,
        FENCE_LEDGER_CLEANED,
        FENCE_LEDGER_LEASE_REQUIRED,
        FENCE_LEDGER_PROFILE_DELETE_FAILED,
        FENCE_LEDGER_LIST_PROFILES_FAILED,
        FENCE_LEDGER_BACKUP_FAILED_CONTINUE,
        FENCE_LEDGER_RECONCILE_PROFILE_FAILED,
        FENCE_LEDGER_RECORD_UPDATE_FAILED,
        FENCE_LEDGER_PROFILE_LOCK_FAILED,
        FENCE_LEDGER_PROFILE_SAVE_FAILED,
        FENCE_LEDGER_NO_LOCALAPPDATA,
        FENCE_LEDGER_ORPHAN_SCAN_SKIP,
        FENCE_LEDGER_ORPHAN_REVOKE_FAILED,
        FENCE_LEDGER_ORPHAN_REVOKE_SID_FAILED,
        FENCE_LEDGER_CALL_DIR_DELETE_FAILED,
        FENCE_LEDGER_OTHER_NO_RECONCILE,
        FENCE_LEDGER_OTHER_NO_RECORD,
        FENCE_LEDGER_OTHER_NO_RESTORE,
        FENCE_LEDGER_OTHER_NO_REVOKE,
        FENCE_LEDGER_OTHER_NO_PROFILE,
        FENCE_LEDGER_OTHER_NO_CLEAN,
        FENCE_CLEAN_RECLAIM_FAILED,
        FENCE_CLEAN_NO_ORPHAN_ACES,
        FENCE_CLEAN_ORPHAN_ACES,
        FENCE_CLEAN_ORPHAN_ACES_FAILED,
        FENCE_CLEAN_PROFILES,
        FENCE_CLEAN_PROFILES_FAILED,
        FENCE_CLEAN_NO_VIEW_DRIVES,
        FENCE_CLEAN_VIEW_DRIVES,
        FENCE_CLEAN_FAILED_LINE,
        FENCE_CLEAN_DONE_LINE,
        FENCE_GATE_MUTEX_FAILED,
        FENCE_GATE_WAIT_TIMEOUT,
        SHELL_PS_LOCATE_FAILED,
        SHELL_NO_SANDBOX,
        SHELL_WRITE_SCRIPT_FAILED,
        SHELL_CREATE_SCRIPT_FAILED,
        SHELL_CREATE_SCRIPT_EXHAUSTED,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：分级的序就是优先级——一次回执取最重的那条。
    #[test]
    fn severity_order_is_the_priority() {
        assert!(Severity::Info < Severity::Warning && Severity::Warning < Severity::Error);
        let notes = vec![
            Note::info(codes::SHELL_PLACE),
            Note::warning(codes::SHELL_EXIT),
        ];
        assert_eq!(severity_of(&notes), Severity::Warning);
        assert_eq!(severity_of(&[]), Severity::Info);
    }

    /// 目的：码表只写 ASCII 点分标识；它是对外契约，不是文案。
    #[test]
    fn codes_are_stable_ascii_identifiers() {
        for code in codes::ALL {
            assert!(
                code.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-'),
                "码必须是 ASCII 点分标识：{}",
                code
            );
        }
        let mut sorted = codes::ALL.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), codes::ALL.len(), "码表不能重复");
    }

    /// 目的：参数是数据——数字与路径原样进去，渲染时才代入模板。
    #[test]
    fn args_carry_data_not_text() {
        let note = Note::warning(codes::SHELL_EXIT).arg("code", 3);
        assert_eq!(note.args.get("code").map(String::as_str), Some("3"));
        assert_eq!(
            serde_json::to_value(&note).expect("可序列化"),
            serde_json::json!({"code": "shell.exit", "severity": "warning", "args": {"code": "3"}})
        );
    }
}
