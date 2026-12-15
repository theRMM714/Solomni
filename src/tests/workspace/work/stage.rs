//! 目的：真实文件系统上的 work 用例——暂存提交、删除暂存、推送冲突解决、消息锚点与 fork。
//! 管：产品适配层把会话/沙箱/上游映射到 work crate 的核心行为。
//! 不管：差异/状态/同步（status.rs）、共享工作树自动提交（shared.rs）。
//! 联动：docs/versions/README.md 与 crates/work/README.md；夹具在 tests/doubles/assembly.rs。

use crate::tests::workspace::support::*;
use crate::units::business::versions::api::PushRequest;
use std::sync::Arc;

fn push_req(time: i64) -> PushRequest {
    PushRequest {
        message: String::new(),
        time,
        line: 0,
        accept_main_loss: Vec::new(),
    }
}

#[test]
pub(crate) fn work_add_and_commit_staged_record_only_staged_changes() {
    let rw = real_work("stage-basic", &["a"]);
    rw.write("a", "a.txt", "v1");
    let added = rw
        .versions
        .work_add("w", "a", "s", &["a.txt".to_string()])
        .unwrap();
    assert_eq!(added.staged, vec!["a.txt"]);
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "v1", 1))
        .unwrap();
    let view = rw.versions.work_commit_view("w", report.id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].path, "a.txt");
    assert_eq!(
        rw.versions.work_head("w").unwrap(),
        None,
        "会话提交不进主 work"
    );

    rw.write("a", "a.txt", "v2");
    let err = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "v2", 2))
        .unwrap_err();
    assert!(err.contains("没有暂存的改动"), "{err}");
    rw.versions
        .work_add("w", "a", "s", &["a.txt".to_string()])
        .unwrap();
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "v2", 2))
        .unwrap();

    let pushed = rw
        .versions
        .work_push_branch("w", "a", "s", &push_req(3))
        .unwrap();
    assert!(pushed.commit.is_some());
    assert_eq!(rw.shared_read("a.txt"), "v2");
    assert_eq!(rw.versions.work_head("w").unwrap(), pushed.commit);
}

#[test]
pub(crate) fn work_add_stages_deletion_through_missing_working_file() {
    let rw = real_work("stage-delete", &["a"]);
    rw.write("a", "a.txt", "v1");
    rw.versions
        .work_add("w", "a", "s", &["a.txt".to_string()])
        .unwrap();
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "v1", 1))
        .unwrap();
    std::fs::remove_file(rw.sandbox("a").join("a.txt")).unwrap();
    let added = rw
        .versions
        .work_add("w", "a", "s", &["a.txt".to_string()])
        .unwrap();
    assert_eq!(added.deleted, vec!["a.txt"]);
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "删掉", 2))
        .unwrap();
    let view = rw.versions.work_commit_view("w", report.id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(
        view.changes[0].kind,
        crate::units::business::versions::api::ChangeKind::Delete
    );
}

#[test]
pub(crate) fn work_push_conflict_pauses_until_resolution_is_added() {
    let rw = real_work("stage-conflict", &["a"]);
    rw.shared_write("a.txt", "base");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "a.txt", "mine");
    rw.versions
        .work_add("w", "a", "s", &["a.txt".to_string()])
        .unwrap();
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();

    rw.shared_write("a.txt", "theirs");
    rw.versions.work_sync("w", &[], 3).unwrap();
    let before = rw.versions.work_head("w").unwrap();

    let err = rw
        .versions
        .work_push_branch("w", "a", "s", &push_req(4))
        .unwrap_err();
    assert!(err.contains("冲突"), "{err}");
    assert_eq!(rw.versions.work_head("w").unwrap(), before);
    assert_eq!(rw.shared_read("a.txt"), "theirs");
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert!(st.rebase.is_some(), "状态要显示进行中的冲突");
    let marked = rw.read("a", "a.txt");
    assert!(marked.contains("<<<<<<< local"), "{marked}");

    rw.write("a", "a.txt", "resolved");
    let err = rw
        .versions
        .work_push_branch("w", "a", "s", &push_req(5))
        .unwrap_err();
    assert!(
        err.contains("没有 work add") || err.contains("冲突"),
        "{err}"
    );
    rw.versions
        .work_add("w", "a", "s", &["a.txt".to_string()])
        .unwrap();
    let pushed = rw
        .versions
        .work_push_branch("w", "a", "s", &push_req(6))
        .unwrap();
    assert!(pushed.commit.is_some());
    assert_eq!(rw.shared_read("a.txt"), "resolved");
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert!(st.rebase.is_none());
}

#[test]
pub(crate) fn work_anchor_lines_snapshots_without_moving_head() {
    let rw = real_work("anchor", &["a"]);
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "base.txt", "anchor");
    let anchor = rw
        .versions
        .work_anchor_lines("w", "a", "s", &[7])
        .unwrap()
        .expect("锚点提交");
    assert_eq!(
        rw.versions.work_anchor_at("w", "s", 7).unwrap(),
        Some(anchor)
    );
    assert!(
        rw.versions
            .work_anchor_lines("w", "a", "s", &[7])
            .unwrap()
            .is_none()
    );
    rw.versions
        .work_anchor_lines("w", "a", "s", &[7, 8])
        .unwrap()
        .expect("新行要记锚点");
    assert_eq!(
        rw.versions.work_anchor_at("w", "s", 7).unwrap(),
        Some(anchor)
    );
    assert!(rw.versions.work_anchor_at("w", "s", 8).unwrap().is_some());
    let detail = rw.versions.work_commit_view("w", anchor).unwrap();
    assert_eq!(detail.message, "消息锚点");
    assert!(detail.changes.iter().any(|c| c.path == "base.txt"));
}

#[test]
pub(crate) fn work_fork_checks_out_anchor_into_new_tree() {
    let rw = real_work("fork", &["a"]);
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "base.txt", "anchor");
    let anchor = rw
        .versions
        .work_anchor_lines("w", "a", "s", &[7])
        .unwrap()
        .expect("锚点");
    rw.layout
        .ensure_layout(&rw.workspace_id, "forked", &["a".to_string()])
        .unwrap();
    let forked = rw
        .versions
        .work_fork("forked", "a", "forked", "s", 7)
        .unwrap();
    assert_eq!(forked, anchor);
    let roots = rw
        .layout
        .roots(&rw.workspace_id, "forked", &["a".to_string()])
        .unwrap();
    let sandbox = roots.agents.get("a").unwrap();
    assert_eq!(
        std::fs::read_to_string(sandbox.join("base.txt")).unwrap(),
        "anchor"
    );
    let home = rw.session_work_home("forked", "a");
    let info = solomni_work::WorkService::with_backend(Arc::new(
        solomni_work::LocalBackend::with_state_root(rw.workspace_dir.join("work-state")),
    ))
    .info(&home)
    .unwrap();
    assert_eq!(info.head, Some(anchor));
}
