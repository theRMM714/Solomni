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
    // 冲突提交之后还有一条提交：解决后应继续重放它。
    store.write_under(&sb, "later.txt", b"later").unwrap();
    ws.work_add("w", "a", "w", &["later.txt".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "后一条", 3))
        .unwrap();

    // main 在分叉点之后继续前进，同一路径变成冲突。
    let main = ws
        .work_commit_user("w", "note.md", b"theirs", 4, 0)
        .unwrap();
    assert!(main > base);
    let err = ws
        .work_push_branch(
            "w",
            "a",
            "w",
            &crate::units::business::versions::api::PushRequest {
                message: "推送".to_string(),
                time: 5,
                line: 5,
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
                time: 6,
                line: 6,
            },
        )
        .unwrap();
    let commit = pushed.commit.expect("应落一条主线提交");
    assert_eq!(ws.work_head("w").unwrap(), Some(commit));
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"resolved"[..])
    );
    let final_detail = ws.work_commit_view("w", commit).unwrap();
    assert_eq!(final_detail.message, "后一条", "冲突解决后继续重放后续提交");
    let first = ws
        .work_commit_view("w", final_detail.parent.expect("应有重放后的冲突提交"))
        .unwrap();
    assert_eq!(first.message, "mine");
    assert_eq!(
        store.read_under(&shared, "later.txt").unwrap().as_deref(),
        Some(&b"later"[..]),
        "后续提交的内容应进入主线"
    );
}
/// 目的：会话分支落后 main 时逐提交 rebase 到 main，成功后主线快进到分支头且旧提交仍可取。
#[test]
pub(crate) fn work_push_rebases_each_branch_commit_onto_main_and_keeps_old_commits() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let base = ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    assert_eq!(
        store.read_under(&sb, "base.txt").unwrap().as_deref(),
        Some(&b"base"[..])
    );
    store.write_under(&sb, "base.txt", b"one").unwrap();
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    let c1 = ws
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "一", 2))
        .unwrap()
        .id;
    store.write_under(&sb, "two.txt", b"two").unwrap();
    ws.work_add("w", "a", "s", &["two.txt".to_string()])
        .unwrap();
    let c2 = ws
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "二", 3))
        .unwrap()
        .id;
    let main = ws.work_commit_user("w", "main.txt", b"main", 4, 0).unwrap();
    let pushed = ws
        .work_push_branch(
            "w",
            "a",
            "s",
            &crate::units::business::versions::api::PushRequest {
                message: "推送".to_string(),
                time: 5,
                line: 5,
            },
        )
        .unwrap();
    let final_id = pushed.commit.expect("应快进主线到分支头");
    assert_ne!(final_id, c2, "rebase 后提交号应新建");
    let final_detail = ws.work_commit_view("w", final_id).unwrap();
    assert_eq!(final_detail.message, "二");
    let first_id = final_detail.parent.expect("第二条提交应有父提交");
    assert_ne!(first_id, c2, "父提交应是 rebase 后的第一条，不是原分支头");
    let first_detail = ws.work_commit_view("w", first_id).unwrap();
    assert_eq!(first_detail.message, "一");
    assert_eq!(
        first_detail.parent,
        Some(main),
        "rebase 后的第一条提交应接在 main 上"
    );
    assert_eq!(ws.work_head("w").unwrap(), Some(final_id));
    assert!(ws.work_commit_view("w", c1).is_ok(), "旧分支提交仍保留");
    assert!(ws.work_commit_view("w", c2).is_ok(), "旧分支提交仍保留");
    assert_eq!(
        store.read_under(&shared, "base.txt").unwrap().as_deref(),
        Some(&b"one"[..])
    );
    assert_eq!(
        store.read_under(&shared, "two.txt").unwrap().as_deref(),
        Some(&b"two"[..])
    );
    assert!(base < main);
}
/// 目的：消息锚点把工作副本与暂存区拍成提交，不移动 main 或会话分支，可按消息行查回提交号。
#[test]
pub(crate) fn work_anchor_snapshots_worktree_without_moving_heads() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let base = ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    store.write_under(&sb, "base.txt", b"changed").unwrap();
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    let id = ws.work_anchor_lines("w", "a", "s", &[7]).unwrap().unwrap();
    assert_eq!(ws.work_anchor_at("w", "s", 7).unwrap(), Some(id));
    assert_eq!(ws.work_anchor_at("w", "s", 6).unwrap(), None);
    let detail = ws.work_commit_view("w", id).unwrap();
    assert_eq!(detail.message, "消息锚点");
    assert!(
        detail.changes.iter().any(|c| c.path == "base.txt"),
        "锚点提交应记录当前工作副本的变化"
    );
    assert_eq!(ws.work_head("w").unwrap(), Some(base), "锚点不移动 main");
}

/// 目的：从消息锚点为新会话建分支并把快照检出新沙箱；原分支/main/源沙箱不动。
#[test]
pub(crate) fn work_fork_checks_out_anchor_snapshot_into_new_session() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string(), "b".to_string()])
        .unwrap();
    let base = ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    let sb_a = sandbox_of(&ws, "w", "a");
    let sb_b = sandbox_of(&ws, "w", "b");
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    store.write_under(&sb_a, "base.txt", b"forked").unwrap();
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    ws.work_anchor_lines("w", "a", "s", &[7]).unwrap().unwrap();
    let anchor = ws.work_fork("w", "b", "new-session", "s", 7).unwrap();
    assert_eq!(
        store.read_under(&sb_b, "base.txt").unwrap().as_deref(),
        Some(&b"forked"[..]),
        "新沙箱应检出锚点快照"
    );
    assert_eq!(
        store.read_under(&sb_a, "base.txt").unwrap().as_deref(),
        Some(&b"forked"[..]),
        "源沙箱不变"
    );
    assert_eq!(ws.work_head("w").unwrap(), Some(base), "main 不变");
    let detail = ws.work_commit_view("w", anchor).unwrap();
    assert_eq!(detail.message, "消息锚点");
}

/// 目的：同一轮的多条消息行共用一次锚点快照；已有锚点的行不被覆盖。
#[test]
pub(crate) fn work_anchor_lines_covers_messages_and_does_not_overwrite_existing() {
    let (ws, _dirs, _store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let base = ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    let first = ws
        .work_anchor_lines("w", "a", "s", &[3, 4])
        .unwrap()
        .unwrap();
    assert_eq!(ws.work_anchor_at("w", "s", 3).unwrap(), Some(first));
    assert_eq!(ws.work_anchor_at("w", "s", 4).unwrap(), Some(first));
    let second = ws
        .work_anchor_lines("w", "a", "s", &[4, 5])
        .unwrap()
        .unwrap();
    assert_ne!(first, second, "新行应生成新快照");
    assert_eq!(ws.work_anchor_at("w", "s", 4).unwrap(), Some(first));
    assert_eq!(ws.work_anchor_at("w", "s", 5).unwrap(), Some(second));
    assert_eq!(ws.work_head("w").unwrap(), Some(base), "锚点不移动 main");
}

/// 目的：推送会话分支后，旧消息锚点仍指向原快照提交，不随 rebase 改写。
#[test]
pub(crate) fn work_push_branch_keeps_old_message_anchor() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let base = ws.work_commit_user("w", "base.txt", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    store.write_under(&sb, "base.txt", b"one").unwrap();
    ws.work_add("w", "a", "s", &["base.txt".to_string()])
        .unwrap();
    let anchor = ws.work_anchor_lines("w", "a", "s", &[7]).unwrap().unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "一", 2))
        .unwrap();
    let pushed = ws
        .work_push_branch(
            "w",
            "a",
            "s",
            &crate::units::business::versions::api::PushRequest {
                message: "推".to_string(),
                time: 3,
                line: 8,
            },
        )
        .unwrap();
    assert!(pushed.commit.is_some(), "会话分支应快进 main");
    assert_ne!(ws.work_head("w").unwrap(), Some(base));
    assert_eq!(
        ws.work_anchor_at("w", "s", 7).unwrap(),
        Some(anchor),
        "旧锚点保持原提交号"
    );
    let detail = ws.work_commit_view("w", anchor).unwrap();
    assert_eq!(detail.message, "消息锚点");
}
