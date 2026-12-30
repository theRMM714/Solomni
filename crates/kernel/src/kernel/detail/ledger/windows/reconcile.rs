//! 目的：启动对账——把盘上台账与本机实际权限项对一遍，回收该回收的、跳过判不了的。
//! 管：先备份台账，再分授权 / 快照 / profile 三段回收，并给出一份可读报告（跳过、保留、回收与错误）。
//! 不管：单条授权的建立（journal.rs）与单条人工处置（catalog.rs）。
//! 联动：入口是 --fence-reconcile（src/main.rs）；落盘与锁在 store.rs，判活在 liveness.rs。

use super::super::ReconcileReport;
use super::super::*;
use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::domain::render::render;
use std::path::{Path, PathBuf};

/// 目的：一次对账「要做什么」的清单——第一阶段在台账锁内定下，第二、三阶段在锁外 / 复锁后消费。
struct ReconcilePlan {
    /// 直接逐条撤 ACE 的授权（sid, path, recursive）；有快照兜底的授权不在这里。
    grants: Vec<(String, PathBuf, bool)>,
    /// 需要整体还原的快照（path, bytes）。
    snapshots: Vec<(PathBuf, Vec<u8>)>,
    /// 要删的 profile 名。
    profiles: Vec<String>,
    /// 销账候选：这次判定可回收的全部授权（含交给快照还原的）、快照与 profile 的身份。
    grant_keys: Vec<(String, String)>,
    snapshot_keys: Vec<String>,
    profile_keys: Vec<String>,
}

/// 目的：启动期对账——按台账回收"归属明确已死"的陈旧授权；无法判定的报告后跳过。
/// 约束：不问用户；只回收归属明确已死的条目（活着的不动）；失败保留台账供下次重试。
///   **不做**孤儿清扫（sweep_orphan_aces / sweep_profiles）——那两条无归属，会误伤在跑实例，只归手动 --fence-clean；
///   但会**报告**台账之外的按次 profile（按次调用后数量随调用增长），处置入口仍是手动。
///   锁序：台账锁只罩「读 + 分类 + 备份」与「销账」两段；撤 ACE、还原快照、删 profile 都在台账锁外，
///   删 profile 时另拿 profile 锁——两把锁不嵌套。销账时重新读盘复判，只销这次确实清过且仍可回收的条目。
pub fn reconcile(dir: &Path) -> ReconcileReport {
    let mut rep = ReconcileReport::default();
    // 第一阶段（持台账锁）：读台账、分类、备份，定下这次要回收哪些条目。
    let plan = {
        let _lock = match lock_ledger(dir) {
            Ok(l) => l,
            Err(e) => {
                rep.errors.push(e);
                return rep;
            }
        };
        let rec = load_record(dir);
        // 台账外的本程序 profile：只列出来（没有归属证明，自动删会误伤在跑实例）。
        match our_profile_names() {
            Ok(names) => {
                let known: Vec<String> = rec
                    .profiles
                    .iter()
                    .map(|p| p.name.to_ascii_lowercase())
                    .collect();
                rep.orphan_profiles = names
                    .into_iter()
                    .filter(|n| !known.contains(&n.to_ascii_lowercase()))
                    .collect();
            }
            Err(e) => rep.errors.push(render(
                &Note::error(codes::FENCE_LEDGER_LIST_PROFILES_FAILED).arg("detail", e),
            )),
        }
        if rec.is_empty() {
            rep.note = render(&Note::info(codes::FENCE_LEDGER_NO_RECORD));
            return rep;
        }
        // 归属分类：机器级授权一律 Keep（不撤 ACE、不还原其快照，计入 kept）；按次条目按归属集合判。
        let grant_state: Vec<OwnersState> = rec.grants.iter().map(entry_state).collect();
        let profile_state: Vec<OwnersState> = rec
            .profiles
            .iter()
            .map(|p| owners_state(&p.owners))
            .collect();
        // 快照：路径上只要还有一条"非可回收"的授权就保留；否则可回收（含没有任何授权引用的孤儿快照）。
        let snap_reclaim: Vec<bool> = rec
            .snapshots
            .iter()
            .map(|s| {
                !rec.grants
                    .iter()
                    .zip(&grant_state)
                    .any(|(g, st)| g.path == s.path && *st != OwnersState::Reclaim)
            })
            .collect();
        rep.skipped_unjudgeable = grant_state
            .iter()
            .filter(|s| **s == OwnersState::Unjudgeable)
            .count()
            + profile_state
                .iter()
                .filter(|s| **s == OwnersState::Unjudgeable)
                .count();
        rep.kept = grant_state
            .iter()
            .filter(|s| **s != OwnersState::Reclaim)
            .count()
            + snap_reclaim.iter().filter(|b| !**b).count()
            + profile_state
                .iter()
                .filter(|s| **s != OwnersState::Reclaim)
                .count();
        let to_do = grant_state.contains(&OwnersState::Reclaim)
            || profile_state.contains(&OwnersState::Reclaim)
            || snap_reclaim.iter().any(|b| *b);
        if !to_do {
            return rep;
        }
        // 清理前先备份整份台账（审计 + 想重跑/核对的依据）。
        match backup_record(dir) {
            Ok(p) => rep.backup = p.map(|x| x.to_string_lossy().into_owned()),
            Err(e) => rep.errors.push(render(
                &Note::error(codes::FENCE_LEDGER_BACKUP_FAILED_CONTINUE).arg("detail", e),
            )),
        }
        // ① 逐条撤"根外 / 同路径还有保留授权"的授权；根内且是最后一个归属的交给快照整体还原。
        let mut grants: Vec<(String, PathBuf, bool)> = Vec::new();
        for (g, st) in rec.grants.iter().zip(&grant_state) {
            if *st != OwnersState::Reclaim {
                continue;
            }
            let kept_here = rec
                .grants
                .iter()
                .zip(&grant_state)
                .any(|(o, st)| o.path == g.path && *st != OwnersState::Reclaim);
            let has_snap = rec.snapshots.iter().any(|s| s.path == g.path);
            if has_snap && !kept_here {
                continue; // 交给下面快照整体还原
            }
            grants.push((g.sid.clone(), PathBuf::from(&g.path), g.recursive));
        }
        // ② 需要还原的快照；③ 要删的 profile。
        let snapshots: Vec<(PathBuf, Vec<u8>)> = rec
            .snapshots
            .iter()
            .zip(&snap_reclaim)
            .filter(|(_, reclaim)| **reclaim)
            .map(|(s, _)| (PathBuf::from(&s.path), s.bytes.clone()))
            .collect();
        let profiles: Vec<String> = rec
            .profiles
            .iter()
            .zip(&profile_state)
            .filter(|(_, st)| **st == OwnersState::Reclaim)
            .map(|(p, _)| p.name.clone())
            .collect();
        let grant_keys = rec
            .grants
            .iter()
            .zip(&grant_state)
            .filter(|(_, st)| **st == OwnersState::Reclaim)
            .map(|(g, _)| (g.sid.clone(), g.path.clone()))
            .collect();
        let snapshot_keys = rec
            .snapshots
            .iter()
            .zip(&snap_reclaim)
            .filter(|(_, reclaim)| **reclaim)
            .map(|(s, _)| s.path.clone())
            .collect();
        let profile_keys = rec
            .profiles
            .iter()
            .zip(&profile_state)
            .filter(|(_, st)| **st == OwnersState::Reclaim)
            .map(|(p, _)| p.name.clone())
            .collect();
        ReconcilePlan {
            grants,
            snapshots,
            profiles,
            grant_keys,
            snapshot_keys,
            profile_keys,
        }
    };
    // 第二阶段（不持台账锁）：撤 ACE、还原快照、删 profile；慢动作不占台账锁，profile 删除各自拿 profile 锁。
    let mut errors: Vec<String> = Vec::new();
    for (sid, path, recursive) in &plan.grants {
        if std::fs::symlink_metadata(path).is_err() {
            // 路径不在了：ACE 跟着没了，销账即可。
            rep.reclaimed_grants += 1;
            continue;
        }
        match revoke_one_text(sid, path, *recursive) {
            Ok(()) => rep.reclaimed_grants += 1,
            Err(e) => errors.push(e),
        }
    }
    for (path, bytes) in &plan.snapshots {
        if std::fs::symlink_metadata(path).is_err() {
            rep.restored_snapshots += 1;
            continue;
        }
        match restore_sd(path, bytes) {
            Ok(()) => rep.restored_snapshots += 1,
            Err(e) => errors.push(e),
        }
    }
    for name in &plan.profiles {
        if !profile_exists(name) {
            rep.deleted_profiles += 1;
            continue;
        }
        match delete_profile(name) {
            Ok(true) => rep.deleted_profiles += 1,
            Ok(false) => errors.push(render(
                &Note::error(codes::FENCE_LEDGER_RECONCILE_PROFILE_FAILED).arg("name", name),
            )),
            Err(e) => errors.push(e),
        }
    }
    // 第三阶段（持台账锁）：全部成功才销账；重新读盘复判，只销「这次确实清过、且现在仍判可回收」的条目。
    if errors.is_empty() {
        match lock_ledger(dir) {
            Ok(_lock) => {
                let mut rec = load_record(dir);
                let grant_state: Vec<OwnersState> = rec.grants.iter().map(entry_state).collect();
                let profile_state: Vec<OwnersState> = rec
                    .profiles
                    .iter()
                    .map(|p| owners_state(&p.owners))
                    .collect();
                let snap_reclaim: Vec<bool> = rec
                    .snapshots
                    .iter()
                    .map(|s| {
                        !rec.grants
                            .iter()
                            .zip(&grant_state)
                            .any(|(g, st)| g.path == s.path && *st != OwnersState::Reclaim)
                    })
                    .collect();
                rec.grants = rec
                    .grants
                    .iter()
                    .zip(&grant_state)
                    .filter(|(g, st)| {
                        !(**st == OwnersState::Reclaim
                            && plan
                                .grant_keys
                                .iter()
                                .any(|(sid, path)| g.sid == *sid && g.path == *path))
                    })
                    .map(|(g, _)| g.clone())
                    .collect();
                rec.snapshots = rec
                    .snapshots
                    .iter()
                    .zip(&snap_reclaim)
                    .filter(|(s, reclaim)| !(**reclaim && plan.snapshot_keys.contains(&s.path)))
                    .map(|(s, _)| s.clone())
                    .collect();
                rec.profiles = rec
                    .profiles
                    .iter()
                    .zip(&profile_state)
                    .filter(|(p, st)| {
                        !(**st == OwnersState::Reclaim && plan.profile_keys.contains(&p.name))
                    })
                    .map(|(p, _)| p.clone())
                    .collect();
                if let Err(e) = save_record(dir, &rec) {
                    errors.push(render(
                        &Note::error(codes::FENCE_LEDGER_RECORD_UPDATE_FAILED).arg("detail", e),
                    ));
                } else {
                    rec.drop_if_empty(dir);
                }
            }
            Err(e) => errors.push(e),
        }
    }
    rep.errors.extend(errors);
    rep
}
