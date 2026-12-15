//! 目的：共享工作树自动提交与策略：改动直接记入主 work，不经过会话 work。
//! 管：work_auto_commit 的路径范围、空改动、署名与删除；共享策略挂自动提交驱动。
//! 不管：独立工作树暂存与推送（stage.rs / status.rs）。
//! 联动：docs/versions/README.md；夹具在 tests/doubles/assembly.rs。

use crate::tests::workspace::support::*;
use std::sync::Arc;

#[test]
pub(crate) fn shared_worktree_auto_commit_lands_on_main() {
    let rw = real_work("shared-auto", &["a"]);
    rw.shared_write("a.txt", "v1");
    rw.shared_write("b.txt", "v1");
    let first = rw
        .versions
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&["a.txt"], &[], "自动提交（工具写入）", 10),
        )
        .unwrap();
    let first_id = first.commit.expect("写入后要有一条主 work 提交");
    assert_eq!(rw.versions.work_head("w").unwrap(), Some(first_id));
    let view = rw.versions.work_commit_view("w", first_id).unwrap();
    assert_eq!(view.author, "a");
    assert_eq!(view.message, "自动提交（工具写入）");
    assert_eq!(view.changes.len(), 1, "只提交点名路径");
    assert_eq!(view.changes[0].path, "a.txt");

    let second = rw
        .versions
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &[], "自动提交（工具批次）", 12),
        )
        .unwrap();
    let second_id = second.commit.expect("整树模式要补上 b.txt");
    assert_eq!(rw.versions.work_head("w").unwrap(), Some(second_id));
    let view = rw.versions.work_commit_view("w", second_id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].path, "b.txt");

    let noop = rw
        .versions
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &[], "自动提交（工具批次）", 11),
        )
        .unwrap();
    assert_eq!(noop.commit, None, "没有差异不造空提交");

    std::fs::remove_file(rw.shared.join("a.txt")).unwrap();
    let deleted = rw
        .versions
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &["a.txt"], "自动提交（工具写入）", 13),
        )
        .unwrap();
    let id = deleted.commit.expect("删除也要自动提交");
    assert_eq!(rw.versions.work_head("w").unwrap(), Some(id));
    let view = rw.versions.work_commit_view("w", id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].path, "a.txt");
    assert_eq!(
        view.changes[0].kind,
        crate::units::business::versions::api::ChangeKind::Delete
    );
}

#[test]
pub(crate) fn shared_policy_offers_only_the_auto_commit_driver() {
    let rw = real_work("shared-policy", &["a"]);
    let policy = crate::units::business::versions::api::shared_policy(Arc::clone(&rw.versions));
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
    assert!(plan.handlers.is_empty());
    assert!(plan.driver.is_some(), "共享工作树要在回合边界自动提交");
}
