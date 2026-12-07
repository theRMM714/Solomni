//! 目的：台账的按条视图与按条处置——列清单、还原一条、撤一条、删一个 profile。
//! 管：把台账做成 Ledger/LedgerEntry 清单、单条快照还原、单条授权撤销、单条 profile 删除。
//! 不管：整份台账的收尾（release.rs 的 clean）与启动对账（reconcile.rs）。
//! 联动：按条处置入口与 confine/prep.rs 共用这些函数；ACE 读法在 acl.rs。

use super::super::*;
use super::super::{Ledger, LedgerEntry};
use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::detail::i18n::{Lang, render};
use std::path::{Path, PathBuf};

/// 读一个落点现在的样子：显式包 SID 允许 ACE + 如实记下的读不到 / 认不出。
/// 返回：ace_sids 是见到的显式包 SID；notes 是读不到 DACL 或认不出的条数（不静默吞）。
fn acl_facts(path: &Path) -> (Vec<String>, Vec<String>) {
    match acl_scan(path) {
        Ok(scan) => {
            let mut notes = Vec::new();
            if scan.unparsed > 0 {
                notes.push(render(
                    Lang::source(),
                    &Note::info(codes::FENCE_LEDGER_UNPARSED_ACES).arg("count", scan.unparsed),
                ));
            }
            (orphan_package_aces(path).unwrap_or_default(), notes)
        }
        Err(e) => (Vec::new(), vec![e]),
    }
}

/// 目的：列出台账现值——快照（路径 + 时间）、根外授权（SID / 路径 / 权限位）、容器 profile，
///   以及“当前实际 ACE 与台账对不对得上”的差异。
/// 约束：ACE 的读法只有一处（acl_scan / ace_parts / orphan_package_aces），此处不另写一套。
pub fn catalog(root: &Path) -> Ledger {
    // 列清单也要读一致性快照：写侧都在锁里，读侧不持锁可能读到写了一半的文件。
    // 没有台账就不建私有区、不加锁（只读场景不产生副作用）。
    let _lock = if record_path(root).exists() {
        match lock_ledger(root) {
            Ok(l) => Some(l),
            Err(e) => {
                return Ledger {
                    note: render(
                        Lang::source(),
                        &Note::error(codes::FENCE_LEDGER_LOCK_FAILED).arg("detail", e),
                    ),
                    entries: Vec::new(),
                };
            }
        }
    } else {
        None
    };
    let rec = load_record(root);
    if rec.is_empty() {
        return Ledger {
            note: render(Lang::source(), &Note::info(codes::FENCE_LEDGER_NO_RECORD)),
            entries: Vec::new(),
        };
    }
    let mut entries: Vec<LedgerEntry> = Vec::new();
    for snap in &rec.snapshots {
        let p = PathBuf::from(&snap.path);
        let exists = std::fs::symlink_metadata(&p).is_ok();
        let (ace_sids, notes) = if exists {
            acl_facts(&p)
        } else {
            (
                Vec::new(),
                vec![render(
                    Lang::source(),
                    &Note::info(codes::FENCE_LEDGER_PATH_ABSENT),
                )],
            )
        };
        entries.push(LedgerEntry {
            kind: "snapshot",
            sid: String::new(),
            path: snap.path.clone(),
            rights: None,
            at: snap.at,
            present: exists,
            owners: Vec::new(),
            ace_sids,
            notes,
        });
    }
    for grant in &rec.grants {
        let p = PathBuf::from(&grant.path);
        let exists = std::fs::symlink_metadata(&p).is_ok();
        let (ace_sids, mut notes) = if exists {
            acl_facts(&p)
        } else {
            (
                Vec::new(),
                vec![render(
                    Lang::source(),
                    &Note::info(codes::FENCE_LEDGER_PATH_ABSENT),
                )],
            )
        };
        // 差异：台账说授过这个 SID，盘上现在还挂着它的 ACE 吗（看**在不在场**，不看权限位够不够）。
        let mut present = false;
        if exists {
            match sid_from_string(&grant.sid) {
                Ok(sid) => {
                    present = has_any_ace_for(sid, &p);
                    free_sid(sid);
                }
                Err(e) => notes.push(e),
            }
            if !present {
                notes.push(render(
                    Lang::source(),
                    &Note::info(codes::FENCE_LEDGER_ACE_GONE),
                ));
            }
        }
        // 机器级授权的口径要说清：它跨会话复用、启动对账不回收，撤它得显式清或按条撤。
        if grant.scope == GrantScope::Machine {
            notes.push(render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_MACHINE_SCOPE),
            ));
        }
        entries.push(LedgerEntry {
            kind: "grant",
            sid: grant.sid.clone(),
            path: grant.path.clone(),
            rights: Some(grant.rights),
            at: grant.at,
            present,
            owners: grant.owners.clone(),
            ace_sids,
            notes,
        });
    }
    for prof in &rec.profiles {
        let present = profile_exists(&prof.name);
        let notes = if present {
            Vec::new()
        } else {
            vec![render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_PROFILE_ABSENT),
            )]
        };
        entries.push(LedgerEntry {
            kind: "profile",
            sid: String::new(),
            path: prof.name.clone(),
            rights: None,
            at: prof.at,
            present,
            owners: prof.owners.clone(),
            ace_sids: Vec::new(),
            notes,
        });
    }
    Ledger {
        note: String::new(),
        entries,
    }
}

/// 目的：按路径**只还原一条**快照（其余条目与整份 DACL 不受影响）。
/// 返回：还原成功的一句话（含“台账里已没有这条”这类如实说明）。
/// 错误：台账里没有该路径、路径不在了、写回被拒，都如实返回；失败时台账**不改**（供重试）。
pub fn restore_one(root: &Path, path: &Path) -> Result<String, String> {
    let _lock = lock_ledger(root)?;
    let mut rec = load_record(root);
    let key = path.to_string_lossy().into_owned();
    let Some(idx) = rec.snapshots.iter().position(|s| s.path == key) else {
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_RESTORE_NO_SNAPSHOT).arg("path", &key),
        ));
    };
    if std::fs::symlink_metadata(path).is_err() {
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_PATH_GONE).arg("path", &key),
        ));
    }
    restore_sd(path, &rec.snapshots[idx].bytes).map_err(|e| {
        render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_RESTORE_FAILED)
                .arg("path", &key)
                .arg("detail", e),
        )
    })?;
    rec.snapshots.remove(idx);
    // 整体还原会连该路径上所有我们写下的 ACE 一起撤掉：那些授权条目也一并销账。
    rec.grants.retain(|g| g.path != key);
    if let Err(e) = save_record(root, &rec) {
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_RESTORED_UPDATE_FAILED).arg("detail", e),
        ));
    }
    rec.drop_if_empty(root);
    Ok(render(
        Lang::source(),
        &Note::info(codes::FENCE_LEDGER_RESTORED).arg("path", &key),
    ))
}

/// 目的：按 **SID + 路径**只撤一条授权（其余条目不受影响）；**不在台账里也照撤**。
/// 返回：撤权结果的一句话（是否在台账里如实标注）；盘上本来就没有该 SID 的 ACE 时也如实说。
/// 错误：路径不在了、SID 不合法、写撤权后的 DACL 被拒，都如实返回；失败时台账不改动。
pub fn revoke_grant(root: &Path, sid_text: &str, path: &Path) -> Result<String, String> {
    let _lock = lock_ledger(root)?;
    let key = path.to_string_lossy().into_owned();
    if std::fs::symlink_metadata(path).is_err() {
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_PATH_GONE).arg("path", &key),
        ));
    }
    let sid = sid_from_string(sid_text)?;
    let present = has_any_ace_for(sid, path);
    let outcome = if present {
        revoke_one(sid, path, true)
    } else {
        Ok(())
    };
    free_sid(sid);
    outcome.map_err(|e| {
        render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_REVOKE_FAILED)
                .arg("sid", sid_text)
                .arg("path", &key)
                .arg("detail", e),
        )
    })?;
    // 台账里有这一条就按条删掉；没有就如实说它不在台账里（照样撤）。
    let mut rec = load_record(root);
    let had = rec
        .grants
        .iter()
        .any(|g| g.sid == sid_text && g.path == key);
    if had {
        rec.grants.retain(|g| !(g.sid == sid_text && g.path == key));
        // 该路径上再没有任何授权引用时，快照也一并销掉（没有可管理的 ACE 了）。
        if !rec.grants.iter().any(|g| g.path == key) {
            rec.snapshots.retain(|s| s.path != key);
        }
        if let Err(e) = save_record(root, &rec) {
            return Err(render(
                Lang::source(),
                &Note::error(codes::FENCE_LEDGER_REVOKED_UPDATE_FAILED).arg("detail", e),
            ));
        }
        rec.drop_if_empty(root);
    }
    Ok(match (present, had) {
        (true, true) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_REVOKED)
                .arg("sid", sid_text)
                .arg("path", &key),
        ),
        (true, false) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_REVOKED_ORPHAN)
                .arg("sid", sid_text)
                .arg("path", &key),
        ),
        (false, true) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_REVOKE_ACE_GONE)
                .arg("sid", sid_text)
                .arg("path", &key),
        ),
        (false, false) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_REVOKE_NOTHING)
                .arg("sid", sid_text)
                .arg("path", &key),
        ),
    })
}

/// 目的：按名**只删一个**容器 profile（连该容器的存储一起删）。
/// 返回：删除结果的一句话（是否在台账里如实标注）；盘上本来就没有这个 profile 时也如实说。
/// 错误：删除被拒时如实返回；失败时台账不改动。
pub fn remove_profile_one(root: &Path, name: &str) -> Result<String, String> {
    let _lock = lock_ledger(root)?;
    let existed = profile_exists(name);
    if existed && !delete_profile(name) {
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_PROFILE_UNDELETABLE).arg("name", name),
        ));
    }
    let mut rec = load_record(root);
    let had = rec.profiles.iter().any(|p| p.name == name);
    if had {
        rec.profiles.retain(|p| p.name != name);
        if let Err(e) = save_record(root, &rec) {
            return Err(render(
                Lang::source(),
                &Note::error(codes::FENCE_LEDGER_PROFILE_DELETED_UPDATE_FAILED).arg("detail", e),
            ));
        }
        rec.drop_if_empty(root);
    }
    Ok(match (existed, had) {
        (true, true) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_PROFILE_DELETED).arg("name", name),
        ),
        (true, false) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_PROFILE_DELETED_ORPHAN).arg("name", name),
        ),
        (false, true) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_PROFILE_GONE).arg("name", name),
        ),
        (false, false) => render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_PROFILE_NOTHING).arg("name", name),
        ),
    })
}
