//! 目的：版本便利工具的行为：状态四参照、差异四范围、拉取重放不发布、外部采纳解阻、按路径恢复。
//! 管：work_status / work_diff / work_pull_branch / work_sync / work_restore 的用例级断言。
//! 不管：暂存与提交（stage.rs）、共享自动提交（shared.rs）；夹具（support.rs）。
//! 联动：docs/versions/README.md。

use crate::tests::workspace::support::*;
use crate::units::business::versions::api::{
    ChangeKind, DiffRequest, DiffScope, PullRequest, PushRequest,
};
use crate::units::business::workspace::ports::WorkspaceStore;

fn push_req(time: i64) -> PushRequest {
    PushRequest {
        message: String::new(),
        time,
        line: 0,
        accept_main_loss: Vec::new(),
    }
}

fn pull_req(time: i64) -> PullRequest {
    PullRequest {
        message: String::new(),
        time,
        line: 0,
    }
}

fn diff_req(scope: DiffScope) -> DiffRequest {
    DiffRequest {
        scope,
        paths: Vec::new(),
        commit: None,
    }
}

/// 目的：status 如实给出三段改动与 ahead/behind：暂存后未暂存清空，提交后领先，主线前进后落后。
#[test]
pub(crate) fn work_status_reports_staged_unstaged_untracked_and_position() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();

    let st = ws.work_status("w", "a", "w").unwrap();
    assert_eq!(st.head, st.branch, "刚检出的分支与主线同头");
    assert_eq!((st.ahead, st.behind), (0, 0));
    assert!(st.staged.is_empty() && st.unstaged.is_empty() && st.untracked.is_empty());

    store.write_under(&sb, "base.txt", b"changed").unwrap();
    store.write_under(&sb, "new.txt", b"new").unwrap();
    let st = ws.work_status("w", "a", "w").unwrap();
    assert_eq!(st.unstaged.len(), 1);
    assert_eq!(st.unstaged[0].path, "base.txt");
    assert_eq!(st.unstaged[0].kind, ChangeKind::Modify);
    assert_eq!(st.untracked, vec!["new.txt".to_string()]);

    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();
    let st = ws.work_status("w", "a", "w").unwrap();
    assert_eq!(st.staged.len(), 1, "暂存后计入 staged");
    assert!(st.unstaged.is_empty(), "沙箱与暂存一致就没有未暂存改动");

    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "c1", 2))
        .unwrap();
    let st = ws.work_status("w", "a", "w").unwrap();
    assert!(st.staged.is_empty());
    assert_eq!(st.ahead, 1);
    ws.work_commit_user("w", "main.txt", b"m", 3, 0).unwrap();
    let st = ws.work_status("w", "a", "w").unwrap();
    assert_eq!((st.ahead, st.behind), (1, 1));
}

/// 目的：diff 四个范围各给对应差异；文本渲染带 +/- 行；paths 过滤生效。
#[test]
pub(crate) fn work_diff_scopes_render_text_changes() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_commit_user("w", "f.txt", b"v1\n", 1, 0).unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    store.write_under(&sb, "f.txt", b"v2\nextra\n").unwrap();

    let working = ws
        .work_diff("w", "a", "w", &diff_req(DiffScope::Working))
        .unwrap();
    assert_eq!(working.total, 1);
    let e = &working.entries[0];
    assert_eq!(e.kind, ChangeKind::Modify);
    let d = e.diff.as_deref().unwrap();
    assert!(
        d.contains("-v1") && d.contains("+v2") && d.contains("+extra"),
        "{d}"
    );

    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    let staged = ws
        .work_diff("w", "a", "w", &diff_req(DiffScope::Staged))
        .unwrap();
    assert_eq!(staged.total, 1);
    let working = ws
        .work_diff("w", "a", "w", &diff_req(DiffScope::Working))
        .unwrap();
    assert_eq!(working.total, 0, "暂存后工作副本与参照一致");

    let report = ws
        .work_commit_staged("w", "a", "w", &commit_req(&[], &[], "c1", 2))
        .unwrap();
    let branch = ws
        .work_diff("w", "a", "w", &diff_req(DiffScope::Branch))
        .unwrap();
    assert_eq!(branch.total, 1, "分支对 main 的净差异");
    let mut req = diff_req(DiffScope::Commit);
    req.commit = Some(report.id);
    let commit = ws.work_diff("w", "a", "w", &req).unwrap();
    assert_eq!(commit.total, 1);
    let mut req = diff_req(DiffScope::Working);
    req.paths = vec!["别的路径".to_string()];
    assert_eq!(ws.work_diff("w", "a", "w", &req).unwrap().total, 0);
}

/// 目的：pull 把分支重放到最新主线但不发布：main 与共享区不动，沙箱拿到主线新文件，本地改动保留。
#[test]
pub(crate) fn work_pull_rebases_branch_without_publishing() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    store.write_under(&shared, "base.txt", b"base").unwrap();
    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();
    store.write_under(&sb, "base.txt", b"mine").unwrap();
    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "c1", 2))
        .unwrap();
    ws.work_commit_user("w", "main-new.txt", b"m", 3, 0)
        .unwrap();
    let main_before = ws.work_head("w").unwrap();

    let pulled = ws.work_pull_branch("w", "a", "w", &pull_req(4)).unwrap();
    assert_eq!(pulled.replayed, 1);
    assert!(!pulled.aligned);
    assert_eq!(ws.work_head("w").unwrap(), main_before, "pull 不动主线");
    assert_eq!(
        store.read_under(&shared, "base.txt").unwrap().as_deref(),
        Some(&b"base"[..]),
        "共享区不发布"
    );
    assert_eq!(
        store.read_under(&sb, "main-new.txt").unwrap().as_deref(),
        Some(&b"m"[..]),
        "沙箱快进主线新文件"
    );
    assert_eq!(
        store.read_under(&sb, "base.txt").unwrap().as_deref(),
        Some(&b"mine"[..]),
        "本地改动保留"
    );
    let st = ws.work_status("w", "a", "w").unwrap();
    assert_eq!((st.ahead, st.behind), (1, 0));

    let pushed = ws.work_push_branch("w", "a", "w", &push_req(5)).unwrap();
    assert!(pushed.commit.is_some(), "拉取后推送照常发布");
}

/// 目的：pull 冲突复用推送的暂停态：冲突标记进沙箱，status 报冲突态，续做走 work_add → work_push。
#[test]
pub(crate) fn work_pull_conflict_pauses_and_push_continues() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_commit_user("w", "f.txt", b"base\n", 1, 0).unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    store.write_under(&sb, "f.txt", b"mine\n").unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "c1", 2))
        .unwrap();
    ws.work_commit_user("w", "f.txt", b"theirs\n", 3, 0)
        .unwrap();

    let err = ws
        .work_pull_branch("w", "a", "w", &pull_req(4))
        .unwrap_err();
    assert!(err.contains("f.txt"), "{err}");
    let body = String::from_utf8(store.read_under(&sb, "f.txt").unwrap().unwrap()).unwrap();
    assert!(
        body.contains("<<<<<<< main") && body.contains(">>>>>>> session"),
        "{body}"
    );
    let st = ws.work_status("w", "a", "w").unwrap();
    assert!(st.rebase.is_some(), "status 报冲突态");
    let err = ws
        .work_pull_branch("w", "a", "w", &pull_req(5))
        .unwrap_err();
    assert!(err.contains("冲突态"), "{err}");

    store.write_under(&sb, "f.txt", b"theirs\nmine\n").unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    let pushed = ws.work_push_branch("w", "a", "w", &push_req(6)).unwrap();
    assert!(pushed.commit.is_some());
    assert!(ws.work_status("w", "a", "w").unwrap().rebase.is_none());
}

/// 目的：有未提交暂存改动时 pull 拒绝；纯落后的分支 pull 直接快进到主线头。
#[test]
pub(crate) fn work_pull_refuses_staged_and_fast_forwards_pure_behind() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string(), "b".to_string()])
        .unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let sb_b = sandbox_of(&ws, "w", "b");
    ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();
    // 另一条会话（独立会话 id）：只检出、没有自己的提交。
    ws.work_add("w", "b", "w-b", &["base.txt".to_string()])
        .unwrap();
    store.write_under(&sb, "base.txt", b"mine").unwrap();
    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "c1", 2))
        .unwrap();
    ws.work_commit_user("w", "other.txt", b"o", 3, 0).unwrap();
    store.write_under(&sb, "base.txt", b"again").unwrap();
    ws.work_add("w", "a", "w", &["base.txt".to_string()])
        .unwrap();
    let err = ws
        .work_pull_branch("w", "a", "w", &pull_req(4))
        .unwrap_err();
    assert!(err.contains("未提交的暂存改动"), "{err}");

    // b 纯落后 → 快进到主线头，沙箱拿到主线新文件。
    let pulled = ws.work_pull_branch("w", "b", "w-b", &pull_req(5)).unwrap();
    assert_eq!(pulled.replayed, 0);
    assert!(!pulled.aligned);
    assert_eq!(pulled.branch, ws.work_head("w").unwrap());
    assert_eq!(
        store.read_under(&sb_b, "other.txt").unwrap().as_deref(),
        Some(&b"o"[..]),
        "沙箱检出主线新文件"
    );
}

/// 目的：work_sync 把共享区磁盘改动采纳成 author=external 的主线提交；再同步无改动。
#[test]
pub(crate) fn work_sync_adopts_external_changes_as_main_commit() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let shared = shared_of(&ws, "w");
    ws.work_commit_user("w", "f.txt", b"base", 1, 0).unwrap();
    store.write_under(&shared, "ext.txt", b"external").unwrap();
    let synced = ws.work_sync("w", &[], 2).unwrap();
    let id = synced.commit.expect("有外部改动要采纳");
    let view = ws.work_commit_view("w", id).unwrap();
    assert_eq!(view.author, "external");
    assert!(
        view.changes
            .iter()
            .any(|c| c.path == "ext.txt" && c.kind == ChangeKind::Add)
    );
    assert_eq!(ws.work_head("w").unwrap(), Some(id));
    assert!(
        ws.work_sync("w", &[], 3).unwrap().commit.is_none(),
        "再同步没有改动"
    );
}

/// 目的：外部工作区的外部改动先拒推送；work_sync 采纳后推送不再因外部改动被拒（冲突照常手解）。
#[test]
pub(crate) fn work_sync_unblocks_external_push() {
    let (ws, dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let shared = shared_of(&ws, "w");
    // 把同一落点标成外部根：替身的 write_work 与 workstore 是两套键空间，两侧都种同一份内容。
    let top = dirs.read("w").unwrap();
    dirs.write(&crate::units::business::workspace::api::WorkspaceTop {
        root: Some(shared.clone()),
        ..top
    })
    .unwrap();
    assert!(ws.is_external("w"));
    ws.work_commit_user("w", "f.txt", b"base\n", 1, 0).unwrap();
    store.write_under(&shared, "f.txt", b"base\n").unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    store.write_under(&sb, "f.txt", b"mine\n").unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "c1", 2))
        .unwrap();

    store.write_under(&shared, "f.txt", b"external\n").unwrap();
    let err = ws
        .work_push_branch("w", "a", "w", &push_req(3))
        .unwrap_err();
    assert!(err.contains("工作区被外部改动"), "{err}");
    let st = ws.work_status("w", "a", "w").unwrap();
    assert!(st.external_dirty.iter().any(|p| p == "f.txt"));

    let synced = ws.work_sync("w", &[], 4).unwrap();
    assert!(synced.commit.is_some());
    assert!(
        ws.work_status("w", "a", "w")
            .unwrap()
            .external_dirty
            .is_empty()
    );
    // 采纳后推送不再因外部改动被拒；双方都改了 f.txt，进入冲突暂停态。
    let err = ws
        .work_push_branch("w", "a", "w", &push_req(5))
        .unwrap_err();
    assert!(err.contains("冲突"), "{err}");
    store
        .write_under(&sb, "f.txt", b"external\nmine\n")
        .unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    let pushed = ws.work_push_branch("w", "a", "w", &push_req(6)).unwrap();
    assert!(pushed.commit.is_some());
}

/// 目的：restore 只动沙箱：恢复分支头版本；未跟踪路径整次拒绝；暂存区不受影响；冲突态拒绝。
#[test]
pub(crate) fn work_restore_discards_working_changes_only() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_commit_user("w", "f.txt", b"base", 1, 0).unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    store.write_under(&sb, "f.txt", b"dirty").unwrap();
    store.write_under(&sb, "unt.txt", b"u").unwrap();

    let err = ws
        .work_restore("w", "a", "w", &["unt.txt".to_string()])
        .unwrap_err();
    assert!(err.contains("不在会话分支里"), "{err}");
    let r = ws
        .work_restore("w", "a", "w", &["f.txt".to_string()])
        .unwrap();
    assert_eq!(r.restored, vec!["f.txt".to_string()]);
    assert_eq!(
        store.read_under(&sb, "f.txt").unwrap().as_deref(),
        Some(&b"base"[..])
    );
    let r = ws
        .work_restore("w", "a", "w", &["f.txt".to_string()])
        .unwrap();
    assert_eq!(r.unchanged, 1);

    // 暂存改动不受 restore 影响。
    store.write_under(&sb, "f.txt", b"staged-version").unwrap();
    ws.work_add("w", "a", "w", &["f.txt".to_string()]).unwrap();
    store.write_under(&sb, "f.txt", b"dirty-again").unwrap();
    ws.work_restore("w", "a", "w", &["f.txt".to_string()])
        .unwrap();
    let st = ws.work_status("w", "a", "w").unwrap();
    assert_eq!(st.staged.len(), 1, "暂存区还在");
}
