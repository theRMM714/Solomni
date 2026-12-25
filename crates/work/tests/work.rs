//! 目的：work 一级资源的独立用例：实例/根分离、独占、暂存提交、上游推送/拉取与 CLI 行为。
//! 管：本地后端 + 独立 CLI 的端到端路径（真实文件系统临时目录）；不启动产品。
//! 不管：产品工作区/会话集成（产品侧测试）。

use solomni_work::cli::execute;
use solomni_work::{LocalBackend, WorkService};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn temp(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "solomni-work-test-{prefix}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn arg(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn run(args: &[String]) -> (i32, String, String) {
    let out = execute(args);
    (out.code, out.stdout, out.stderr)
}

fn init(base: &Path, name: &str) -> (PathBuf, PathBuf) {
    let root = base.join(format!("{name}-root"));
    let home = base.join(format!("{name}-config")).join(".work");
    fs::create_dir_all(&root).unwrap();
    let (code, out, err) = run(&[
        "init".into(),
        "--home".into(),
        arg(&home),
        "--root".into(),
        arg(&root),
    ]);
    assert_eq!(code, 0, "{out}{err}");
    (home, root)
}

fn io(home: &Path, args: &[&str]) -> (i32, String, String) {
    let mut full: Vec<String> = vec![args[0].to_string()];
    full.push("--home".into());
    full.push(arg(home));
    full.extend(args[1..].iter().map(|s| s.to_string()));
    run(&full)
}

#[test]
fn init_keeps_work_config_out_of_the_branch_root() {
    let base = temp("init");
    let (home, root) = init(&base, "a");
    assert!(home.join("config.yaml").is_file());
    assert!(!root.join(".work").exists(), "root 不出现 .work");
    let (code, out, err) = io(&home, &["info"]);
    assert_eq!(code, 0, "{err}");
    let root_s = root.to_string_lossy().replace('\\', "/");
    assert!(out.contains(&root_s), "{out}");
    let meta = WorkService::local().load(&home).unwrap();
    assert_eq!(meta.root, root_s);
}

#[test]
fn one_root_has_only_one_work_instance() {
    let base = temp("exclusive");
    let (home_a, root) = init(&base, "a");
    let other_home = base.join("b-config").join(".work");
    let (code, _out, err) = run(&[
        "init".into(),
        "--home".into(),
        arg(&other_home),
        "--root".into(),
        arg(&root),
    ]);
    assert_ne!(code, 0);
    assert!(err.contains("已被另一个 work 占用"), "{err}");
    let (code, _out, err) = io(&home_a, &["status"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn add_commit_status_log_and_diff_work_standalone() {
    let base = temp("flow");
    let (home, root) = init(&base, "a");
    fs::write(root.join("a.txt"), "v1").unwrap();
    let (code, _out, err) = io(&home, &["add", "a.txt"]);
    assert_eq!(code, 0, "{err}");
    let (code, _out, err) = io(&home, &["commit", "-m", "v1"]);
    assert_eq!(code, 0, "{err}");
    fs::write(root.join("a.txt"), "v2").unwrap();
    let (code, out, err) = io(&home, &["status"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("未暂存改动（1）"), "{out}");
    let (code, out, err) = io(&home, &["diff", "working"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("-v1") && out.contains("+v2"), "{out}");
    fs::write(root.join("a.txt"), "v1").unwrap();
    let (code, out, err) = io(&home, &["log"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("v1"), "{out}");
}

#[test]
fn push_and_pull_move_commits_between_branch_instances() {
    let base = temp("upstream");
    let (up_home, up_root) = init(&base, "ws");
    fs::write(up_root.join("base.txt"), "base").unwrap();
    let (code, _o, err) = io(&up_home, &["add", "base.txt"]);
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = io(&up_home, &["commit", "-m", "base"]);
    assert_eq!(code, 0, "{err}");

    let (child_home, child_root) = init(&base, "child");
    let (code, _o, err) = io(&child_home, &["set-upstream", &arg(&up_home)]);
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = io(&child_home, &["pull"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        fs::read_to_string(child_root.join("base.txt")).unwrap(),
        "base"
    );

    fs::write(child_root.join("child.txt"), "child").unwrap();
    let (code, _o, err) = io(&child_home, &["add", "child.txt"]);
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = io(&child_home, &["commit", "-m", "child"]);
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = io(&child_home, &["push"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("重放 1 条提交"), "{out}");
    assert_eq!(
        fs::read_to_string(up_root.join("child.txt")).unwrap(),
        "child"
    );

    let (other_home, _other_root) = init(&base, "other");
    let (code, _o, err) = io(&other_home, &["set-upstream", &arg(&up_home)]);
    assert_eq!(code, 0, "{err}");
    let (code, _o, err) = io(&other_home, &["pull"]);
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = io(&up_home, &["log"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("child"), "{out}");
    assert!(!out.contains("other-root"), "{out}");
}

#[test]
fn push_conflict_is_reported_without_touching_upstream() {
    let base = temp("conflict");
    let (up_home, up_root) = init(&base, "ws");
    fs::write(up_root.join("a.txt"), "base").unwrap();
    assert_eq!(io(&up_home, &["add", "a.txt"]).0, 0);
    assert_eq!(io(&up_home, &["commit", "-m", "base"]).0, 0);

    let (child_home, child_root) = init(&base, "child");
    assert_eq!(io(&child_home, &["set-upstream", &arg(&up_home)]).0, 0);
    assert_eq!(io(&child_home, &["pull"]).0, 0);
    fs::write(child_root.join("a.txt"), "mine").unwrap();
    assert_eq!(io(&child_home, &["add", "a.txt"]).0, 0);
    assert_eq!(io(&child_home, &["commit", "-m", "mine"]).0, 0);

    fs::write(up_root.join("a.txt"), "theirs").unwrap();
    assert_eq!(io(&up_home, &["add", "a.txt"]).0, 0);
    assert_eq!(io(&up_home, &["commit", "-m", "theirs"]).0, 0);
    let before = WorkService::local().info(&up_home).unwrap().head;

    let (code, _out, err) = io(&child_home, &["push"]);
    assert_ne!(code, 0);
    assert!(err.contains("冲突"), "{err}");
    assert_eq!(WorkService::local().info(&up_home).unwrap().head, before);
    assert_eq!(fs::read_to_string(up_root.join("a.txt")).unwrap(), "theirs");
    let marked = fs::read_to_string(child_root.join("a.txt")).unwrap();
    assert!(
        marked.contains("<<<<<<< local") && marked.contains(">>>>>>> upstream"),
        "{marked}"
    );
    let (code, out, err) = io(&child_home, &["status"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("进行中的 push 冲突"), "{out}");
    assert!(out.contains("a.txt"), "{out}");

    fs::write(child_root.join("a.txt"), "resolved").unwrap();
    let (code, out, err) = io(&child_home, &["push"]);
    assert_ne!(code, 0, "未 add 不能直接续做：{out}{err}");
    let (code, _out, err) = io(&child_home, &["add", "a.txt"]);
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = io(&child_home, &["push"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        fs::read_to_string(up_root.join("a.txt")).unwrap(),
        "resolved"
    );
    assert_ne!(WorkService::local().info(&up_home).unwrap().head, before);
    let (code, out, err) = io(&child_home, &["status"]);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains("进行中的"), "{out}");
}

#[test]
fn snapshot_does_not_move_head_and_fork_checks_it_out_in_a_new_work() {
    let base = temp("snapshot");
    let (home, root) = init(&base, "src");
    fs::write(root.join("a.txt"), "v1").unwrap();
    assert_eq!(io(&home, &["add", "a.txt"]).0, 0);
    assert_eq!(io(&home, &["commit", "-m", "v1"]).0, 0);
    let svc = WorkService::local();
    let head_before = svc.info(&home).unwrap().head;
    fs::write(root.join("a.txt"), "v2").unwrap();
    let snap = svc
        .snapshot(
            &home,
            &solomni_work::api::CommitRequest {
                message: "anchor".to_string(),
                author: "a".to_string(),
                time: 99,
            },
        )
        .unwrap();
    assert_eq!(
        svc.info(&home).unwrap().head,
        head_before,
        "快照不移动分支头"
    );
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "v2");

    let fork_home = base.join("fork-config").join(".work");
    let fork_root = base.join("fork-root");
    svc.fork_from(&home, &fork_home, &fork_root, snap.id)
        .unwrap();
    assert_eq!(fs::read_to_string(fork_root.join("a.txt")).unwrap(), "v2");
    let info = svc.info(&fork_home).unwrap();
    assert_eq!(info.head, Some(snap.id));
    assert!(svc.log(&fork_home, 10, None).unwrap().total >= 2);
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
    assert_eq!(io(&home, &["add", "a.txt"]).0, 0);

    let (code, out, err) = io(&home, &["commit", "-m", "v1", "--json"]);
    assert_eq!(code, 0, "{err}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    let id = report["id"]
        .as_str()
        .expect("commit 回执的 id 必须是字符串")
        .to_string();
    assert_eq!(
        id.parse::<u64>().unwrap(),
        WorkService::local().info(&home).unwrap().head.unwrap()
    );

    let (code, out, err) = io(&home, &["log", "--json"]);
    assert_eq!(code, 0, "{err}");
    let log: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(log["head"]["id"].as_str(), Some(id.as_str()));
    assert_eq!(log["commits"][0]["id"].as_str(), Some(id.as_str()));

    let (code, out, err) = io(&home, &["show", &id, "--json"]);
    assert_eq!(code, 0, "{err}");
    let detail: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(detail["id"].as_str(), Some(id.as_str()));

    let (code, out, err) = io(&home, &["status", "--json"]);
    assert_eq!(code, 0, "{err}");
    let status: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(status["local_head"].as_str(), Some(id.as_str()));
}

#[test]
fn clone_copies_the_upstream_working_tree_without_changing_version_state() {
    let base = temp("clone");
    let (up_home, up_root) = init(&base, "up");
    fs::write(up_root.join("a.txt"), "甲").unwrap();
    assert_eq!(io(&up_home, &["add", "a.txt"]).0, 0);
    assert_eq!(io(&up_home, &["commit", "-m", "base"]).0, 0);
    fs::create_dir_all(up_root.join("sub")).unwrap();
    fs::create_dir_all(up_root.join("node_modules")).unwrap();
    let bin: Vec<u8> = (0u8..=255).collect();
    fs::write(up_root.join("sub").join("b.bin"), &bin).unwrap();
    fs::write(up_root.join("node_modules").join("dep.js"), "依赖").unwrap();
    fs::write(up_root.join(".env"), "SECRET=1").unwrap();
    let up_head = WorkService::local().info(&up_home).unwrap().head;

    let (child_home, child_root) = init(&base, "child");
    assert_eq!(io(&child_home, &["set-upstream", &arg(&up_home)]).0, 0);
    let before = WorkService::local().info(&child_home).unwrap().head;
    let (code, out, err) = io(&child_home, &["clone"]);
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
    assert_eq!(WorkService::local().info(&child_home).unwrap().head, before);
    assert_eq!(WorkService::local().info(&up_home).unwrap().head, up_head);
    assert!(!up_root.join(".clone").exists(), "clone 不该写 upstream");
}

#[test]
fn clone_paths_subset_and_clean_keep_the_old_contract() {
    let base = temp("clone-paths");
    let (up_home, up_root) = init(&base, "up");
    fs::create_dir_all(up_root.join("sub")).unwrap();
    fs::write(up_root.join("a.txt"), "a").unwrap();
    fs::write(up_root.join("sub").join("b.txt"), "b").unwrap();
    let (child_home, child_root) = init(&base, "child");
    assert_eq!(io(&child_home, &["set-upstream", &arg(&up_home)]).0, 0);

    let (code, out, err) = io(
        &child_home,
        &[
            "clone",
            "--label",
            "subset",
            "--paths",
            "sub",
            "--paths",
            "missing.txt",
        ],
    );
    assert_eq!(code, 0, "{out}{err}");
    let copy = child_root.join(".clone").join("subset");
    assert!(copy.join("sub").join("b.txt").is_file());
    assert!(!copy.join("a.txt").exists());
    assert!(out.contains("missing.txt"), "{out}");

    let (code, out, err) = io(&child_home, &["clone", "--label", "subset", "--clean"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!copy.exists());
    let (code, out, _) = io(&child_home, &["clone", "--label", "subset", "--clean"]);
    assert_eq!(code, 0);
    assert!(out.contains("不存在"), "{out}");

    let (code, _, err) = io(&child_home, &["clone", "--label", "../escape"]);
    assert_ne!(code, 0);
    assert!(err.contains("副本名不合法"), "{err}");
    let (code, _, err) = io(&child_home, &["clone", "--label", "a/b"]);
    assert_ne!(code, 0);
    assert!(err.contains("单层"), "{err}");

    let (noup_home, _noup_root) = init(&base, "noup");
    let (code, _, err) = io(&noup_home, &["clone"]);
    assert_ne!(code, 0);
    assert!(err.contains("upstream"), "{err}");
}

#[test]
fn cli_schema_is_machine_readable_and_does_not_execute() {
    let base = temp("schema");
    let (home, root) = init(&base, "schema");
    fs::write(root.join("schema.txt"), "x").unwrap();
    assert_eq!(io(&home, &["add", "schema.txt"]).0, 0);

    let (code, out, err) = io(&home, &["commit", "--schema", "-m", "must-not-commit"]);
    assert_eq!(code, 0, "{out}{err}");
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["id"], "commit");
    assert_eq!(doc["params"]["message"]["required"], true);
    assert!(
        doc["usage"]
            .as_str()
            .unwrap()
            .contains("solomni work commit")
    );
    assert!(
        doc["help"]
            .as_str()
            .unwrap()
            .contains("solomni work commit")
    );
    assert!(WorkService::local().info(&home).unwrap().head.is_none());

    let (code, out, err) = io(&home, &["commit", "--help", "--schema"]);
    assert_eq!(code, 0, "{out}{err}");
    let both: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        both["help"]
            .as_str()
            .unwrap()
            .contains("solomni work commit")
    );

    let (code, out, err) = io(&home, &["--schema"]);
    assert_eq!(code, 0, "{out}{err}");
    let root_doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        root_doc["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["command"] == "solomni work clone")
    );

    let (code, out, err) = io(&home, &["clone", "--schema"]);
    assert_eq!(code, 0, "{out}{err}");
    let clone: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(clone["params"]["label"]["default"], "test");
    assert_eq!(clone["params"]["clean"]["type"], "boolean");
}
