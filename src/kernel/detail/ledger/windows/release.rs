//! 目的：按台账收尾——把这次执行写下的授权撤掉，把根内文件的安全描述符还原。
//! 管：逐条精确撤权、整份台账的收尾、按会话租约释放与按条释放。
//! 不管：孤儿 profile 与残留 ACE 的清扫（sweep.rs），也不管按条人工处置的清单（catalog.rs）。
//! 联动：撤销经 acl.rs 的 revoke_one / restore_sd；盘上格式与锁在 store.rs；入口是 --fence-clean 与 confine.rs 的 release_by_lease。

use super::super::*;
use crate::kernel::contracts::fence::FencePlan;
use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::detail::i18n::{Lang, render};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Security::Isolation::DeleteAppContainerProfile;

/// 目的：按 SID 字符串撤一条 ACE（先转 PSID，用完即释放）。
pub(crate) fn revoke_one_text(sid_text: &str, path: &Path, recursive: bool) -> Result<(), String> {
    let sid = sid_from_string(sid_text)?;
    let r = revoke_one(sid, path, recursive);
    free_sid(sid);
    r
}

/// 目的：默认收尾——按台账撤掉**按次 / 会话**授权、删掉我们建过的容器 profile。
///   机器级（`scope=machine`）是跨会话复用的状态，默认保留：测试每轮调用不会反复重写祖先 ACE
///   （真机实测一次祖先链重算约 138 秒），机器级条目由 `--fence-clean` 的全量入口显式撤。
/// 返回：给用户看的一句话（清理了几条、删了几个 profile、保留了多少机器级授权）。
pub fn clean(root: &Path) -> Result<String, String> {
    clean_impl(root, false)
}

/// 目的：全量收尾——连 `scope=machine` 一起撤（`--fence-clean` 用；用户显式要求时才动机器级 ACL）。
pub fn clean_all(root: &Path) -> Result<String, String> {
    clean_impl(root, true)
}

fn clean_impl(root: &Path, include_machine: bool) -> Result<String, String> {
    // 锁只罩台账读取；慢的 ACL 还原 / 撤销与删 profile 全在锁外。
    let rec = {
        let _lock = lock_ledger(root)?;
        load_record(root)
    };
    if rec.is_empty() {
        return Ok(render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_NO_RECORD),
        ));
    }
    // 保留机器级条目时，带机器级授权的路径不能按快照整体还原（那会把机器级 ACE 一起抹掉）；
    // 这些路径上的按次 / 会话 ACE 改走逐条精确撤销，快照留给机器级条目显式撤除时用。
    let machine_paths: std::collections::HashSet<&str> = if include_machine {
        std::collections::HashSet::new()
    } else {
        rec.grants
            .iter()
            .filter(|g| g.scope == GrantScope::Machine)
            .map(|g| g.path.as_str())
            .collect()
    };
    let mut errors: Vec<String> = Vec::new();
    let mut restored = 0usize;
    let mut restored_paths: Vec<String> = Vec::new();
    // 根内路径整体还原原始安全描述符：被写坏的 DACL 只有这一条路能修回来。
    for snap in &rec.snapshots {
        if machine_paths.contains(snap.path.as_str()) {
            continue;
        }
        let p = PathBuf::from(&snap.path);
        if std::fs::symlink_metadata(&p).is_err() {
            continue;
        }
        match restore_sd(&p, &snap.bytes) {
            Ok(()) => {
                restored += 1;
                restored_paths.push(snap.path.clone());
            }
            Err(e) => errors.push(e),
        }
    }
    let mut removed = 0usize;
    let mut revoked: Vec<(String, String)> = Vec::new();
    for grant in &rec.grants {
        if grant.scope == GrantScope::Machine && !include_machine {
            continue;
        }
        // 没有机器级占用的路径已由快照整体还原，这里不再逐条撤（重复撤一个不存在的 ACE 没有意义）。
        if !machine_paths.contains(grant.path.as_str())
            && rec.snapshots.iter().any(|s| s.path == grant.path)
        {
            continue;
        }
        let sid = match sid_from_string(&grant.sid) {
            Ok(s) => s,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        let p = PathBuf::from(&grant.path);
        if std::fs::symlink_metadata(&p).is_ok() {
            match revoke_one(sid, &p, true) {
                Ok(()) => {
                    removed += 1;
                    revoked.push((grant.sid.clone(), grant.path.clone()));
                }
                Err(e) => errors.push(e),
            }
        }
        free_sid(sid);
    }
    let mut deleted = 0usize;
    let mut deleted_names: Vec<String> = Vec::new();
    for prof in &rec.profiles {
        let n: Vec<u16> = std::ffi::OsStr::new(&prof.name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hr = unsafe { DeleteAppContainerProfile(n.as_ptr()) };
        if hr >= 0 {
            deleted += 1;
            deleted_names.push(prof.name.clone());
        }
    }
    if !errors.is_empty() {
        // 还有没清掉的：台账保留，供下次重试（删了就等于把待办也删了）。
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_CLEAN_FAILED)
                .arg("errors", errors.join("；"))
                .arg("restored", restored)
                .arg("removed", removed)
                .arg("deleted", deleted),
        ));
    }
    // 清干净了才改台账：锁内按本次成功清单销账，删不掉本身就是没收干净，如实报错。
    let kept = {
        let _lock = lock_ledger(root)?;
        let mut rec = load_record(root);
        rec.grants.retain(|g| {
            if g.scope == GrantScope::Machine && !include_machine {
                return true; // 机器级默认保留
            }
            // 快照整体还原已经覆盖这条路径上的全部 ACE（有机器级占用的路径不会进 restored_paths）。
            if restored_paths.contains(&g.path) {
                return false;
            }
            !revoked
                .iter()
                .any(|(sid, path)| g.sid == *sid && g.path == *path)
        });
        // 先销授权再判快照：全量收尾把机器级条目撤掉后，它占着的快照也要一起销。
        for path in &restored_paths {
            if !rec
                .grants
                .iter()
                .any(|g| g.path == *path && g.scope == GrantScope::Machine)
            {
                rec.snapshots.retain(|s| s.path != *path);
            }
        }
        rec.profiles.retain(|p| !deleted_names.contains(&p.name));
        if rec.is_empty() {
            match std::fs::remove_file(record_path(root)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(render(
                        Lang::source(),
                        &Note::error(codes::FENCE_LEDGER_CLEAN_DROP_FAILED).arg("detail", e),
                    ));
                }
            }
            0
        } else {
            save_record(root, &rec).map_err(|e| {
                render(
                    Lang::source(),
                    &Note::error(codes::FENCE_LEDGER_UPDATE_FAILED).arg("detail", e),
                )
            })?;
            rec.grants
                .iter()
                .filter(|g| g.scope == GrantScope::Machine)
                .count()
        }
    };
    if include_machine {
        Ok(render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_CLEANED_ALL)
                .arg("restored", restored)
                .arg("removed", removed)
                .arg("deleted", deleted),
        ))
    } else {
        Ok(render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_CLEANED)
                .arg("restored", restored)
                .arg("removed", removed)
                .arg("deleted", deleted)
                .arg("kept", kept),
        ))
    }
}

/// 锁外要执行的收尾动作：锁内只摘归属、收集变空条目，慢的 ACL 与删 profile 全在锁外。
struct PlannedFinalize {
    sid: String,
    key: String,
    recursive: bool,
    /// 同一路径上还有别的 SID 的授权：只能精确撤自己这条，不能按快照整体还原。
    has_other: bool,
    /// 根内路径的原始安全描述符（快照）；有别的 SID 时不用。
    snapshot: Option<Vec<u8>>,
}

/// 目的：锁内摘归属 + 收集变空条目；不做任何 ACL 写、不删 profile（那些在锁外）。
/// 参数：sid = Some 时只动该 SID 的条目（强制释放）；None 时只动带此归属的条目（按租约释放）。
fn plan_release(
    rec: &mut GrantRecord,
    owner: &super::super::Owner,
    sid: Option<&str>,
) -> Vec<PlannedFinalize> {
    let mut picked: Vec<(String, String, bool)> = Vec::new();
    for g in rec.grants.iter_mut() {
        let selected = match sid {
            Some(want) => g.sid == want,
            None => g.owners.iter().any(|o| o == owner),
        };
        if !selected {
            continue;
        }
        // 先把本次归属撤掉；还有别的归属（活的、或判不了的）就留着给它用。
        g.owners.retain(|o| o != owner);
        if g.owners.is_empty() && !picked.iter().any(|(s, p, _)| *s == g.sid && *p == g.path) {
            picked.push((g.sid.clone(), g.path.clone(), g.recursive));
        }
    }
    picked
        .into_iter()
        .map(|(sid_text, key, recursive)| {
            let has_other = rec
                .grants
                .iter()
                .any(|g| g.path == key && g.sid != sid_text);
            let snapshot = if has_other {
                None
            } else {
                rec.snapshots
                    .iter()
                    .find(|s| s.path == key)
                    .map(|s| s.bytes.clone())
            };
            PlannedFinalize {
                sid: sid_text,
                key,
                recursive,
                has_other,
                snapshot,
            }
        })
        .collect()
}

/// 目的：锁外执行收尾：路径不在了就只销账；否则按快照整体还原（根内、无别的 SID）或精确撤自己的 ACE。
/// 返回：与 plans 一一对应的成功位；失败原因写进 errors，条目保留供下次重试。
fn execute_release(plans: &[PlannedFinalize], errors: &mut Vec<String>) -> Vec<bool> {
    plans
        .iter()
        .map(|p| {
            let path = PathBuf::from(&p.key);
            if std::fs::symlink_metadata(&path).is_err() {
                return true;
            }
            if !p.has_other
                && let Some(bytes) = &p.snapshot
            {
                return match restore_sd(&path, bytes) {
                    Ok(()) => true,
                    Err(e) => {
                        errors.push(e);
                        false
                    }
                };
            }
            match revoke_one_text(&p.sid, &path, p.recursive) {
                Ok(()) => true,
                Err(e) => {
                    errors.push(e);
                    false
                }
            }
        })
        .collect()
}

/// 目的：锁内按本次成功清单销账（复检仍无归属才删，避免误删并发新授的条目）。
/// 参数：had_record = 释放前台账是否存在；不存在就别凭空造一份。
fn commit_release(
    root: &Path,
    plans: &[PlannedFinalize],
    ok: &[bool],
    profiles: &[(String, bool)],
    had_record: bool,
) -> Result<(), String> {
    let _lock = lock_ledger(root)?;
    let mut rec = load_record(root);
    for (p, done) in plans.iter().zip(ok) {
        if !done {
            continue;
        }
        rec.grants
            .retain(|g| !(g.sid == p.sid && g.path == p.key && g.owners.is_empty()));
        if !p.has_other && !rec.grants.iter().any(|g| g.path == p.key) {
            rec.snapshots.retain(|s| s.path != p.key);
        }
    }
    for (name, done) in profiles {
        if *done {
            rec.profiles
                .retain(|p| !(p.name == *name && p.owners.is_empty()));
        }
    }
    if rec.is_empty() {
        rec.drop_if_empty(root);
    } else if had_record {
        save_record(root, &rec).map_err(|e| {
            render(
                Lang::source(),
                &Note::error(codes::FENCE_LEDGER_UPDATE_FAILED).arg("detail", e),
            )
        })?;
    }
    Ok(())
}

/// 目的：撤销一次会话的授权（会话删除时经 FenceHost 端口调用）。
/// 参数：spec 是该会话各席的围栏范围；root 是产品私有区（台账落点，也是产品根的锚）。
/// 约束：两阶段——锁内摘归属并落盘，锁外做 ACL，再锁内复检销账；慢的整树重算不占台账锁。
/// 错误：撤权、还原或台账更新失败时如实返回；失败条目留在台账里，供下次重试。
pub fn release_fence(spec: &FencePlan, root: &Path) -> Result<(), String> {
    let sid = container_sid(&container_name(spec))?;
    let sid_text = sid_to_string(sid);
    free_sid(sid);
    // 只撤**这个会话**的归属：同名 agent 的另一个会话持有另一份 lease，不能被一起撤掉。
    let mut owner = current_owner();
    owner.lease = spec.lease.clone();
    let had_record = record_path(root).exists();
    let plans = {
        let _lock = lock_ledger(root)?;
        let mut rec = load_record(root);
        let plans = plan_release(&mut rec, &owner, Some(&sid_text));
        if had_record {
            save_record(root, &rec).map_err(|e| {
                render(
                    Lang::source(),
                    &Note::error(codes::FENCE_LEDGER_UPDATE_FAILED).arg("detail", e),
                )
            })?;
        }
        plans
    };
    let mut errors: Vec<String> = Vec::new();
    let ok = execute_release(&plans, &mut errors);
    if let Err(e) = commit_release(root, &plans, &ok, &[], had_record) {
        errors.push(e);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

/// 目的：按**会话租约**撤销本进程为该会话写下的全部授权与 profile（会话改配 / 删除时调用）。
/// 约束：只撤"当前进程 + 该租约"的归属；同会话的其它进程、其它会话与工具链 baseline 都不受影响。
///   两阶段：锁内摘归属 / 收集变空的 profile，锁外做 ACL / 删 profile，再锁内复检销账。
pub fn release_by_lease(root: &Path, lease: &str) -> Result<(), String> {
    if lease.trim().is_empty() {
        return Err(render(
            Lang::source(),
            &Note::error(codes::FENCE_LEDGER_LEASE_REQUIRED),
        ));
    }
    let me = current_owner();
    let owner = super::super::Owner {
        pid: me.pid,
        start: me.start,
        lease: lease.to_string(),
    };
    let had_record = record_path(root).exists();
    let (plans, names) = {
        let _lock = lock_ledger(root)?;
        let mut rec = load_record(root);
        let plans = plan_release(&mut rec, &owner, None);
        // profile 与授权同生命周期：这个会话的归属走了、且没有别的归属，才删 profile。
        let mut names: Vec<String> = Vec::new();
        for p in rec.profiles.iter_mut() {
            if !p.owners.iter().any(|o| o == &owner) {
                continue;
            }
            p.owners.retain(|o| o != &owner);
            if p.owners.is_empty() {
                names.push(p.name.clone());
            }
        }
        names.sort();
        names.dedup();
        if had_record {
            save_record(root, &rec).map_err(|e| {
                render(
                    Lang::source(),
                    &Note::error(codes::FENCE_LEDGER_UPDATE_FAILED).arg("detail", e),
                )
            })?;
        }
        (plans, names)
    };
    let mut errors: Vec<String> = Vec::new();
    let ok = execute_release(&plans, &mut errors);
    // profile 删除也在锁外：删不掉就保留条目，下次重试。
    let profiles: Vec<(String, bool)> = names
        .into_iter()
        .map(|name| {
            let done = delete_profile(&name);
            if !done {
                errors.push(render(
                    Lang::source(),
                    &Note::error(codes::FENCE_LEDGER_PROFILE_DELETE_FAILED).arg("name", &name),
                ));
            }
            (name, done)
        })
        .collect();
    if let Err(e) = commit_release(root, &plans, &ok, &profiles, had_record) {
        errors.push(e);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}
