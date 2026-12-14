//! 目的：显式暂存与暂存提交：`work_add` 把工作副本路径放进暂存区，`work_commit` 只提交暂存改动。
//! 管：新增/修改/删除的暂存、没有暂存时拒绝、工具收口。
//! 不管：推送合并与冲突（`work/commit.rs` / `work/push.rs`）；自动存档（`shared.rs`）。
//! 联动：`docs/versions/README.md`。

use crate::tests::workspace::support::*;

/// 目的：`work_add` 暂存工作副本内容，`work_commit_staged` 只按暂存区写工作线；没暂存的改动不提交。
#[test]
pub(crate) fn work_add_and_commit_staged_record_only_staged_changes() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    store.write_under(&sb, "a.txt", b"v1").unwrap();

    let added = ws.work_add("w", "a", "w", &["a.txt".to_string()]).unwrap();
    assert_eq!(added.staged, vec!["a.txt"]);
    let report = ws
        .work_commit_staged("w", "a", "w", &commit_req(&[], &[], "v1", 1))
        .unwrap();
    let view = ws.work_commit_view("w", report.id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].path, "a.txt");
    assert_eq!(
        view.changes[0].kind,
        crate::units::business::versions::api::ChangeKind::Add
    );
    assert_eq!(ws.work_head("w").unwrap(), None, "工作线提交不进主线");

    // 没有新的暂存改动：再提交就拒绝，即使工作副本里又改了文件。
    store.write_under(&sb, "a.txt", b"v2").unwrap();
    let err = ws
        .work_commit_staged("w", "a", "w", &commit_req(&[], &[], "v2", 2))
        .unwrap_err();
    assert!(err.contains("没有暂存的改动"), "{err}");

    let added = ws.work_add("w", "a", "w", &["a.txt".to_string()]).unwrap();
    assert_eq!(added.staged, vec!["a.txt"]);
    let report = ws
        .work_commit_staged("w", "a", "w", &commit_req(&[], &[], "v2", 2))
        .unwrap();
    let view = ws.work_commit_view("w", report.id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(
        view.changes[0].kind,
        crate::units::business::versions::api::ChangeKind::Modify
    );

    let pushed = ws
        .work_push_branch(
            "w",
            "a",
            "w",
            &crate::units::business::versions::api::PushRequest {
                message: "v2".to_string(),
                time: 3,
                line: 3,
            },
        )
        .unwrap();
    assert!(pushed.commit.is_some());
    assert_eq!(
        store.read_under(&shared, "a.txt").unwrap().as_deref(),
        Some(&b"v2"[..])
    );
    assert_eq!(ws.work_head("w").unwrap(), pushed.commit);
}

/// 目的：工作副本里删掉、已在工作线里的路径，`work_add` 暂存为删除；提交记录为 Delete。
#[test]
pub(crate) fn work_add_stages_deletion_through_missing_working_file() {
    use crate::units::business::versions::ports::WorkStore;
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    store.write_under(&sb, "a.txt", b"v1").unwrap();
    ws.work_add("w", "a", "w", &["a.txt".to_string()]).unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "v1", 1))
        .unwrap();

    store.remove_under(&sb, "a.txt").unwrap();
    let added = ws.work_add("w", "a", "w", &["a.txt".to_string()]).unwrap();
    assert_eq!(added.deleted, vec!["a.txt"]);
    let report = ws
        .work_commit_staged("w", "a", "w", &commit_req(&[], &[], "删掉", 2))
        .unwrap();
    let view = ws.work_commit_view("w", report.id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(
        view.changes[0].kind,
        crate::units::business::versions::api::ChangeKind::Delete
    );

    let err = ws
        .work_add("w", "a", "w", &["没有这个文件".to_string()])
        .unwrap_err();
    assert!(err.contains("沙箱里没有这个路径"), "{err}");
}
/// 目的：推送冲突时 main 与工作线都不动；agent 手动改工作副本、`work_add` 暂存冲突路径后重推，主线拿到解决结果。
#[test]
pub(crate) fn work_push_conflict_stays_clean_until_agent_stages_the_resolution() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let base = ws.work_commit_user("w", "note.md", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");

    // a 首次 work_add 时检出 main：工作线从 base 建起。
    ws.work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    assert_eq!(
        store.read_under(&sb, "note.md").unwrap().as_deref(),
        Some(&b"base"[..])
    );
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "mine", 2))
        .unwrap();

    // main 在分叉点之后继续前进，同一路径变成冲突。
    let main = ws
        .work_commit_user("w", "note.md", b"theirs", 3, 0)
        .unwrap();
    assert!(main > base);
    let err = ws
        .work_push_branch(
            "w",
            "a",
            "w",
            &crate::units::business::versions::api::PushRequest {
                message: "推送".to_string(),
                time: 4,
                line: 4,
            },
        )
        .unwrap_err();
    assert!(err.contains("note.md") && err.contains("work_add"), "{err}");
    assert_eq!(ws.work_head("w").unwrap(), Some(main), "冲突时 main 不动");

    // 手动解决：改工作副本、work_add 暂存冲突路径、重推成功。
    store.write_under(&sb, "note.md", b"resolved").unwrap();
    let added = ws
        .work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    assert_eq!(added.staged, vec!["note.md"]);
    let pushed = ws
        .work_push_branch(
            "w",
            "a",
            "w",
            &crate::units::business::versions::api::PushRequest {
                message: "解决冲突并推送".to_string(),
                time: 5,
                line: 5,
            },
        )
        .unwrap();
    let commit = pushed.commit.expect("应落一条主线提交");
    assert_eq!(ws.work_head("w").unwrap(), Some(commit));
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"resolved"[..])
    );
}
