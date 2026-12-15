//! 目的：显式暂存与暂存提交：`work_add` 把工作副本路径放进暂存区，`work_commit` 只提交暂存改动。
//! 管：新增/修改/删除的暂存、没有暂存时拒绝、工具收口。
//! 不管：推送合并与冲突（`work/commit.rs` / `work/push.rs`）；自动存档（`shared.rs`）。
//! 联动：`docs/versions/README.md`。

use crate::tests::workspace::support::*;

/// 目的：`work_add` 暂存工作副本内容，`work_commit_staged` 只按暂存区写会话分支；没暂存的改动不提交。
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
    assert_eq!(ws.work_head("w").unwrap(), None, "会话分支提交不进主线");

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
                accept_main_loss: Vec::new(),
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

/// 目的：工作副本里删掉、已在会话分支里的路径，`work_add` 暂存为删除；提交记录为 Delete。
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
/// 目的：冲突时提供标记与双方副本；缺失主线内容的解决被拒；正确解决后直接快进，冲突结束后的新修改走 work_commit。
#[test]
pub(crate) fn work_push_conflict_stays_clean_until_agent_stages_the_resolution() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let base = ws.work_commit_user("w", "note.md", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");

    ws.work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    store.write_under(&sb, "later.txt", b"later").unwrap();
    ws.work_add("w", "a", "w", &["later.txt".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "后一条", 3))
        .unwrap();

    let main = ws
        .work_commit_user("w", "note.md", b"theirs", 4, 0)
        .unwrap();
    assert!(main > base);
    let req =
        |message: &str, time: i64, line: u64| crate::units::business::versions::api::PushRequest {
            message: message.to_string(),
            time,
            line,
            accept_main_loss: Vec::new(),
        };
    let err = ws
        .work_push_branch("w", "a", "w", &req("推送", 5, 5))
        .unwrap_err();
    assert!(err.contains("note.md") && err.contains("work_add"), "{err}");
    assert_eq!(ws.work_head("w").unwrap(), Some(main), "冲突时 main 不动");
    // 冲突现场：工作副本有冲突标记，沙箱里保留 base / main / mine 原始副本。
    let marked = store.read_under(&sb, "note.md").unwrap().unwrap();
    let marked = String::from_utf8(marked).unwrap();
    assert!(
        marked.contains("<<<<<<< main") && marked.contains("||||||| base"),
        "应写入 diff3 风格冲突标记：{marked}"
    );
    assert!(
        marked.contains("theirs") && marked.contains("mine"),
        "{marked}"
    );
    assert_eq!(
        store
            .read_under(&sb, ".clone/.conflicts/w/note.md.main")
            .unwrap()
            .as_deref(),
        Some(&b"theirs"[..])
    );
    assert_eq!(
        store
            .read_under(&sb, ".clone/.conflicts/w/note.md.mine")
            .unwrap()
            .as_deref(),
        Some(&b"mine"[..])
    );
    assert_eq!(
        store
            .read_under(&sb, ".clone/.conflicts/w/note.md.base")
            .unwrap()
            .as_deref(),
        Some(&b"base"[..])
    );

    // 仍带冲突标记时 work_add 直接拒绝，不能把标记当解决方案暂存。
    let marked_add = ws
        .work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap_err();
    assert!(marked_add.contains("仍含冲突标记"), "{marked_add}");
    // 丢掉主线新增内容的残缺合并会被拒绝，main 不动。
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    let dropped = ws
        .work_push_branch("w", "a", "w", &req("残缺合并", 6, 6))
        .unwrap_err();
    assert!(
        dropped.contains("没有保留主线") && dropped.contains("theirs"),
        "{dropped}"
    );
    assert_eq!(
        ws.work_head("w").unwrap(),
        Some(main),
        "残缺合并不能推进 main"
    );

    // 正确合并包含双方内容；通过校验后直接快进主线。
    store.write_under(&sb, "note.md", b"mine\ntheirs").unwrap();
    ws.work_add("w", "a", "w", &["note.md".to_string()])
        .unwrap();
    let pushed = ws
        .work_push_branch("w", "a", "w", &req("解决冲突并推送", 7, 7))
        .unwrap();
    assert!(pushed.commit.is_some(), "正确解决应直接快进主线");
    assert_ne!(ws.work_head("w").unwrap(), Some(main), "通过校验后快进主线");
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"mine\ntheirs"[..])
    );
    let commit = ws.work_head("w").unwrap().unwrap();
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
    assert!(
        store
            .read_under(&sb, ".clone/.conflicts/w/note.md.main")
            .unwrap()
            .is_none(),
        "推送成功后清理冲突原始副本"
    );

    // 冲突已结束：之后的普通修改必须 work_commit；回执要明确区分。
    store.write_under(&sb, "post.txt", b"post").unwrap();
    ws.work_add("w", "a", "w", &["post.txt".to_string()])
        .unwrap();
    let normal = ws.work_push_branch("w", "a", "w", &req("普通推送", 9, 9));
    assert!(
        normal
            .as_ref()
            .err()
            .is_some_and(|e| e.contains("当前不在冲突态") && e.contains("work_commit")),
        "冲突结束后新修改应提示 work_commit：{normal:?}"
    );
    ws.work_commit_staged("w", "a", "w", &commit_req(&[], &[], "后续修改", 10))
        .unwrap();
    let final_push = ws
        .work_push_branch("w", "a", "w", &req("推送后续修改", 11, 11))
        .unwrap();
    assert!(final_push.commit.is_some());
    assert_eq!(
        store.read_under(&shared, "post.txt").unwrap().as_deref(),
        Some(&b"post"[..])
    );
}

/// 目的：显式 accept_main_loss 才允许放弃主线内容。
#[test]
pub(crate) fn work_push_conflict_accept_main_loss_is_explicit() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let _base = ws.work_commit_user("w", "note.md", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    let main = ws
        .work_commit_user("w", "note.md", b"theirs", 3, 0)
        .unwrap();
    let mut req = crate::units::business::versions::api::PushRequest {
        message: "推送".to_string(),
        time: 4,
        line: 4,
        accept_main_loss: Vec::new(),
    };
    let err = ws.work_push_branch("w", "a", "s", &req).unwrap_err();
    assert!(err.contains("note.md"), "{err}");
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    req.accept_main_loss = vec!["note.md".to_string()];
    let pushed = ws.work_push_branch("w", "a", "s", &req).unwrap();
    assert!(pushed.commit.is_some(), "显式接受后应直接快进主线");
    assert_ne!(
        ws.work_head("w").unwrap(),
        Some(main),
        "显式接受后主线应前进"
    );
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"mine"[..])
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
                accept_main_loss: Vec::new(),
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
                accept_main_loss: Vec::new(),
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

/// 目的：续推校验也守住主线删除：解决结果重新带回主线已删除的行会被拒绝。
#[test]
pub(crate) fn work_push_conflict_rejects_restoring_main_deleted_line() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let _base = ws
        .work_commit_user("w", "note.md", b"head\ndrop\n", 1, 0)
        .unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    store.write_under(&sb, "note.md", b"mine\ndrop\n").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    let main = ws
        .work_commit_user("w", "note.md", b"head\n", 3, 0)
        .unwrap();
    let req = crate::units::business::versions::api::PushRequest {
        message: "推送".to_string(),
        time: 4,
        line: 4,
        accept_main_loss: Vec::new(),
    };
    let err = ws.work_push_branch("w", "a", "s", &req).unwrap_err();
    assert!(err.contains("note.md"), "{err}");
    store.write_under(&sb, "note.md", b"mine\ndrop\n").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    let kept = ws.work_push_branch("w", "a", "s", &req).unwrap_err();
    assert!(
        kept.contains("恢复了主线已删除") && kept.contains("drop"),
        "{kept}"
    );
    assert_eq!(
        ws.work_head("w").unwrap(),
        Some(main),
        "残缺合并不能推进 main"
    );
    store.write_under(&sb, "note.md", b"mine\n").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    assert!(
        ws.work_push_branch("w", "a", "s", &req)
            .unwrap()
            .commit
            .is_some()
    );
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"mine\n"[..])
    );
}

/// 目的：冲突解决期间 main 只改了无关文件——手解不作废，携带解决结果重放到新主线头并快进，主线新内容不被回滚。
#[test]
pub(crate) fn work_push_keeps_resolution_when_main_moves_on_unrelated_paths() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let _base = ws.work_commit_user("w", "note.md", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    let main = ws
        .work_commit_user("w", "note.md", b"theirs", 3, 0)
        .unwrap();
    let req =
        |message: &str, time: i64, line: u64| crate::units::business::versions::api::PushRequest {
            message: message.to_string(),
            time,
            line,
            accept_main_loss: Vec::new(),
        };
    let err = ws
        .work_push_branch("w", "a", "s", &req("推送", 4, 4))
        .unwrap_err();
    assert!(err.contains("note.md"), "{err}");
    // 手解：双方内容都保留。
    store.write_under(&sb, "note.md", b"mine\ntheirs").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    // 解决期间别的会话推了无关文件：冲突文件本身没被主线碰过。
    let moved = ws
        .work_commit_user("w", "other.md", b"other", 5, 0)
        .unwrap();
    assert!(moved > main);
    let pushed = ws
        .work_push_branch("w", "a", "s", &req("续推", 6, 6))
        .expect("无关文件推进不应作废手解");
    assert!(pushed.commit.is_some());
    assert_eq!(ws.work_head("w").unwrap(), pushed.commit);
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"mine\ntheirs"[..]),
        "手解结果应原样进入主线"
    );
    assert_eq!(
        store.read_under(&shared, "other.md").unwrap().as_deref(),
        Some(&b"other"[..]),
        "主线在解决期间的新内容不能被回滚"
    );
    assert!(
        pushed.changes.iter().all(|c| c.path != "other.md"),
        "无关文件不是本次推送的改动"
    );
    assert!(
        store
            .read_under(&sb, ".clone/.conflicts/s/note.md.main")
            .unwrap()
            .is_none(),
        "推送成功后清理冲突现场"
    );
}

/// 目的：冲突解决期间 main 改了冲突文件本身——手解作废，回执点名主线改动路径与受影响的冲突文件；重推重新停在冲突。
#[test]
pub(crate) fn work_push_invalidates_resolution_when_main_touches_conflict_file() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let _base = ws.work_commit_user("w", "note.md", b"base", 1, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    ws.work_commit_user("w", "note.md", b"theirs", 3, 0)
        .unwrap();
    let req =
        |message: &str, time: i64, line: u64| crate::units::business::versions::api::PushRequest {
            message: message.to_string(),
            time,
            line,
            accept_main_loss: Vec::new(),
        };
    let err = ws
        .work_push_branch("w", "a", "s", &req("推送", 4, 4))
        .unwrap_err();
    assert!(err.contains("note.md"), "{err}");
    store.write_under(&sb, "note.md", b"mine\ntheirs").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    // 解决期间主线既改了冲突文件，也推了无关文件。
    ws.work_commit_user("w", "note.md", b"theirs2", 5, 0)
        .unwrap();
    let head = ws
        .work_commit_user("w", "other.md", b"other", 6, 0)
        .unwrap();
    let err = ws
        .work_push_branch("w", "a", "s", &req("续推", 7, 7))
        .unwrap_err();
    assert!(err.contains("已前进"), "{err}");
    assert!(
        err.contains("note.md"),
        "回执应点名被主线改动的冲突文件：{err}"
    );
    assert!(
        err.contains("other.md"),
        "回执应列出主线的无关改动路径：{err}"
    );
    assert_eq!(ws.work_head("w").unwrap(), Some(head), "main 不动");
    // 暂存与冲突态已清空：重新推送会再次停在冲突，而不是带着旧手解硬合。
    let again = ws
        .work_push_branch("w", "a", "s", &req("重推", 8, 8))
        .unwrap_err();
    assert!(
        again.contains("note.md") && again.contains("work_add"),
        "{again}"
    );
}

/// 目的：携带手解重放时更早的提交与新主线冲突——照常暂停解决新冲突，原冲突提交的手解按原始提交号携带到重放到达。
#[test]
pub(crate) fn work_push_carries_resolution_across_new_conflict_on_replay() {
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    ws.work_commit_user("w", "early.md", b"early-base", 1, 0)
        .unwrap();
    ws.work_commit_user("w", "note.md", b"base", 2, 0).unwrap();
    let sb = sandbox_of(&ws, "w", "a");
    let shared = shared_of(&ws, "w");
    ws.work_add(
        "w",
        "a",
        "s",
        &["early.md".to_string(), "note.md".to_string()],
    )
    .unwrap();
    store.write_under(&sb, "early.md", b"early-mine").unwrap();
    ws.work_add("w", "a", "s", &["early.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "一", 3))
        .unwrap();
    store.write_under(&sb, "note.md", b"mine").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    ws.work_commit_staged("w", "a", "s", &commit_req(&[], &[], "二", 4))
        .unwrap();
    ws.work_commit_user("w", "note.md", b"theirs", 5, 0)
        .unwrap();
    let req =
        |message: &str, time: i64, line: u64| crate::units::business::versions::api::PushRequest {
            message: message.to_string(),
            time,
            line,
            accept_main_loss: Vec::new(),
        };
    // 第一次推送停在第二条提交（note.md）。
    let err = ws
        .work_push_branch("w", "a", "s", &req("推送", 6, 6))
        .unwrap_err();
    assert!(err.contains("note.md"), "{err}");
    store.write_under(&sb, "note.md", b"mine\ntheirs").unwrap();
    ws.work_add("w", "a", "s", &["note.md".to_string()])
        .unwrap();
    // 解决期间主线改了 early.md：重放时第一条提交现在也冲突。
    ws.work_commit_user("w", "early.md", b"early-theirs", 7, 0)
        .unwrap();
    let err2 = ws
        .work_push_branch("w", "a", "s", &req("续推", 8, 8))
        .unwrap_err();
    assert!(err2.contains("early.md"), "应停在更早提交的新冲突：{err2}");
    assert!(
        !err2.contains("已前进"),
        "冲突文件未被碰过不应整头作废：{err2}"
    );
    store
        .write_under(&sb, "early.md", b"early-mine\nearly-theirs")
        .unwrap();
    ws.work_add("w", "a", "s", &["early.md".to_string()])
        .unwrap();
    let pushed = ws
        .work_push_branch("w", "a", "s", &req("再续推", 9, 9))
        .expect("两处手解都应生效");
    assert!(pushed.commit.is_some());
    assert_eq!(
        store.read_under(&shared, "note.md").unwrap().as_deref(),
        Some(&b"mine\ntheirs"[..]),
        "原冲突提交的手解应被携带到重放到达"
    );
    assert_eq!(
        store.read_under(&shared, "early.md").unwrap().as_deref(),
        Some(&b"early-mine\nearly-theirs"[..]),
        "新冲突的手解也应生效"
    );
}
