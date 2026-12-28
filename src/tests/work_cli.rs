//! 目的：work 一级资源的端到端用例：实例/根分离、独占、暂存提交、上游推送/拉取与独立 CLI 行为。
//! 管：独立 work CLI 经 `versions::api::work_cli_execute` 的端到端路径（真实文件系统隔离根），以及 work 库的锚点/fork/合入主线契约。
//! 不管：产品工作区/会话集成（产品侧测试）。
//! 联动：`versions::api::work_cli_execute` 与 `commands.yaml` 的统一声明；`solomni_work` 的公开库契约。

use crate::units::business::versions::api::work_cli_execute;
use serde_json::{Value, json};
use solomni_work::api::{CommitRequest, SquashPushRequest};
use solomni_work::{LocalBackend, WorkService};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 目的：本用例独占的隔离根（`target/test-scratch/contract/` 下，开跑先清空）。
fn temp(prefix: &str) -> PathBuf {
    crate::tests::scratch(&format!("work-cli-{prefix}"))
}

fn arg(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// 目的：按统一命令声明执行一条独立 work CLI 命令；`home` 是每条命令都有的统一参数。
fn invoke(home: &Path, command: &str, extra: Value, json_output: bool) -> (i32, String, String) {
    let id = format!("work_cli_{}", command.replace('-', "_"));
    let mut args = extra
        .as_object()
        .cloned()
        .unwrap_or_else(|| panic!("work {command} 的参数必须是对象"));
    args.insert("home".to_string(), json!(arg(home)));
    let out = work_cli_execute(&id, &Value::Object(args), json_output)
        .unwrap_or_else(|| panic!("未知的 work 命令：{id}"));
    (out.code, out.stdout, out.stderr)
}

fn work(home: &Path, command: &str, extra: Value) -> (i32, String, String) {
    invoke(home, command, extra, false)
}

fn work_json(home: &Path, command: &str, extra: Value) -> (i32, String, String) {
    invoke(home, command, extra, true)
}

fn json_of(out: &str) -> Value {
    serde_json::from_str(out).expect("work 命令的 JSON 回执")
}

fn info(home: &Path) -> Value {
    let (code, out, err) = work_json(home, "info", json!({}));
    assert_eq!(code, 0, "{out}{err}");
    json_of(&out)
}

fn head(home: &Path) -> Option<u64> {
    info(home)["head"]
        .as_str()
        .map(|s| s.parse().expect("提交号是十进制字符串"))
}

fn log_json(home: &Path, limit: u32) -> Value {
    let (code, out, err) = work_json(home, "log", json!({ "limit": limit }));
    assert_eq!(code, 0, "{out}{err}");
    json_of(&out)
}

fn status_json(home: &Path) -> Value {
    let (code, out, err) = work_json(home, "status", json!({}));
    assert_eq!(code, 0, "{out}{err}");
    json_of(&out)
}

fn show(home: &Path, id: u64) -> Result<Value, String> {
    let (code, out, err) = work_json(home, "show", json!({ "id": id.to_string() }));
    if code == 0 {
        Ok(json_of(&out))
    } else {
        Err(err)
    }
}

fn parent(home: &Path, id: u64) -> Option<u64> {
    show(home, id).expect("该提交应可见")["parent"]
        .as_str()
        .map(|s| s.parse().expect("提交号是十进制字符串"))
}

fn init(base: &Path, name: &str) -> (PathBuf, PathBuf) {
    let root = base.join(format!("{name}-root"));
    let home = base.join(format!("{name}-config")).join(".work");
    fs::create_dir_all(&root).unwrap();
    let (code, out, err) = work(&home, "init", json!({ "root": arg(&root) }));
    assert_eq!(code, 0, "{out}{err}");
    (home, root)
}

#[test]
fn init_keeps_work_config_out_of_the_branch_root() {
    let base = temp("init");
    let (home, root) = init(&base, "a");
    assert!(home.join("config.yaml").is_file());
    assert!(!root.join(".work").exists(), "root 不出现 .work");
    let (code, out, err) = work(&home, "info", json!({}));
    assert_eq!(code, 0, "{err}");
    let root_s = root.to_string_lossy().replace('\\', "/");
    assert!(out.contains(&root_s), "{out}");
    assert_eq!(info(&home)["root"].as_str(), Some(root_s.as_str()));
}

#[test]
fn one_root_has_only_one_work_instance() {
    let base = temp("exclusive");
    let (home_a, root) = init(&base, "a");
    let other_home = base.join("b-config").join(".work");
    let (code, _out, err) = work(&other_home, "init", json!({ "root": arg(&root) }));
    assert_ne!(code, 0);
    assert!(err.contains("已被另一个 work 占用"), "{err}");
    let (code, _out, err) = work(&home_a, "status", json!({}));
    assert_eq!(code, 0, "{err}");
}

#[test]
fn add_commit_status_log_and_diff_work_standalone() {
    let base = temp("flow");
    let (home, root) = init(&base, "a");
    fs::write(root.join("a.txt"), "v1").unwrap();
    let (code, _out, err) = work(&home, "add", json!({ "paths": ["a.txt"] }));
    assert_eq!(code, 0, "{err}");
    let (code, _out, err) = work(&home, "commit", json!({ "message": "v1" }));
    assert_eq!(code, 0, "{err}");
    fs::write(root.join("a.txt"), "v2").unwrap();
    let (code, out, err) = work(&home, "status", json!({}));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("未暂存改动（1）"), "{out}");
    let (code, out, err) = work(&home, "diff", json!({ "scope": "working" }));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("-v1") && out.contains("+v2"), "{out}");
    fs::write(root.join("a.txt"), "v1").unwrap();
    let (code, out, err) = work(&home, "log", json!({}));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("v1"), "{out}");
}

#[test]
fn push_and_pull_move_commits_between_branch_instances() {
    let base = temp("upstream");
    let (up_home, up_root) = init(&base, "ws");
    fs::write(up_root.join("base.txt"), "base").unwrap();
    let (code, _o, err) = work(&up_home, "add", json!({ "paths": ["base.txt"] }));
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = work(&up_home, "commit", json!({ "message": "base" }));
    assert_eq!(code, 0, "{err}");

    let (child_home, child_root) = init(&base, "child");
    let (code, _o, err) = work(
        &child_home,
        "set-upstream",
        json!({ "upstream": arg(&up_home) }),
    );
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = work(&child_home, "pull", json!({}));
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        fs::read_to_string(child_root.join("base.txt")).unwrap(),
        "base"
    );

    fs::write(child_root.join("child.txt"), "child").unwrap();
    let (code, _o, err) = work(&child_home, "add", json!({ "paths": ["child.txt"] }));
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = work(&child_home, "commit", json!({ "message": "child" }));
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = work(&child_home, "push", json!({}));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("重放 1 条提交"), "{out}");
    assert_eq!(
        fs::read_to_string(up_root.join("child.txt")).unwrap(),
        "child"
    );

    let (other_home, _other_root) = init(&base, "other");
    let (code, _o, err) = work(
        &other_home,
        "set-upstream",
        json!({ "upstream": arg(&up_home) }),
    );
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = work(&other_home, "pull", json!({}));
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = work(&up_home, "log", json!({}));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("child"), "{out}");
    assert!(!out.contains("other-root"), "{out}");
}

#[test]
fn push_conflict_is_reported_without_touching_upstream() {
    let base = temp("conflict");
    let (up_home, up_root) = init(&base, "ws");
    fs::write(up_root.join("a.txt"), "base").unwrap();
    assert_eq!(work(&up_home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(work(&up_home, "commit", json!({ "message": "base" })).0, 0);

    let (child_home, child_root) = init(&base, "child");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );
    assert_eq!(work(&child_home, "pull", json!({})).0, 0);
    fs::write(child_root.join("a.txt"), "mine").unwrap();
    assert_eq!(work(&child_home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(
        work(&child_home, "commit", json!({ "message": "mine" })).0,
        0
    );

    fs::write(up_root.join("a.txt"), "theirs").unwrap();
    assert_eq!(work(&up_home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(
        work(&up_home, "commit", json!({ "message": "theirs" })).0,
        0
    );
    let before = head(&up_home).expect("上游头");

    let (code, _out, err) = work(&child_home, "push", json!({}));
    assert_ne!(code, 0);
    assert!(err.contains("冲突"), "{err}");
    assert_eq!(head(&up_home), Some(before));
    assert_eq!(fs::read_to_string(up_root.join("a.txt")).unwrap(), "theirs");
    let marked = fs::read_to_string(child_root.join("a.txt")).unwrap();
    assert!(
        marked.contains("<<<<<<< local") && marked.contains(">>>>>>> upstream"),
        "{marked}"
    );
    let (code, out, err) = work(&child_home, "status", json!({}));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("进行中的 push 冲突"), "{out}");
    assert!(out.contains("a.txt"), "{out}");

    fs::write(child_root.join("a.txt"), "resolved").unwrap();
    let (code, out, err) = work(&child_home, "push", json!({}));
    assert_ne!(code, 0, "未 add 不能直接续做：{out}{err}");
    let (code, _out, err) = work(&child_home, "add", json!({ "paths": ["a.txt"] }));
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = work(&child_home, "push", json!({}));
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        fs::read_to_string(up_root.join("a.txt")).unwrap(),
        "resolved"
    );
    assert_ne!(head(&up_home), Some(before));
    let (code, out, err) = work(&child_home, "status", json!({}));
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains("进行中的"), "{out}");
}

#[test]
fn snapshot_does_not_move_head_and_fork_checks_it_out_in_a_new_work() {
    let base = temp("snapshot");
    let (home, root) = init(&base, "src");
    fs::write(root.join("a.txt"), "v1").unwrap();
    assert_eq!(work(&home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(work(&home, "commit", json!({ "message": "v1" })).0, 0);
    let svc = WorkService::local();
    let head_before = head(&home).expect("分支头");
    fs::write(root.join("a.txt"), "v2").unwrap();
    let snap = svc
        .snapshot(
            &home,
            &CommitRequest {
                message: "anchor".to_string(),
                author: "a".to_string(),
                time: 99,
            },
        )
        .unwrap();
    assert_eq!(head(&home), Some(head_before), "快照不移动分支头");
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "v2");

    let fork_home = base.join("fork-config").join(".work");
    let fork_root = base.join("fork-root");
    svc.fork_from(&home, &fork_home, &fork_root, snap.id)
        .unwrap();
    assert_eq!(fs::read_to_string(fork_root.join("a.txt")).unwrap(), "v2");
    assert_eq!(head(&fork_home), Some(snap.id));
    assert!(log_json(&fork_home, 10)["total"].as_u64().unwrap() >= 2);
}

#[test]
fn local_backend_can_keep_root_registry_inside_a_caller_directory() {
    let base = temp("state-root");
    let state = base.join("state");
    let svc = WorkService::with_backend(Arc::new(LocalBackend::with_state_root(state.clone())));
    let root = base.join("root");
    let home = base.join("config").join(".work");
    fs::create_dir_all(&root).unwrap();
    svc.init(&home, &root).unwrap();
    let claim = state.join("roots");
    assert!(claim.is_dir());
    assert_eq!(fs::read_dir(claim).unwrap().count(), 1);
    // 后续打开仍只经这个登记目录通过。
    assert!(svc.info(&home).is_ok());
}

/// 目的：公开 JSON 回执里的提交号必须是十进制字符串，避免 JavaScript 在 2^53 以上丢精度。
#[test]
fn json_output_serializes_commit_ids_as_decimal_strings() {
    use solomni_work::api::*;

    let id = 17_899_659_951_630_495_673u64;
    let parent = 10_978_237_220_942_666_000u64;
    let id_text = id.to_string();
    let parent_text = parent.to_string();
    let at = |v: &serde_json::Value, path: &str| v[path].as_str().map(str::to_string);

    let info = WorkInfo {
        home: "h".into(),
        id: "i".into(),
        root: "r".into(),
        upstream: None,
        head: Some(id),
        upstream_head: Some(parent),
    };
    let v = serde_json::to_value(&info).unwrap();
    assert_eq!(at(&v, "head"), Some(id_text.clone()));
    assert_eq!(at(&v, "upstream_head"), Some(parent_text.clone()));

    let commit = CommitReport {
        id,
        changes: Vec::new(),
    };
    assert_eq!(
        at(&serde_json::to_value(&commit).unwrap(), "id"),
        Some(id_text.clone())
    );

    let push = PushReport {
        upstream_head: Some(id),
        replayed: 0,
        changes: Vec::new(),
        unpushed: 0,
    };
    assert_eq!(
        at(&serde_json::to_value(&push).unwrap(), "upstream_head"),
        Some(id_text.clone())
    );

    let pull = PullReport {
        local_head: Some(id),
        upstream_head: None,
        replayed: 0,
        aligned: true,
    };
    let v = serde_json::to_value(&pull).unwrap();
    assert_eq!(at(&v, "local_head"), Some(id_text.clone()));
    assert!(v["upstream_head"].is_null());

    let status = WorkStatus {
        local_head: Some(id),
        upstream_head: Some(parent),
        ahead: 1,
        behind: 0,
        staged: Vec::new(),
        unstaged: Vec::new(),
        untracked: Vec::new(),
        external_dirty: Vec::new(),
        replay: None,
    };
    let v = serde_json::to_value(&status).unwrap();
    assert_eq!(at(&v, "local_head"), Some(id_text.clone()));
    assert_eq!(at(&v, "upstream_head"), Some(parent_text.clone()));

    let log = WorkLog {
        head: Some(CommitSummary {
            id,
            author: "a".into(),
            time: 1,
            message: "m".into(),
        }),
        commits: vec![WorkLogEntry {
            id,
            parent: Some(parent),
            author: "a".into(),
            time: 1,
            message: "m".into(),
            changes: 1,
            on_head: true,
            in_upstream: false,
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

    let detail = CommitDetail {
        id,
        parent: Some(parent),
        author: "a".into(),
        time: 1,
        message: "m".into(),
        changes: Vec::new(),
        changes_truncated: false,
    };
    let v = serde_json::to_value(&detail).unwrap();
    assert_eq!(at(&v, "id"), Some(id_text.clone()));
    assert_eq!(at(&v, "parent"), Some(parent_text));

    let sync = SyncReport {
        commit: Some(id),
        changes: Vec::new(),
        unchanged: Vec::new(),
        missing: Vec::new(),
    };
    assert_eq!(
        at(&serde_json::to_value(&sync).unwrap(), "commit"),
        Some(id_text)
    );
}

/// 目的：独立 CLI 的 --json 回执与公开 DTO 同口径，提交号一律十进制字符串。
#[test]
fn cli_json_outputs_commit_ids_as_strings() {
    let base = temp("json-id");
    let (home, root) = init(&base, "a");
    fs::write(root.join("a.txt"), "v1").unwrap();
    assert_eq!(work(&home, "add", json!({ "paths": ["a.txt"] })).0, 0);

    let (code, out, err) = work_json(&home, "commit", json!({ "message": "v1" }));
    assert_eq!(code, 0, "{err}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    let id = report["id"]
        .as_str()
        .expect("commit 回执的 id 必须是字符串")
        .to_string();
    assert_eq!(id.parse::<u64>().unwrap(), head(&home).unwrap());

    let (code, out, err) = work_json(&home, "log", json!({}));
    assert_eq!(code, 0, "{err}");
    let log: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(log["head"]["id"].as_str(), Some(id.as_str()));
    assert_eq!(log["commits"][0]["id"].as_str(), Some(id.as_str()));

    let (code, out, err) = work_json(&home, "show", json!({ "id": id }));
    assert_eq!(code, 0, "{err}");
    let detail: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(detail["id"].as_str(), Some(id.as_str()));

    let (code, out, err) = work_json(&home, "status", json!({}));
    assert_eq!(code, 0, "{err}");
    let status: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(status["local_head"].as_str(), Some(id.as_str()));
}

#[test]
fn clone_copies_the_upstream_working_tree_without_changing_version_state() {
    let base = temp("clone");
    let (up_home, up_root) = init(&base, "up");
    fs::write(up_root.join("a.txt"), "甲").unwrap();
    assert_eq!(work(&up_home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(work(&up_home, "commit", json!({ "message": "base" })).0, 0);
    fs::create_dir_all(up_root.join("sub")).unwrap();
    fs::create_dir_all(up_root.join("node_modules")).unwrap();
    let bin: Vec<u8> = (0u8..=255).collect();
    fs::write(up_root.join("sub").join("b.bin"), &bin).unwrap();
    fs::write(up_root.join("node_modules").join("dep.js"), "依赖").unwrap();
    fs::write(up_root.join(".env"), "SECRET=1").unwrap();
    let up_head = head(&up_home).expect("上游头");

    let (child_home, child_root) = init(&base, "child");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );
    let before = head(&child_home);
    let (code, out, err) = work(&child_home, "clone", json!({}));
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains(".clone/test"), "{out}");

    let copy = child_root.join(".clone").join("test");
    assert_eq!(fs::read(copy.join("a.txt")).unwrap(), "甲".as_bytes());
    assert_eq!(fs::read(copy.join("sub").join("b.bin")).unwrap(), bin);
    assert_eq!(
        fs::read_to_string(copy.join("node_modules").join("dep.js")).unwrap(),
        "依赖"
    );
    assert_eq!(fs::read_to_string(copy.join(".env")).unwrap(), "SECRET=1");
    assert_eq!(head(&child_home), before);
    assert_eq!(head(&up_home), Some(up_head));
    assert!(!up_root.join(".clone").exists(), "clone 不该写 upstream");
}

#[test]
fn clone_paths_subset_and_clean_control_the_copy() {
    let base = temp("clone-paths");
    let (up_home, up_root) = init(&base, "up");
    fs::create_dir_all(up_root.join("sub")).unwrap();
    fs::write(up_root.join("a.txt"), "a").unwrap();
    fs::write(up_root.join("sub").join("b.txt"), "b").unwrap();
    let (child_home, child_root) = init(&base, "child");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );

    let (code, out, err) = work(
        &child_home,
        "clone",
        json!({ "label": "subset", "paths": ["sub", "missing.txt"] }),
    );
    assert_eq!(code, 0, "{out}{err}");
    let copy = child_root.join(".clone").join("subset");
    assert!(copy.join("sub").join("b.txt").is_file());
    assert!(!copy.join("a.txt").exists());
    assert!(out.contains("missing.txt"), "{out}");

    let (code, out, err) = work(
        &child_home,
        "clone",
        json!({ "label": "subset", "clean": true }),
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(!copy.exists());
    let (code, out, _) = work(
        &child_home,
        "clone",
        json!({ "label": "subset", "clean": true }),
    );
    assert_eq!(code, 0);
    assert!(out.contains("不存在"), "{out}");

    let (code, _, err) = work(&child_home, "clone", json!({ "label": "../escape" }));
    assert_ne!(code, 0);
    assert!(err.contains("副本名不合法"), "{err}");
    let (code, _, err) = work(&child_home, "clone", json!({ "label": "a/b" }));
    assert_ne!(code, 0);
    assert!(err.contains("单层"), "{err}");

    let (noup_home, _noup_root) = init(&base, "noup");
    let (code, _, err) = work(&noup_home, "clone", json!({}));
    assert_ne!(code, 0);
    assert!(err.contains("upstream"), "{err}");
}

/// 目的：work CLI 的机器可读契约来自统一命令声明，与 help 同源且不触发执行。
#[test]
fn cli_schema_is_machine_readable_and_does_not_execute() {
    use crate::presentation::cli::catalog;

    let op = |id: &str| {
        catalog::ops()
            .ops()
            .iter()
            .find(|op| op.id == id)
            .unwrap_or_else(|| panic!("命令目录里没有 {id}"))
    };
    let commit = catalog::schema_op(op("work_cli_commit"));
    assert_eq!(commit["id"], "work_cli_commit");
    assert_eq!(commit["command"], "solomni work commit");
    assert_eq!(commit["params"]["message"]["required"], true);
    assert!(
        commit["usage"]
            .as_str()
            .unwrap()
            .contains("solomni work commit")
    );
    assert!(
        commit["help"]
            .as_str()
            .unwrap()
            .contains("solomni work commit")
    );

    let root = catalog::schema_group(&["work"]).expect("work 资源有 schema");
    assert!(root["commands"].as_array().unwrap().iter().any(|c| {
        c["usage"]
            .as_str()
            .unwrap()
            .starts_with("solomni work clone")
    }));

    let clone = catalog::schema_op(op("work_cli_clone"));
    assert_eq!(clone["params"]["label"]["default"], "test");
    assert_eq!(clone["params"]["clean"]["type"], "boolean");

    let history = catalog::schema_op(op("work_cli_history"));
    assert_eq!(history["id"], "work_cli_history");
    assert_eq!(history["params"]["message"]["required"], true);
    assert_eq!(history["params"]["all"]["type"], "boolean");
}

fn commit_named(home: &Path, root: &Path, name: &str, text: &str, message: &str) -> u64 {
    fs::write(root.join(name), text).unwrap();
    let (code, out, err) = work(home, "add", json!({ "paths": [name] }));
    assert_eq!(code, 0, "{out}{err}");
    let (code, out, err) = work(home, "commit", json!({ "message": message }));
    assert_eq!(code, 0, "{out}{err}");
    let new_head = head(home).expect("提交后有分支头");
    assert!(out.contains(&new_head.to_string()), "{out}");
    new_head
}

fn seeded_history(base: &Path, prefix: &str) -> (PathBuf, PathBuf, Vec<u64>) {
    let (home, root) = init(base, prefix);
    let mut ids = Vec::new();
    for (i, name) in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
        .iter()
        .enumerate()
    {
        ids.push(commit_named(
            &home,
            &root,
            name,
            &format!("v{}", i + 1),
            &format!("提交 {}", i + 1),
        ));
    }
    (home, root, ids)
}

#[test]
fn history_squash_all_last_and_range_rewrite_the_head_chain() {
    let base = temp("squash-range");

    let (home, root, ids) = seeded_history(&base, "all");
    let (code, out, err) = work(
        &home,
        "history",
        json!({ "subcommand": "squash", "all": true, "message": "重新开始" }),
    );
    assert_eq!(code, 0, "{out}{err}");
    let new_head = head(&home).expect("重建后有分支头");
    assert_ne!(new_head, ids[4]);
    assert!(out.contains("5"), "{out}");
    let log = log_json(&home, 20);
    assert_eq!(log["total"], 1);
    assert_eq!(log["commits"][0]["message"], "重新开始");
    assert!(log["commits"][0]["parent"].is_null());
    for (i, name) in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
        .iter()
        .enumerate()
    {
        assert_eq!(
            fs::read_to_string(root.join(name)).unwrap(),
            format!("v{}", i + 1)
        );
    }
    assert!(show(&home, ids[0]).is_err(), "被重建掉的提交应从历史里消失");

    let (home, _root, ids) = seeded_history(&base, "last");
    let (code, out, err) = work(
        &home,
        "history",
        json!({ "subcommand": "squash", "last": 2, "message": "最近两条" }),
    );
    assert_eq!(code, 0, "{out}{err}");
    let report = log_json(&home, 20);
    assert_eq!(report["total"], 4);
    let new_head = head(&home).expect("重建后有分支头");
    assert_ne!(new_head, ids[4]);
    assert_eq!(parent(&home, new_head), Some(ids[2]));
    assert!(show(&home, ids[3]).is_err());
    assert!(show(&home, ids[4]).is_err());
    assert!(show(&home, ids[2]).is_ok(), "范围的边界父提交保留");

    let (home, _root, ids) = seeded_history(&base, "range");
    let range = format!("{}..{}", ids[1], ids[4]);
    let (code, out, err) = work(
        &home,
        "history",
        json!({ "subcommand": "squash", "range": range, "message": "中间三条" }),
    );
    assert_eq!(code, 0, "{out}{err}");
    let new_head = head(&home).expect("重建后有分支头");
    assert_eq!(
        parent(&home, new_head),
        Some(ids[1]),
        "base 排除，新提交接在 base 后面"
    );
    assert_eq!(log_json(&home, 20)["total"], 3);
    assert!(show(&home, ids[2]).is_err());
    assert!(show(&home, ids[1]).is_ok());
}

#[test]
fn history_squash_validates_range_selectors_upstream_and_staging() {
    let base = temp("squash-invalid");
    let (home, root, ids) = seeded_history(&base, "invalid");
    let before = head(&home).expect("分支头");
    let range = format!("{}..{}", ids[2], ids[1]);
    let cases: Vec<Value> = vec![
        json!({ "subcommand": "squash", "last": 1, "message": "x" }),
        json!({ "subcommand": "squash", "range": range, "message": "x" }),
        json!({ "subcommand": "squash", "all": true }),
        json!({ "subcommand": "squash", "all": true, "last": 2, "message": "x" }),
    ];
    for args in cases {
        let (code, _stdout, _stderr) = work(&home, "history", args.clone());
        assert_ne!(code, 0, "{args:?} 应被拒绝");
        assert_eq!(head(&home), Some(before), "失败不能改 HEAD");
    }

    fs::write(root.join("a.txt"), "staged").unwrap();
    assert_eq!(work(&home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    let (code, _out, err) = work(
        &home,
        "history",
        json!({ "subcommand": "squash", "all": true, "message": "x" }),
    );
    assert_ne!(code, 0);
    assert!(err.contains("暂存区"), "{err}");
    assert_eq!(head(&home), Some(before));

    let (up_home, up_root) = init(&base, "up-invalid");
    commit_named(&up_home, &up_root, "main.txt", "main", "main 1");
    let (child_home, child_root) = init(&base, "child-invalid");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );
    assert_eq!(work(&child_home, "pull", json!({})).0, 0);
    commit_named(&child_home, &child_root, "x.txt", "x", "local 1");
    commit_named(&child_home, &child_root, "y.txt", "y", "local 2");
    let (code, _out, err) = work(
        &child_home,
        "history",
        json!({ "subcommand": "squash", "all": true, "message": "x" }),
    );
    assert_ne!(code, 0);
    assert!(err.contains("上游"), "{err}");
    let (code, out, err) = work(
        &child_home,
        "history",
        json!({ "subcommand": "squash", "last": 2, "message": "本地两条" }),
    );
    assert_eq!(code, 0, "{out}{err}");
}

#[test]
fn squash_push_uses_the_sync_base_after_the_mainline_is_rebuilt() {
    let base = temp("squash-main-rebuild");
    let svc = WorkService::local();
    let (up_home, up_root) = init(&base, "up-rebuild");
    commit_named(&up_home, &up_root, "base.txt", "base", "base");
    let (child_home, child_root) = init(&base, "child-rebuild");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );
    assert_eq!(work(&child_home, "pull", json!({})).0, 0);
    let local1 = commit_named(&child_home, &child_root, "one.txt", "one", "one");
    let local2 = commit_named(&child_home, &child_root, "two.txt", "two", "two");
    commit_named(&up_home, &up_root, "main.txt", "main", "main moved");
    let (code, out, err) = work(
        &up_home,
        "history",
        json!({ "subcommand": "squash", "all": true, "message": "主线重建" }),
    );
    assert_eq!(code, 0, "{out}{err}");
    let rebuilt = head(&up_home).expect("重建后的主线头");
    assert!(show(&up_home, rebuilt).is_ok());
    let report = svc
        .push_squash(
            &child_home,
            &SquashPushRequest {
                message: "把会话改动合进主线".into(),
                author: "a".into(),
                time: 123,
            },
        )
        .unwrap();
    assert_eq!(report.folded, 2);
    let new_head = head(&up_home).expect("主线头");
    assert_eq!(report.upstream_head, Some(new_head));
    assert_eq!(head(&child_home), Some(new_head));
    assert_eq!(
        parent(&up_home, new_head),
        Some(rebuilt),
        "主线新增一个提交，不改写主线历史"
    );
    assert!(up_root.join("main.txt").is_file());
    assert_eq!(
        fs::read_to_string(child_root.join("one.txt")).unwrap(),
        "one"
    );
    assert_eq!(
        fs::read_to_string(child_root.join("two.txt")).unwrap(),
        "two"
    );
    let main_log: Vec<String> = log_json(&up_home, 100)["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    let child_log: Vec<String> = log_json(&child_home, 100)["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(child_log, main_log, "成功后会话与主线的可见当前历史一致");
    assert!(show(&child_home, local1).is_err());
    assert!(show(&child_home, local2).is_err());
    let status = status_json(&child_home);
    assert_eq!(status["ahead"], 0);
    assert_eq!(status["behind"], 0);
}

#[test]
fn squash_push_with_no_local_commits_aligns_after_mainline_rebuild() {
    let base = temp("squash-align");
    let svc = WorkService::local();
    let (up_home, up_root) = init(&base, "up-align");
    commit_named(&up_home, &up_root, "a.txt", "a", "a");
    commit_named(&up_home, &up_root, "b.txt", "b", "b");
    let (child_home, _child_root) = init(&base, "child-align");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );
    assert_eq!(work(&child_home, "pull", json!({})).0, 0);
    let (code, out, err) = work(
        &up_home,
        "history",
        json!({ "subcommand": "squash", "all": true, "message": "新历史" }),
    );
    assert_eq!(code, 0, "{out}{err}");
    let rebuilt = head(&up_home).expect("重建后的主线头");
    let report = svc
        .push_squash(
            &child_home,
            &SquashPushRequest {
                message: "同步主线".into(),
                author: "a".into(),
                time: 124,
            },
        )
        .unwrap();
    assert_eq!(report.folded, 0);
    assert_eq!(report.upstream_head, Some(rebuilt));
    assert_eq!(head(&child_home), Some(rebuilt));
    let status = status_json(&child_home);
    assert_eq!(status["ahead"], 0);
    assert_eq!(status["behind"], 0);
}

#[test]
fn squash_push_conflict_leaves_both_heads_and_the_main_worktree_unchanged() {
    let base = temp("squash-conflict");
    let svc = WorkService::local();
    let (up_home, up_root) = init(&base, "up-conflict");
    commit_named(&up_home, &up_root, "a.txt", "base", "base");
    let (child_home, child_root) = init(&base, "child-conflict");
    assert_eq!(
        work(
            &child_home,
            "set-upstream",
            json!({ "upstream": arg(&up_home) })
        )
        .0,
        0
    );
    assert_eq!(work(&child_home, "pull", json!({})).0, 0);
    fs::write(child_root.join("a.txt"), "mine").unwrap();
    assert_eq!(work(&child_home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(
        work(&child_home, "commit", json!({ "message": "mine" })).0,
        0
    );
    fs::write(up_root.join("a.txt"), "theirs").unwrap();
    assert_eq!(work(&up_home, "add", json!({ "paths": ["a.txt"] })).0, 0);
    assert_eq!(
        work(&up_home, "commit", json!({ "message": "theirs" })).0,
        0
    );
    let main_head = head(&up_home);
    let child_head = head(&child_home);
    let err = svc
        .push_squash(
            &child_home,
            &SquashPushRequest {
                message: "不能覆盖主线".into(),
                author: "a".into(),
                time: 55,
            },
        )
        .unwrap_err();
    assert!(err.contains("冲突") && err.contains("a.txt"), "{err}");
    assert_eq!(head(&up_home), main_head);
    assert_eq!(head(&child_home), child_head);
    assert_eq!(fs::read_to_string(up_root.join("a.txt")).unwrap(), "theirs");
    assert_eq!(
        fs::read_to_string(child_root.join("a.txt")).unwrap(),
        "mine"
    );
}
