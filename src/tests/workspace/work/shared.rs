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
    let params = serde_json::Value::Null;
    let plan = policy
        .plan(&crate::units::business::workbench::api::PlanRequest {
            bench: None,
            params: &params,
        })
        .unwrap();
    assert!(plan.handlers.is_empty());
    assert!(plan.driver.is_some(), "共享工作树要在回合边界自动提交");
}

/// 目的：自动提交（整树模式）只收工作区内容；运行期 HOME 缓存、node/npm 缓存与临时目录按种子规则排除。
#[test]
pub(crate) fn shared_auto_commit_skips_runtime_cache_and_scratch_noise() {
    let rw = real_work("shared-noise", &["a"]);
    rw.shared_write("src/keep.txt", "project content");
    rw.shared_write(
        "AppData/Local/Microsoft/Windows/PowerShell/StartupProfileData-NonInteractive",
        "profile",
    );
    rw.shared_write("npm-cache/_logs/debug.log", "cache");
    rw.shared_write("node-compile-cache/abc.bin", "cache");
    rw.shared_write(".tmp/s01/props.js", "scratch");
    rw.shared_write(".solomni/solomni.py", "shim");
    let first = rw
        .versions
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &[], "自动提交（工具批次）", 20),
        )
        .unwrap();
    let id = first.commit.expect("有项目改动就要提交");
    let view = rw.versions.work_commit_view("w", id).unwrap();
    let paths: Vec<&str> = view.changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["src/keep.txt"],
        "运行期缓存与临时目录不能进入工作区内容/自动提交"
    );

    rw.shared_write(
        "AppData/Local/Microsoft/Windows/PowerShell/StartupProfileData-NonInteractive",
        "profile changed again",
    );
    rw.shared_write("node-compile-cache/abc.bin", "cache changed");
    let noop = rw
        .versions
        .work_auto_commit(
            "w",
            "a",
            "w",
            &commit_req(&[], &[], "自动提交（工具批次）", 21),
        )
        .unwrap();
    assert_eq!(noop.commit, None, "只有被忽略的缓存变化时不能造提交");
}

/// 目的：产品版本 DTO 的 JSON 回执把提交号写成十进制字符串，覆盖 JS 精度上限。
#[test]
pub(crate) fn version_json_views_use_decimal_strings_for_commit_ids() {
    use crate::units::business::versions::api as dw;

    let id = 17_899_659_951_630_495_673u64;
    let parent = 10_978_237_220_942_666_000u64;
    let id_text = id.to_string();
    let parent_text = parent.to_string();

    assert_eq!(
        dw::commit_id_arg(&serde_json::json!({}), "commit").unwrap(),
        None
    );
    assert_eq!(
        dw::commit_id_arg(&serde_json::json!({ "commit": null }), "commit").unwrap(),
        None
    );
    assert_eq!(
        dw::commit_id_arg(&serde_json::json!({ "commit": id_text }), "commit").unwrap(),
        Some(id)
    );
    let numeric = dw::commit_id_arg(&serde_json::json!({ "commit": id }), "commit")
        .expect_err("数字提交号不符合字符串契约");
    assert!(numeric.contains("十进制字符串"), "{numeric}");
    let malformed = dw::commit_id_arg(&serde_json::json!({ "commit": "not-a-number" }), "commit")
        .expect_err("非数字字符串要报错");
    assert!(malformed.contains("十进制字符串"), "{malformed}");

    let log = dw::WorkLog {
        head: Some(dw::CommitSummary {
            id,
            author: "a".into(),
            time: 1,
            message: "m".into(),
        }),
        commits: vec![dw::WorkLogEntry {
            id,
            parent: Some(parent),
            author: "a".into(),
            session: "s".into(),
            time: 1,
            message: "m".into(),
            changes: 1,
            on_head: true,
            pushed: false,
        }],
        total: 1,
        truncated: false,
    };
    let v = serde_json::to_value(&log).unwrap();
    assert_eq!(v["head"]["id"].as_str(), Some(id_text.as_str()));
    assert_eq!(v["commits"][0]["id"].as_str(), Some(id_text.as_str()));
    assert_eq!(
        v["commits"][0]["parent"].as_str(),
        Some(parent_text.as_str())
    );

    let detail = dw::CommitDetail {
        id,
        parent: Some(parent),
        author: "a".into(),
        session: "s".into(),
        time: 1,
        message: "m".into(),
        changes: Vec::new(),
        changes_truncated: false,
    };
    let v = serde_json::to_value(&detail).unwrap();
    assert_eq!(v["id"].as_str(), Some(id_text.as_str()));
    assert_eq!(v["parent"].as_str(), Some(parent_text.as_str()));

    let status = dw::WorkStatus {
        head: Some(id),
        branch: Some(parent),
        ahead: 1,
        behind: 0,
        staged: Vec::new(),
        unstaged: Vec::new(),
        untracked: Vec::new(),
        rebase: None,
        external_dirty: Vec::new(),
    };
    let v = serde_json::to_value(&status).unwrap();
    assert_eq!(v["head"].as_str(), Some(id_text.as_str()));
    assert_eq!(v["branch"].as_str(), Some(parent_text.as_str()));

    let sync = dw::SyncReport {
        commit: Some(id),
        changes: Vec::new(),
        unchanged: Vec::new(),
        missing: Vec::new(),
    };
    let v = serde_json::to_value(&sync).unwrap();
    assert_eq!(v["commit"].as_str(), Some(id_text.as_str()));

    let pull = dw::PullReport {
        branch: Some(id),
        replayed: 0,
        aligned: true,
    };
    let v = serde_json::to_value(&pull).unwrap();
    assert_eq!(v["branch"].as_str(), Some(id_text.as_str()));
}
