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
