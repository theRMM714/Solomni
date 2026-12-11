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
    /// 目的：回执被 head+tail 预算截断（`total` / `head` / `tail` 字符数）。
    pub const RESULT_TRUNCATED: &str = "result.truncated";

    /// 目的：本批预算按剩余上下文收紧过，截断后要继续就得先压缩会话（`limit` = 本次字符上限）。
    pub const RESULT_TRUNCATED_CONTEXT: &str = "result.truncated.context";

    /// 目的：截断后怎么接着取——执行类（stdout 不是文件）。
    pub const RESULT_TRUNCATED_COMMAND: &str = "result.truncated.command";

    /// 目的：截断后怎么接着取——文件类（能按 offset/limit 续读）。
    pub const RESULT_TRUNCATED_READ: &str = "result.truncated.read";

    pub const ALL: &[&str] = &[
        SHELL_EXIT,
        SHELL_SIGNAL,
        SHELL_TIMEOUT,
        SHELL_CANCELLED,
        SHELL_PLACE,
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
        FENCE_MECH_UNFENCED,
        FENCE_MECH_OPTIONAL_NOTE,
        FENCE_MECH_UNAUTHORIZED,
        FENCE_MECH_UNAUTHORIZED_SERVICE,
        FENCE_MECH_SERVICE_BLOCKED,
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
        FENCE_GATE_MUTEX_FAILED,
        FENCE_GATE_WAIT_TIMEOUT,
        SHELL_PS_LOCATE_FAILED,
        SHELL_NO_SANDBOX,
        SHELL_WRITE_SCRIPT_FAILED,
        SHELL_CREATE_SCRIPT_FAILED,
        SHELL_CREATE_SCRIPT_EXHAUSTED,
        RESULT_TRUNCATED,
        RESULT_TRUNCATED_CONTEXT,
        RESULT_TRUNCATED_COMMAND,
        RESULT_TRUNCATED_READ,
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
