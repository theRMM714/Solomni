//! 目的：共享工作树（无独立工作树）会话的自动提交：工具写入/删除与整树改动直接记入 main。
//! 管：自动提交的路径范围、空改动无提交、署名与提交说明、共享策略挂驱动。
//! 不管：独立工作树的工作副本与 work_* 工具（`work/commit.rs` / `work/push.rs`）。
//! 联动：`docs/versions/README.md`。

use crate::tests::workspace::support::*;
use std::sync::Arc;

/// 目的：共享工作树的一次工具写入只提交点名的路径；整树模式补上其余改动；没有差异时不造空提交。
#[test]
pub(crate) fn shared_worktree_auto_commit_lands_on_main() {
    use crate::units::business::versions::ports::WorkStore;
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()]).unwrap();
    let shared = shared_of(&ws, "w");
    store.write_under(&shared, "a.txt", b"v1").unwrap();
    store.write_under(&shared, "b.txt", b"v1").unwrap();

    let first = ws
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&["a.txt"], &[], "自动提交（工具写入）", 10),
        )
        .unwrap();
    let first_id = first.commit.expect("写入后要有一条 main 提交");
    assert_eq!(ws.work_head("w").unwrap(), Some(first_id));
    let view = ws.work_commit_view("w", first_id).unwrap();
    assert_eq!(view.author, "a");
    assert_eq!(view.session, "w");
    assert_eq!(view.message, "自动提交（工具写入）：1 条");
    assert_eq!(view.changes.len(), 1, "只提交点名路径");
    assert_eq!(view.changes[0].path, "a.txt");

    let second = ws
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &[], "自动提交（工具批次）", 12),
        )
        .unwrap();
    let second_id = second.commit.expect("整树模式要补上 b.txt");
    assert_eq!(ws.work_head("w").unwrap(), Some(second_id));
    let view = ws.work_commit_view("w", second_id).unwrap();
    assert_eq!(view.message, "自动提交（工具批次）：1 条");
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].path, "b.txt");

    let noop = ws
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &[], "自动提交（工具批次）", 11),
        )
        .unwrap();
    assert_eq!(noop.commit, None, "没有差异不造空提交");

    store.remove_under(&shared, "a.txt").unwrap();
    let deleted = ws
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &["a.txt"], "自动提交（工具写入）", 13),
        )
        .unwrap();
    let deleted_id = deleted.commit.expect("删除也要自动提交");
    assert_eq!(ws.work_head("w").unwrap(), Some(deleted_id));
    let view = ws.work_commit_view("w", deleted_id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].path, "a.txt");
    assert_eq!(
        view.changes[0].kind,
        crate::units::business::versions::api::ChangeKind::Delete
    );
}

/// 目的：共享工作树策略只挂自动提交驱动，不发 work_* 工具，共享区可写。
#[test]
pub(crate) fn shared_policy_offers_only_the_auto_commit_driver() {
    let (ws, _dirs, _store) = work_ws();
    let policy = crate::units::business::versions::api::shared_policy(Arc::clone(&ws.versions));
    assert!(policy.shared_writable());
    assert!(policy.capabilities().is_empty());
    let abilities: Vec<String> = Vec::new();
    let params = serde_json::Value::Null;
    let plan = policy
        .plan(&crate::units::business::workbench::api::PlanRequest {
            bench: None,
            abilities: &abilities,
            params: &params,
        })
        .unwrap();
    assert!(plan.tools.is_empty());
    assert!(plan.handlers.is_empty());
    assert!(plan.driver.is_some(), "共享工作树要在回合边界自动提交");
}
