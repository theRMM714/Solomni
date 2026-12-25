//! 目的：真实文件系统上的状态、差异、拉取、恢复与外部同步。
//! 管：work_status / work_diff / work_pull_branch / work_restore / work_sync 的适配层行为。
//! 不管：暂存提交与冲突推送（stage.rs）、共享工作树（shared.rs）。
//! 联动：docs/versions/README.md；夹具在 tests/doubles/assembly.rs。

use crate::tests::workspace::support::*;
use crate::units::business::versions::api::{DiffRequest, DiffScope, PullRequest};

fn diff_req(scope: DiffScope, commit: Option<u64>) -> DiffRequest {
    DiffRequest {
        scope,
        paths: Vec::new(),
        commit,
    }
}

fn pull_req() -> PullRequest {
    PullRequest {
        message: String::new(),
        time: 0,
        line: 0,
    }
}

/// 目的：受控端点执行 work CLI 时按该席共享区权限收口，且 CLI 输出直接复用本地契约。
#[test]
pub(crate) fn work_endpoint_cli_is_scoped_and_rejects_home_override() {
    use crate::units::pure::permission::api::{ScopeMode, SharedEdit, SharedScope};
    let rw = real_work("endpoint-cli", &["a"]);
    rw.shared_write("base.txt", "base");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    let all = SharedScope::default();
    let st = rw
        .versions
        .work_cli(
            "w",
            "a",
            &all,
            &["status".to_string(), "--json".to_string()],
        )
        .unwrap();
    assert_eq!(st.code, 0, "{}", st.stderr);
    let v: serde_json::Value = serde_json::from_str(&st.stdout).unwrap();
    assert!(v.get("local_head").is_some(), "CLI 输出本地契约 JSON：{v}");
    rw.write("a", "x.txt", "x");
    let add = rw
        .versions
        .work_cli("w", "a", &all, &["add".to_string(), "x.txt".to_string()])
        .unwrap();
    assert_eq!(add.code, 0, "{}", add.stderr);
    let commit = rw
        .versions
        .work_cli(
            "w",
            "a",
            &all,
            &[
                "commit".to_string(),
                "-m".to_string(),
                "endpoint".to_string(),
            ],
        )
        .unwrap();
    assert_eq!(commit.code, 0, "{}", commit.stderr);
    let push = rw
        .versions
        .work_cli("w", "a", &all, &["push".to_string()])
        .unwrap();
    assert_eq!(push.code, 0, "{}", push.stderr);
    assert!(rw.shared.join("x.txt").is_file(), "推送到共享区");

    let none = SharedScope::default()
        .apply_root(&SharedEdit {
            read: Some(ScopeMode::None),
            write: Some(ScopeMode::None),
            deny: Vec::new(),
        })
        .unwrap();
    let read_denied = rw
        .versions
        .work_cli("w", "a", &none, &["status".to_string()])
        .unwrap();
    assert_ne!(read_denied.code, 0);
    assert!(
        read_denied.stderr.contains("读取被拒"),
        "{}",
        read_denied.stderr
    );
    let write_denied = rw
        .versions
        .work_cli("w", "a", &none, &["add".to_string(), "x.txt".to_string()])
        .unwrap();
    assert_ne!(write_denied.code, 0);
    assert!(
        write_denied.stderr.contains("提交被拒"),
        "{}",
        write_denied.stderr
    );
    let no_paths_sync = rw
        .versions
        .work_cli("w", "a", &all, &["sync".to_string()])
        .unwrap();
    assert_ne!(no_paths_sync.code, 0);
    assert!(
        no_paths_sync.stderr.contains("显式路径"),
        "{}",
        no_paths_sync.stderr
    );
    let home = rw
        .versions
        .work_cli(
            "w",
            "a",
            &all,
            &[
                "status".to_string(),
                "--home".to_string(),
                "/tmp/other".to_string(),
            ],
        )
        .unwrap();
    assert_ne!(home.code, 0);
    assert!(home.stderr.contains("--home"), "{}", home.stderr);
    let init = rw
        .versions
        .work_cli("w", "a", &all, &["init".to_string()])
        .unwrap();
    assert_ne!(init.code, 0);
    assert!(init.stderr.contains("不允许初始化"), "{}", init.stderr);

    let history = rw
        .versions
        .work_cli(
            "w",
            "a",
            &all,
            &[
                "history".to_string(),
                "squash".to_string(),
                "--all".to_string(),
                "--message".to_string(),
                "不应允许".to_string(),
            ],
        )
        .unwrap();
    assert_ne!(
        history.code, 0,
        "通用历史重建不能经 agent 的 shell 端点通过"
    );
    assert!(history.stderr.contains("用户操作"), "{}", history.stderr);
}

fn add(rw: &RealWork, rel: &str) {
    rw.versions
        .work_add("w", "a", "s", &[rel.to_string()])
        .unwrap();
}

#[test]
pub(crate) fn work_status_reports_staged_unstaged_untracked_and_position() {
    let rw = real_work("status", &["a"]);
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "base.txt", "base");
    add(&rw, "base.txt");
    rw.write("a", "untracked.txt", "new");
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert_eq!(st.staged.len(), 1);
    assert_eq!(st.staged[0].path, "base.txt");
    assert!(st.staged[0].kind == crate::units::business::versions::api::ChangeKind::Add);
    assert!(st.untracked.iter().any(|p| p == "untracked.txt"));
    assert_eq!(st.branch, None);
    // 未跟踪文件不影响已暂存提交。
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "base", 2))
        .unwrap();
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert!(st.branch.is_some());
    assert_eq!(st.head, None);
    assert_eq!(st.ahead, 1);
    rw.versions
        .work_push_branch(
            "w",
            "a",
            "s",
            &crate::units::business::versions::api::PushRequest::default(),
        )
        .unwrap();
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert!(st.head.is_some());
    assert_eq!(st.ahead, 0);
    assert_eq!(st.behind, 0);
    assert_eq!(st.head, st.branch);
}

/// 目的：白名单里的 work_push_squash 能一次发布本地净改动，返回后会话和主 work 同一 head。
#[test]
pub(crate) fn work_push_squash_tool_publishes_once_and_syncs_the_session_work() {
    use crate::units::business::versions::api::WorkHandler;
    use crate::units::pure::exec_model::api::{ToolCtx, ToolHandler};
    use crate::units::pure::permission::api::SharedScope;
    let rw = real_work("tool-push-squash", &["a"]);
    rw.shared_write("base.txt", "base");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "one.txt", "one");
    add(&rw, "one.txt");
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "one", 2))
        .unwrap();
    rw.write("a", "two.txt", "two");
    add(&rw, "two.txt");
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "two", 3))
        .unwrap();
    let h = WorkHandler::new(rw.versions.clone(), "w", "a", SharedScope::default());
    let out = h.run(
        &ToolCtx {
            session: "s",
            agent: "a",
            line: 1,
        },
        "work_push_squash",
        r#"{"message":"工具合成发布"}"#,
    );
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("折叠了 2 条"), "{}", out.output);
    assert_eq!(rw.shared_read("one.txt"), "one");
    assert_eq!(rw.shared_read("two.txt"), "two");
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert_eq!(st.head, st.branch);
    assert_eq!((st.ahead, st.behind), (0, 0));
}

#[test]
pub(crate) fn work_diff_scopes_render_text_changes() {
    let rw = real_work("diff", &["a"]);
    rw.shared_write("f.txt", "v1");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "f.txt", "v2");

    let working = rw
        .versions
        .work_diff("w", "a", "s", &diff_req(DiffScope::Working, None))
        .unwrap();
    assert_eq!(working.entries.len(), 1);
    let text = working.entries[0].diff.as_deref().unwrap_or("");
    assert!(text.contains("-v1") && text.contains("+v2"), "{text}");

    add(&rw, "f.txt");
    let staged = rw
        .versions
        .work_diff("w", "a", "s", &diff_req(DiffScope::Staged, None))
        .unwrap();
    assert!(
        staged.entries[0]
            .diff
            .as_deref()
            .unwrap_or("")
            .contains("+v2")
    );
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "v2", 2))
        .unwrap();
    let branch = rw
        .versions
        .work_diff("w", "a", "s", &diff_req(DiffScope::Branch, None))
        .unwrap();
    assert!(
        branch.entries[0]
            .diff
            .as_deref()
            .unwrap_or("")
            .contains("+v2")
    );
    let commit = rw
        .versions
        .work_diff("w", "a", "s", &diff_req(DiffScope::Commit, Some(report.id)))
        .unwrap();
    assert!(
        commit.entries[0]
            .diff
            .as_deref()
            .unwrap_or("")
            .contains("+v2")
    );
}

#[test]
pub(crate) fn work_pull_rebases_local_commits_onto_upstream_without_publishing() {
    let rw = real_work("pull", &["a"]);
    rw.shared_write("base.txt", "base");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "local.txt", "mine");
    add(&rw, "local.txt");
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "local", 2))
        .unwrap();

    rw.shared_write("up.txt", "up");
    rw.versions.work_sync("w", &[], 3).unwrap();
    let primary_before = rw.versions.work_head("w").unwrap();
    let pulled = rw
        .versions
        .work_pull_branch("w", "a", "s", &pull_req())
        .unwrap();
    assert!(pulled.replayed >= 1, "{pulled:?}");
    assert_eq!(rw.versions.work_head("w").unwrap(), primary_before);
    assert!(pulled.branch.is_some());
    assert_eq!(rw.read("a", "up.txt"), "up");
    assert_eq!(rw.read("a", "local.txt"), "mine");
    assert!(!rw.shared.join("local.txt").exists(), "拉取不发布到主 work");
}

#[test]
pub(crate) fn work_pull_conflict_pauses_until_resolved_and_added() {
    let rw = real_work("pull-conflict", &["a"]);
    rw.shared_write("f.txt", "base");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "f.txt", "mine");
    add(&rw, "f.txt");
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    rw.shared_write("f.txt", "theirs");
    rw.versions.work_sync("w", &[], 3).unwrap();
    let primary_before = rw.versions.work_head("w").unwrap();

    let err = rw
        .versions
        .work_pull_branch("w", "a", "s", &pull_req())
        .unwrap_err();
    assert!(err.contains("冲突"), "{err}");
    assert!(
        rw.versions
            .work_status("w", "a", "s")
            .unwrap()
            .rebase
            .is_some()
    );
    assert_eq!(rw.versions.work_head("w").unwrap(), primary_before);
    rw.write("a", "f.txt", "resolved");
    add(&rw, "f.txt");
    rw.versions
        .work_pull_branch("w", "a", "s", &pull_req())
        .unwrap();
    assert_eq!(rw.read("a", "f.txt"), "resolved");
    assert_eq!(rw.shared_read("f.txt"), "theirs");
    assert!(
        rw.versions
            .work_status("w", "a", "s")
            .unwrap()
            .rebase
            .is_none()
    );
}

#[test]
pub(crate) fn work_restore_discards_working_changes_only() {
    let rw = real_work("restore", &["a"]);
    rw.shared_write("f.txt", "base");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "f.txt", "changed");
    let restored = rw
        .versions
        .work_restore("w", "a", "s", &["f.txt".to_string()])
        .unwrap();
    assert_eq!(restored.restored, vec!["f.txt"]);
    assert_eq!(rw.read("a", "f.txt"), "base");
    let err = rw
        .versions
        .work_restore("w", "a", "s", &["untracked.txt".to_string()])
        .unwrap_err();
    assert!(err.contains("不在当前分支头里"), "{err}");
}

#[test]
pub(crate) fn work_sync_adopts_external_changes_as_maintenance_commit() {
    let rw = real_work("sync", &["a"]);
    rw.shared_write("f.txt", "v1");
    let first = rw.versions.work_sync("w", &[], 2).unwrap();
    let id = first.commit.expect("外部改动要成一条主 work 提交");
    let view = rw.versions.work_commit_view("w", id).unwrap();
    assert_eq!(view.author, "external");
    assert_eq!(view.message, "外部工作区同步");
    assert_eq!(view.changes.len(), 1);
    assert!(rw.versions.work_sync("w", &[], 3).unwrap().commit.is_none());
}

/// 目的：work_log 只读主线；会话 work 的本地提交不混进主线提交历史。
#[test]
pub(crate) fn work_log_reads_only_mainline_and_paginates_by_cursor() {
    let rw = real_work("work-log", &["a"]);
    rw.shared_write("base.txt", "base");
    let sync_id = rw.versions.work_sync("w", &[], 1).unwrap().commit.unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "mine.txt", "mine");
    add(&rw, "mine.txt");
    let mine = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();

    let only = rw.versions.work_log("w", 100, None).unwrap();
    assert_eq!(only.total, 1, "{only:?}");
    assert_eq!(
        only.commits.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![sync_id]
    );
    assert_eq!(only.head.as_ref().map(|h| h.id), Some(sync_id));
    assert!(
        only.commits.iter().all(|c| c.id != mine.id),
        "会话本地提交不混入主线"
    );

    rw.shared_write("second.txt", "2");
    let second = rw.versions.work_sync("w", &[], 2).unwrap().commit.unwrap();
    rw.shared_write("third.txt", "3");
    let third = rw.versions.work_sync("w", &[], 3).unwrap().commit.unwrap();
    let all = rw.versions.work_log("w", 100, None).unwrap();
    assert_eq!(all.total, 3);
    assert_eq!(
        all.commits.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![third, second, sync_id]
    );
    let page = rw.versions.work_log("w", 2, None).unwrap();
    assert_eq!(page.commits.len(), 2);
    assert_eq!(page.total, 3);
    assert!(page.truncated);
    let rest = rw
        .versions
        .work_log("w", 20, Some(page.commits[1].id))
        .unwrap();
    assert_eq!(
        rest.commits.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![sync_id]
    );
    assert_eq!(rest.total, 1);
    assert!(!rest.truncated);
    let tail = rw.versions.work_log("w", 20, Some(sync_id)).unwrap();
    assert!(tail.commits.is_empty(), "游标是最旧一条时应无更早条目");
}

/// 目的：从工作树清单拿到的会话 work 目标可按页查询；超过 200 条仍能到任意页，同一 view 的页集合固定。
#[test]
pub(crate) fn work_history_page_counts_and_keeps_a_stable_view_past_200_rows() {
    let rw = real_work("history-page", &["a"]);
    rw.versions.work_status("w", "a", "s").unwrap();
    let targets = rw.versions.work_history_targets("w").unwrap();
    assert_eq!(targets.len(), 2, "主线 + agent a 的会话 work");
    assert!(targets[0].is_main && targets[0].label == "主线");
    let target = targets
        .iter()
        .find(|t| !t.is_main && t.label == "a")
        .expect("会话 work 选择项")
        .id
        .clone();
    let home = rw.session_work_home("w", "a");
    for i in 0..205usize {
        rw.write("a", "f.txt", &format!("v{i}"));
        rw.work.add(&home, &["f.txt".to_string()]).unwrap();
        rw.work
            .commit(
                &home,
                &solomni_work::api::CommitRequest {
                    message: format!("m{i}"),
                    author: "a".to_string(),
                    time: i as i64 + 1,
                },
            )
            .unwrap();
    }
    let first = rw
        .versions
        .work_history_page("w", &target, 1, 20, None)
        .unwrap();
    assert_eq!(
        first.total_items, 205,
        "选中的单个会话 work 的全部提交都进分页索引"
    );
    assert_eq!(first.total_pages, 11);
    assert_eq!(first.commits.len(), 20);
    assert_eq!(first.page, 1);
    let view = first.view.clone();

    let last = rw
        .versions
        .work_history_page("w", &target, 11, 20, Some(&view))
        .unwrap();
    assert_eq!(last.commits.len(), 5);
    assert_eq!(last.total_items, 205);
    assert!(
        rw.versions
            .work_history_page("w", &target, 12, 20, Some(&view))
            .is_err()
    );
    assert!(
        rw.versions
            .work_history_page("w", &target, 0, 20, None)
            .is_err()
    );
    assert!(
        rw.versions
            .work_history_page("w", &target, 1, 0, None)
            .is_err()
    );
    assert!(
        rw.versions
            .work_history_page("w", "main", 1, 20, Some(&view))
            .is_err(),
        "一个工作树的 view 不能拿去读另一个工作树"
    );
    assert!(
        rw.versions
            .work_history_page("w", "work:missing", 1, 20, None)
            .is_err()
    );

    let second_before = rw
        .versions
        .work_history_page("w", &target, 2, 20, Some(&view))
        .unwrap();
    rw.write("a", "f.txt", "new");
    rw.work.add(&home, &["f.txt".to_string()]).unwrap();
    rw.work
        .commit(
            &home,
            &solomni_work::api::CommitRequest {
                message: "new".to_string(),
                author: "a".to_string(),
                time: 999,
            },
        )
        .unwrap();
    let second_after = rw
        .versions
        .work_history_page("w", &target, 2, 20, Some(&view))
        .unwrap();
    assert_eq!(
        second_before.commits, second_after.commits,
        "同一 view 的页集合固定"
    );
    assert_eq!(second_after.total_items, 205);
    let fresh = rw
        .versions
        .work_history_page("w", &target, 1, 20, None)
        .unwrap();
    assert_eq!(fresh.total_items, 206, "重新打开视图才看到新提交");
    assert_ne!(fresh.view, view);
    assert!(
        rw.versions
            .work_history_page("w", &target, 1, 50, Some(&view))
            .is_err()
    );
}

/// 目的：用户重建主 work 历史会让旧页码视图失效，下一次打开得到新历史。
#[test]
pub(crate) fn work_history_squash_invalidates_an_open_page_view() {
    use crate::units::business::versions::api::{HistorySquashRange, HistorySquashRequest};
    let rw = real_work("history-squash-view", &["a"]);
    rw.shared_write("a.txt", "a");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.shared_write("a.txt", "b");
    rw.versions.work_sync("w", &[], 2).unwrap();
    let view = rw
        .versions
        .work_history_page("w", "main", 1, 20, None)
        .unwrap();
    assert!(view.total_items >= 2);
    let report = rw
        .versions
        .work_history_squash(
            "w",
            &HistorySquashRequest {
                range: HistorySquashRange::All,
                message: "重建主历史".to_string(),
                author: "user".to_string(),
                time: 100,
            },
        )
        .unwrap();
    assert_eq!(report.folded, 2);
    assert!(
        rw.versions
            .work_history_page("w", "main", 1, 20, Some(&view.view))
            .is_err()
    );
    let fresh = rw
        .versions
        .work_history_page("w", "main", 1, 20, None)
        .unwrap();
    assert_eq!(fresh.total_items, 1);
    assert_eq!(fresh.commits[0].message, "重建主历史");
    assert_eq!(fresh.commits[0].parent, None);
}

/// 目的：历史先按工作树分域。主线页只含主 work；会话页只含它在清单里的那棵 work；重建主线后两者仍各是各的。
#[test]
pub(crate) fn work_history_worktree_choices_keep_main_and_each_session_branch_separate() {
    use crate::units::business::versions::api::{HistorySquashRange, HistorySquashRequest};
    let rw = real_work("history-targets", &["a", "b"]);
    // 主体尚无提交时先给 b 建会话 work：它留在清单里、head 如实为空。
    rw.versions.work_status("w", "b", "s2").unwrap();
    rw.shared_write("base.txt", "base");
    let base = rw.versions.work_sync("w", &[], 1).unwrap().commit.unwrap();
    rw.versions.work_status("w", "a", "s1").unwrap();
    rw.write("a", "a.txt", "a");
    add(&rw, "a.txt");
    let mine = rw
        .versions
        .work_commit_staged("w", "a", "s1", &commit_req(&[], &[], "a local", 2))
        .unwrap();

    let targets = rw.versions.work_history_targets("w").unwrap();
    assert_eq!(targets.len(), 3, "主线 + 两个 agent work");
    assert!(targets[0].is_main && targets[0].label == "主线");
    assert_eq!(targets[0].head.as_ref().map(|h| h.id), Some(base));
    let a = targets
        .iter()
        .find(|t| !t.is_main && t.label == "a")
        .unwrap();
    let b = targets
        .iter()
        .find(|t| !t.is_main && t.label == "b")
        .unwrap();
    assert_eq!(a.head.as_ref().map(|h| h.id), Some(mine.id));
    assert!(
        b.head.is_none(),
        "没有提交的 work 也在清单里并如实给空 head"
    );

    let main = rw
        .versions
        .work_history_page("w", &targets[0].id, 1, 20, None)
        .unwrap();
    assert_eq!(main.total_items, 1, "主线页只有主线提交，不含 a 的本地提交");
    assert_eq!(main.commits[0].id, base);
    let session = rw
        .versions
        .work_history_page("w", &a.id, 1, 20, None)
        .unwrap();
    assert_eq!(
        session.commits.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![mine.id, base],
        "会话页是该 work 自己的链：有自己的本地提交和它所基于的主线提交"
    );
    assert!(
        session
            .commits
            .iter()
            .find(|c| c.id == base)
            .unwrap()
            .pushed
    );
    assert!(
        !session
            .commits
            .iter()
            .find(|c| c.id == mine.id)
            .unwrap()
            .pushed
    );
    assert!(
        rw.versions
            .work_history_page("w", &targets[0].id, 2, 20, Some(&session.view))
            .is_err(),
        "会话 work 的 view 不能拿来翻主线"
    );

    rw.shared_write("main2.txt", "2");
    let main2 = rw.versions.work_sync("w", &[], 3).unwrap().commit.unwrap();
    let report = rw
        .versions
        .work_history_squash(
            "w",
            &HistorySquashRequest {
                range: HistorySquashRange::All,
                message: "用户重建".to_string(),
                author: "user".to_string(),
                time: 4,
            },
        )
        .unwrap();
    assert_eq!(report.folded, 2);
    let targets = rw.versions.work_history_targets("w").unwrap();
    let main = rw
        .versions
        .work_history_page("w", &targets[0].id, 1, 20, None)
        .unwrap();
    assert_eq!(main.total_items, 1, "重建后主线页只剩新的一条");
    assert_eq!(main.commits[0].id, report.head);
    assert_ne!(report.head, main2);
    assert_eq!(targets[0].head.as_ref().map(|h| h.id), Some(report.head));
    let a = targets
        .iter()
        .find(|t| !t.is_main && t.label == "a")
        .unwrap();
    assert_eq!(a.head.as_ref().map(|h| h.id), Some(mine.id));
    let session = rw
        .versions
        .work_history_page("w", &a.id, 1, 20, None)
        .unwrap();
    assert_eq!(
        session.commits.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![mine.id, base],
        "主线重建不删会话 work 的旧链；它留在所选 work 自己的页里"
    );
    assert!(!session.commits.iter().any(|c| c.id == report.head));
}

/// 目的：用户重建主线不必先处理 agent；会话 work 的同步基线保留，下一次 work_push_squash 自动接上新主线。
#[test]
pub(crate) fn main_history_rebuild_leaves_session_work_to_follow_via_push_squash() {
    use crate::units::business::versions::api::{
        HistorySquashRange, HistorySquashRequest, SquashPushRequest,
    };
    let rw = real_work("history-follow", &["a"]);
    rw.shared_write("a.txt", "a");
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.shared_write("b.txt", "b");
    rw.versions.work_sync("w", &[], 2).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    rw.write("a", "one.txt", "one");
    add(&rw, "one.txt");
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "one", 3))
        .unwrap();
    rw.write("a", "two.txt", "two");
    add(&rw, "two.txt");
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "two", 4))
        .unwrap();
    rw.shared_write("main-only.txt", "main");
    rw.versions.work_sync("w", &[], 5).unwrap();
    let report = rw
        .versions
        .work_history_squash(
            "w",
            &HistorySquashRequest {
                range: HistorySquashRange::All,
                message: "用户重建主线".to_string(),
                author: "user".to_string(),
                time: 6,
            },
        )
        .unwrap();
    assert_eq!(report.folded, 3);
    let main_head = rw.versions.work_head("w").unwrap();
    let before = rw.versions.work_status("w", "a", "s").unwrap();
    assert_ne!(before.branch, main_head, "用户动作不要求会话先同步");
    let pushed = rw
        .versions
        .work_push_squash(
            "w",
            "a",
            "s",
            &SquashPushRequest {
                message: "会话跟随主线".to_string(),
                author: "a".to_string(),
                time: 7,
            },
        )
        .unwrap();
    assert_eq!(pushed.folded, 2);
    assert_eq!(pushed.commit, rw.versions.work_head("w").unwrap());
    let after = rw.versions.work_status("w", "a", "s").unwrap();
    assert_eq!(after.head, after.branch);
    assert_eq!((after.ahead, after.behind), (0, 0));
    assert_eq!(rw.shared_read("one.txt"), "one");
    assert_eq!(rw.shared_read("two.txt"), "two");
    assert_eq!(rw.shared_read("main-only.txt"), "main");
}

/// 目的：ignore add 不只改主线，也传播到已存在的会话 work；op=list 不写任何候选。
#[test]
pub(crate) fn work_ignore_add_propagates_to_session_work_homes() {
    let rw = real_work("ignore-sessions", &["a"]);
    rw.versions.work_status("w", "a", "s").unwrap();
    let home = rw.session_work_home("w", "a");
    let rules = home.join(".workignore");
    assert!(rules.is_file(), "status 应已初始化会话 work 及其种子名单");
    let before = std::fs::read_to_string(&rules).unwrap();
    assert_eq!(
        rw.versions
            .work_ignore("w", "list", &[])
            .unwrap()
            .rules
            .len(),
        before.lines().count()
    );
    rw.versions
        .work_ignore("w", "add", &["*.probe-session".to_string()])
        .unwrap();
    assert!(
        std::fs::read_to_string(&rules)
            .unwrap()
            .contains("*.probe-session")
    );
    rw.versions
        .work_ignore("w", "add", &["*.probe-second".to_string()])
        .unwrap();
    assert!(
        std::fs::read_to_string(&rules)
            .unwrap()
            .contains("*.probe-second")
    );
}

/// 目的：work_recover 会真正走到 work 服务；不存在的 work 要报错而不是静默成功。
#[test]
pub(crate) fn work_recover_propagates_unknown_work_errors() {
    let rw = real_work("work-recover", &["a"]);
    assert!(rw.versions.work_recover("w").is_ok());
    assert!(rw.versions.work_recover("no-such-work").is_err());
}

/// 目的：diff scope 的对外文本名是稳定的，并能 parse 往返。
#[test]
pub(crate) fn diff_scope_names_are_stable() {
    for (text, scope) in [
        ("working", DiffScope::Working),
        ("staged", DiffScope::Staged),
        ("branch", DiffScope::Branch),
        ("commit", DiffScope::Commit),
    ] {
        assert_eq!(scope.as_str(), text);
        assert_eq!(DiffScope::parse(text).unwrap(), scope);
    }
}
