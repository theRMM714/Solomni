//! 目的：围栏授权台账的跨平台形状与按条回收入口——一次执行动过哪些本机权限项，收尾时据此精确撤销。
//! 管：Owner / ReconcileReport / Ledger 形状，对账、台账读取、按路径或 SID 精确还原、全量回收；Windows 的盘上格式在 `ledger/windows/`。
//! 不管：ACL 怎么读写与还原（在 `acl`）、容器 SID 怎么派生（在 `container`）、一次围栏准备（在 `confine`）、启动流程（在根）。
//! 联动：启动对账由 `src/main.rs` 与 `src/guard.rs` 调用；`confine` 的 prepare_fence 写账、release_by_lease 按账收尾。

use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::domain::render::render;

mod admin;
#[cfg(windows)]
mod windows;

/// 目的：ACL 的那批符号——台账的 Windows 实现要按它读现值、撤权、还原快照。
/// 约束：本机权限项只在 Windows 上存在，其它平台没有可转出的 ACL 符号（转出即空导入）。
#[cfg(windows)]
pub(crate) use crate::kernel::detail::acl::*;
/// 目的：Windows 台账实现（盘上格式、日志、对账、回收）——只在 Windows 上存在；`confine` 的机器级预授按它读写。
#[cfg(windows)]
pub(crate) use windows::*;

/// 目的：启动期对账——按台账回收"归属明确已死"的陈旧授权；无法判定的报告后跳过（启动与 `--fence-reconcile` 共用）。
/// 约束：只有 Windows 写本机权限项；其它平台没有台账，如实返回空报告。
pub fn reconcile(dir: &std::path::Path) -> ReconcileReport {
    admin::reconcile(dir)
}

/// 目的：孤儿授权清扫：按容器 SID 族在产品根内撤掉台账之外的残留 ACE（--fence-clean 用）。
///   只有 Windows 写本机 ACL，其它平台没有这一步（而不是"存在但空转"）。
pub fn sweep_orphan_aces(root: &std::path::Path) -> Result<usize, String> {
    admin::sweep_orphan_aces(root)
}

/// 目的：台账条目的归属——哪个进程还需要这条授权（pid + 进程创建时刻，防 PID 复用）。
/// 约束：跨平台只承载数据；活性判定与写盘都在 Windows 后端（其它平台没有持久授权，也就没有归属）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Owner {
    /// 目的：归属的进程号（缺省 = 0，判不了，按"无法判定"处理，不主动回收）。
    #[serde(default)]
    pub pid: u32,
    /// 目的：进程创建时刻（Windows FILETIME，自 1601 起的 100ns；0 = 读不到，按"无法判定"处理）。
    #[serde(default)]
    pub start: u64,
    /// 目的：会话租约（会话 id；空 = 无会话，例如探针或未绑定租约的授权）。同一进程里同名 agent 的多个会话靠它区分。
    #[serde(default)]
    pub lease: String,
}

/// 目的：一次启动对账的结果（如实交代回收了什么、跳过了什么、哪里失败）。
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ReconcileReport {
    /// 目的：一句如实说明（没有台账 / 本平台不留权限项）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub reclaimed_grants: usize,
    pub restored_snapshots: usize,
    pub deleted_profiles: usize,
    /// 目的：保留的条目数。
    pub kept: usize,
    /// 目的：没有归属或归属判不了、报告后跳过的条目数。
    pub skipped_unjudgeable: usize,
    /// 目的：本次回收前的台账备份（展示用；没有备份时为空）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    /// 目的：没清掉的部分（失败保留供下次重试）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    /// 目的：**台账之外**的本程序容器 profile（只报告，不自动删——没有归属证明，删了会误伤在跑实例）。
    /// 约束：按次 profile 之后数量随调用增长；处置入口是手动的 `--fence-clean`。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orphan_profiles: Vec<String>,
}

impl ReconcileReport {
    /// 目的：这次对账有没有"值得说的"（真回收了、跳过了、或失败了）——没有就保持安静，不刷启动日志。
    pub fn has_activity(&self) -> bool {
        self.reclaimed_grants > 0
            || self.restored_snapshots > 0
            || self.deleted_profiles > 0
            || self.skipped_unjudgeable > 0
            || !self.errors.is_empty()
            || !self.orphan_profiles.is_empty()
    }

    /// 目的：台账外 profile 的一句提示（没有就空串）；只报告，不在这里删。
    fn orphan_note(&self) -> String {
        if self.orphan_profiles.is_empty() {
            String::new()
        } else {
            render(
                &Note::info(codes::FENCE_LEDGER_ORPHAN_PROFILES)
                    .arg("count", self.orphan_profiles.len()),
            )
        }
    }

    /// 目的：一行如实摘要（启动打印与手动入口共用）。
    pub fn summary(&self) -> String {
        if !self.errors.is_empty() {
            let skipped = if self.skipped_unjudgeable > 0 {
                render(
                    &Note::info(codes::FENCE_LEDGER_SKIPPED_SUFFIX)
                        .arg("count", self.skipped_unjudgeable),
                )
            } else {
                String::new()
            };
            return render(
                &Note::error(codes::FENCE_LEDGER_RECONCILE_FAILED)
                    .arg("errors", self.errors.join("；"))
                    .arg("restored", self.restored_snapshots)
                    .arg("reclaimed", self.reclaimed_grants)
                    .arg("deleted", self.deleted_profiles)
                    .arg("suffix", skipped)
                    .arg("orphan", self.orphan_note()),
            );
        }
        if !self.note.is_empty() {
            return render(
                &Note::info(codes::FENCE_LEDGER_RECONCILE_NOTE)
                    .arg("note", &self.note)
                    .arg("orphan", self.orphan_note()),
            );
        }
        if self.reclaimed_grants == 0 && self.restored_snapshots == 0 && self.deleted_profiles == 0
        {
            let base = if self.skipped_unjudgeable > 0 {
                render(
                    &Note::info(codes::FENCE_LEDGER_RECONCILE_UNJUDGEABLE)
                        .arg("count", self.skipped_unjudgeable),
                )
            } else {
                render(&Note::info(codes::FENCE_LEDGER_RECONCILE_NOTHING))
            };
            return render(
                &Note::info(codes::FENCE_LEDGER_RECONCILE_NOTE)
                    .arg("note", base)
                    .arg("orphan", self.orphan_note()),
            );
        }
        render(
            &Note::info(codes::FENCE_LEDGER_RECONCILE_DONE)
                .arg("restored", self.restored_snapshots)
                .arg("reclaimed", self.reclaimed_grants)
                .arg("deleted", self.deleted_profiles)
                .arg("kept", self.kept)
                .arg(
                    "suffix",
                    if self.skipped_unjudgeable > 0 {
                        render(
                            &Note::info(codes::FENCE_LEDGER_SKIPPED_PAREN)
                                .arg("count", self.skipped_unjudgeable),
                        )
                    } else {
                        String::new()
                    },
                )
                .arg("orphan", self.orphan_note()),
        )
    }
}

/// 目的：台账现值里的**一条**（机器可读，与平台无关的形状）：哪一类、谁、哪个路径、什么权限、什么时候记的。
/// 约束：present = 这一条现在还在不在（路径在不在、ACE 还在不在、profile 还在不在）；
///   owners = 还需要这条授权的进程；ace_sids = 该路径上**现在**看得到的显式包 SID 允许 ACE；
///   notes = 读不到 DACL、认不出布局、路径不在这类如实记下的事实。
#[derive(Debug, serde::Serialize)]
pub struct LedgerEntry {
    /// 目的：这一条属于哪一类——snapshot（根内快照）/ grant（授权）/ profile（容器 profile）。
    pub kind: &'static str,
    /// 目的：授给谁（只有 grant 有；其余为空串）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sid: String,
    /// 目的：哪个路径（profile 条目里是 profile 名，其余是路径）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// 目的：权限位（只有 grant 有）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rights: Option<u32>,
    /// 目的：记录时刻（Unix 秒）。
    pub at: u64,
    /// 目的：这一条现在还在不在。
    pub present: bool,
    /// 目的：还需要这条授权的归属（快照没有归属：它的去留由该路径上的授权条目派生）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<Owner>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ace_sids: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// 目的：台账现值（机器可读的数字面）：条目清单 + 一句如实说明。
#[derive(Debug, serde::Serialize)]
pub struct Ledger {
    /// 目的：一句如实说明（没有台账 / 本平台不留权限项）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub entries: Vec<LedgerEntry>,
}

/// 目的：台账现值（清单 + "当前实际 ACE 与台账对不对得上"的差异）。
/// 约束：只有 Windows 写本机权限项，所以台账只在 Windows 上有内容；其它平台如实说"本平台不留权限项"。
pub fn ledger(dir: &std::path::Path) -> Ledger {
    admin::ledger(dir)
}

/// 目的：按路径**只还原一条**快照（其余条目与整份 DACL 不受影响）。
/// 错误：台账里没有该路径、路径不在了、写回被拒都如实返回；失败时台账不改（供重试）。
pub fn restore_one(dir: &std::path::Path, path: &std::path::Path) -> Result<String, String> {
    admin::restore_one(dir, path)
}

/// 目的：按 **SID + 路径**只撤一条授权（其余条目不受影响）；**不在台账里也照撤**（台账外残留走这条）。
/// 错误：路径不在了、SID 不合法、写撤权后的 DACL 被拒都如实返回；失败时台账不改动。
pub fn revoke_grant(
    dir: &std::path::Path,
    sid: &str,
    path: &std::path::Path,
) -> Result<String, String> {
    admin::revoke_grant(dir, sid, path)
}

/// 目的：按名**只删一个**容器 profile（连该容器的存储一起删）。
/// 错误：删除被拒时如实返回；失败时台账不改动。
pub fn remove_profile_one(dir: &std::path::Path, name: &str) -> Result<String, String> {
    admin::remove_profile_one(dir, name)
}

/// 目的：按会话租约撤 ACE、删 profile（会话改配 / 删除时由围栏适配器调用）。
pub fn release_by_lease(dir: &std::path::Path, lease: &str) -> Result<(), String> {
    admin::release_by_lease(dir, lease)
}

/// 目的：一次**一次性调用**的收尾——撤它自己的 ACE、删它的按次 profile、删 `private/Packages/<名字>` 空壳。
pub fn release_call(
    spec: &crate::kernel::contracts::fence::FencePlan,
    dir: &std::path::Path,
) -> Result<(), String> {
    admin::release_call(spec, dir)
}

/// 目的：扫掉本程序建过的整族容器 profile：台账只记"我们知道写过什么"，而 profile 可能来自没有台账的路径
///   （探针、夹具的台账被删、进程被杀）。名字前缀是本程序独有的，所以按它扫。返回扫掉的个数。
pub fn sweep_profiles() -> Result<usize, String> {
    admin::sweep_profiles()
}

/// 目的：按本根台账收尾：撤按次 / 会话授权、还原根内快照、删本根记过的 profile。
/// 约束：不扫全机 profile，不动机器级授权；夹具与单测收尾用 `--fence-clean-local`。
pub fn clean(dir: &std::path::Path) -> Result<String, String> {
    admin::clean(dir)
}

/// 目的：全量回收：连机器级授权一起撤（`--fence-clean` 用）。
pub fn clean_all(dir: &std::path::Path) -> Result<String, String> {
    admin::clean_all(dir)
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn reconcile_report_activity_covers_each_source() {
        assert!(!ReconcileReport::default().has_activity());
        assert!(
            ReconcileReport {
                reclaimed_grants: 1,
                ..Default::default()
            }
            .has_activity()
        );
        assert!(
            ReconcileReport {
                restored_snapshots: 1,
                ..Default::default()
            }
            .has_activity()
        );
        assert!(
            ReconcileReport {
                deleted_profiles: 1,
                ..Default::default()
            }
            .has_activity()
        );
        assert!(
            ReconcileReport {
                skipped_unjudgeable: 1,
                ..Default::default()
            }
            .has_activity()
        );
        assert!(
            ReconcileReport {
                errors: vec!["x".to_string()],
                ..Default::default()
            }
            .has_activity()
        );
        assert!(
            ReconcileReport {
                orphan_profiles: vec!["p".to_string()],
                ..Default::default()
            }
            .has_activity()
        );
    }

    #[test]
    fn reconcile_summary_does_not_invent_skipped_text_for_zero() {
        let done = ReconcileReport {
            reclaimed_grants: 1,
            ..Default::default()
        };
        let text = done.summary();
        assert!(text.contains("fence.ledger.reconcile-done"), "{text}");
        assert!(
            !text.contains("fence.ledger.skipped-paren"),
            "skipped=0 时不该拼出 skipped-paren：{text}"
        );
        let failed = ReconcileReport {
            errors: vec!["写回被拒".to_string()],
            ..Default::default()
        };
        let text = failed.summary();
        assert!(text.contains("fence.ledger.reconcile-failed"), "{text}");
        assert!(
            !text.contains("fence.ledger.skipped-suffix"),
            "skipped=0 时不该拼出 skipped-suffix：{text}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_clean_reports_the_platform_note() {
        let noop = std::path::Path::new("unused");
        let text = clean(noop).expect("非 Windows 的 clean 也是 Ok");
        assert!(text.contains("fence.ledger.other-no-clean"), "{text}");
        let text = clean_all(noop).expect("非 Windows 的 clean_all 也是 Ok");
        assert!(text.contains("fence.ledger.other-no-clean"), "{text}");
    }
}
