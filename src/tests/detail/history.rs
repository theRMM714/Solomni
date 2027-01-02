//! 目的：会话域读模型与落盘适配器的真实磁盘契约用例：共享快照、并发合并、外部修改收敛、稳定窗口与权威读写。
//! 管：`FsHistory` 的快照共享、单次加载、外部 meta / 目录 / 转录变更、监视降级对账、坏 meta 防抖、写失败与删除墓碑。
//! 不管：内存替身（见 `tests::ports`）、会话视图组装（见 `tests::api` / `tests::session`）。
//! 联动：`FsHistory` / `HistoryStore` 与 `kernel::api::watch`；短时序由 `detail.rs` 的 `fast_history_timing` 提供。

use super::*;
use crate::units::business::conversation::session::detail::fs_history::{
    FsHistory, HistoryIo, HistoryTiming, fs_history_io,
};
use crate::units::business::conversation::session::ports::HistoryStore;
use crate::units::business::session_model::api::{RunState, ServiceSpec};
use crate::units::business::transcript::api::Content;
use crate::units::pure::registry_model::api::AgentMeta;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

fn meta(name: &str) -> SessionMeta {
    SessionMeta {
        multi_nodes: None,
        context_docs: Vec::new(),
        usage_totals: Default::default(),
        name: name.to_string(),
        spec: ServiceSpec::default(),
        modules: vec!["a".to_string()],
        task: None,
        ts: 7,
        agents: vec![AgentMeta {
            name: "a".to_string(),
            transient: false,
            modules: vec!["a".to_string()],
            connections: Vec::new(),
            model: None,
            chara: String::new(),
        }],
        sandbox: crate::units::business::sandbox::api::SandboxDecl::host(),
        facts: Default::default(),
        permission: Default::default(),
        access: Default::default(),
        parent: None,
        node: None,
        thinking: None,
        run: RunState::Active,
        worktree: true,
        workspace: crate::tests::builders::versioned_workspace(),
    }
}

fn write_meta(dir: &std::path::Path, meta: &SessionMeta) {
    std::fs::create_dir_all(dir).expect("建会话目录");
    std::fs::write(
        dir.join("meta.yaml"),
        yaml_serde::to_string(meta).expect("序列化 meta"),
    )
    .expect("写 meta.yaml");
}

fn long_interval_timing() -> HistoryTiming {
    let mut timing = fast_history_timing();
    timing.healthy_interval = Duration::from_secs(60);
    timing.degraded_interval = Duration::from_secs(60);
    timing
}

/// 目的：并发首次读取合并成一次加载；同一份不可变快照与已解析 meta 被所有读者共享。
#[test]
fn snapshot_is_shared_single_flight_and_reuses_parsed_meta() {
    let root = scratch("fs-history-snapshot");
    {
        let setup = FsHistory::with_timing(root.clone(), fast_history_timing());
        for name in ["s1", "s2", "s3"] {
            setup.create(&meta(name)).expect("建会话");
            setup
                .append(
                    name,
                    &Content::of_events(&[serde_json::json!({"type": "say", "text": "hi"})]),
                )
                .expect("写流水");
        }
    }
    let h = Arc::new(FsHistory::with_timing(root.clone(), long_interval_timing()));
    std::thread::sleep(Duration::from_millis(80));
    let n = 8usize;
    let barrier = Arc::new(Barrier::new(n));
    let mut handles = Vec::new();
    for _ in 0..n {
        let h = Arc::clone(&h);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            h.snapshot().expect("并发快照")
        }));
    }
    let snaps: Vec<_> = handles
        .into_iter()
        .map(|j| j.join().expect("等待线程"))
        .collect();
    for snap in &snaps {
        assert!(
            Arc::ptr_eq(&snaps[0], snap),
            "并发未命中应合并成同一份快照，实际版本 {}",
            snap.version
        );
        assert_eq!(snap.version, snaps[0].version);
    }
    let first = Arc::clone(&snaps[0]);
    assert_eq!(first.list.len(), 3, "三个会话都在同一份快照里");
    assert!(first.records.keys().all(|k| first.meta(k).is_some()));
    assert_eq!(h.list().expect("列表").len(), 3);
    assert!(h.snapshot().expect("快照").damaged.is_empty());
    let again = h.snapshot().expect("再次取快照");
    assert!(
        Arc::ptr_eq(&first, &again),
        "list / damaged 与再次读取共用同一份快照，不重新遍历或重读 meta"
    );
    assert!(
        Arc::ptr_eq(&first.records["s1"].meta, &again.records["s1"].meta),
        "同一会话的已解析 meta 是同一份不可变记录"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：周期对账没有公共可见变化时复用同一份公共快照（版本与 Arc 都稳定）。
#[test]
fn unchanged_periodic_reconcile_keeps_public_snapshot_arc_and_version() {
    let root = scratch("fs-history-noop-reconcile");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("s")).expect("建 s");
    let first = h.snapshot().expect("首份快照");
    let version = first.version;
    let catalog = first.catalog_version;
    std::thread::sleep(Duration::from_millis(120));
    let again = h.snapshot().expect("周期对账后的快照");
    assert!(
        Arc::ptr_eq(&first, &again),
        "无变化周期对账必须复用公共快照"
    );
    assert_eq!(again.version, version, "无变化对账不提升版本");
    assert_eq!(
        again.catalog_version, catalog,
        "无变化对账不提升历史目录版本"
    );
    let transcript = root.join("s").join("transcript.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&transcript)
        .expect("打开转录");
    std::io::Write::write_all(&mut file, b"{\"type\":\"say\",\"text\":\"hi\"}\n")
        .expect("追加非结束事件");
    drop(file);
    std::thread::sleep(Duration::from_millis(120));
    let third = h.snapshot().expect("再次对账后的快照");
    assert!(
        Arc::ptr_eq(&first, &third),
        "公共可见内容不变时外部对账也复用同一快照"
    );
    assert_eq!(third.version, version);
    assert_eq!(third.catalog_version, catalog);
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：历史目录版本只跟踪公共 list/damaged：内部转录追加、仅用量等 meta 变化不提升它；done 变化才提升。
#[test]
fn catalog_version_tracks_public_history_changes_only() {
    let root = scratch("fs-history-catalog-version");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("s")).expect("建 s");
    let first = h.snapshot().expect("首份快照");
    let version = first.version;
    let catalog = first.catalog_version;
    h.append(
        "s",
        &Content::of_events(&[serde_json::json!({"type": "say", "text": "hi"})]),
    )
    .expect("追加非结束事件");
    let second = h.snapshot().expect("追加后的快照");
    assert!(second.version > version, "写路径成功要推进整体快照版本");
    assert_eq!(
        second.catalog_version, catalog,
        "非结束追加不改变公共历史列表，不推进目录版本"
    );
    let mut changed = meta("s");
    changed.usage_totals.calls = 3;
    h.save_meta(&changed).expect("保存只改用量的 meta");
    let third = h.snapshot().expect("meta 后的快照");
    assert_eq!(
        third.catalog_version, catalog,
        "只改用量等不进 HistoryView 的 meta 不推进目录版本"
    );
    h.append(
        "s",
        &Content::of_events(&[serde_json::json!({"type": "ended"})]),
    )
    .expect("追加结束事件");
    let fourth = h.snapshot().expect("结束后的快照");
    assert!(fourth.list[0].done);
    assert!(
        fourth.catalog_version > catalog,
        "公共列表的 done 变化要推进目录版本"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：进程外直接修改 meta / 新建目录 / 重命名 / 删除 / 追加 ended 最终在读模型里收敛。
#[test]
fn snapshot_converges_for_external_meta_directory_and_transcript_changes() {
    let root = scratch("fs-history-external");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("a")).expect("建 a");
    h.create(&meta("b")).expect("建 b");
    h.append(
        "a",
        &Content::of_events(&[serde_json::json!({"type": "say", "text": "hi"})]),
    )
    .expect("写 a 流水");
    let initial = h.snapshot().expect("初始快照");
    assert_eq!(initial.list.len(), 2);
    assert!(
        !initial.list.iter().find(|v| v.name == "a").expect("a").done,
        "初始未结束"
    );
    let version0 = initial.version;
    let catalog0 = initial.catalog_version;

    let mut changed = meta("a");
    changed.run = RunState::Stopped;
    changed.ts = 99;
    std::fs::write(
        root.join("a").join("meta.yaml"),
        yaml_serde::to_string(&changed).expect("序列化外部 meta"),
    )
    .expect("外部改 meta");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| {
                    s.records
                        .get("a")
                        .map(|r| r.meta.run == RunState::Stopped && r.view.ts == 99)
                        .unwrap_or(false)
                })
                .unwrap_or(false)
        }),
        "外部修改 meta 最终可见"
    );
    assert!(
        h.snapshot().expect("快照").version > version0,
        "外部可见变化要提升版本"
    );
    assert!(
        h.snapshot().expect("快照").catalog_version > catalog0,
        "外部 meta 改了公共列表要提升目录版本"
    );

    write_meta(&root.join("c"), &meta("c"));
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.list.iter().any(|v| v.name == "c"))
                .unwrap_or(false)
        }),
        "外部新建会话最终可见"
    );

    let transcript = root.join("a").join("transcript.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .expect("打开转录");
    std::io::Write::write_all(&mut file, b"{\"type\":\"ended\"}\n").expect("追加 ended");
    drop(file);
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.list.iter().any(|v| v.name == "a" && v.done))
                .unwrap_or(false)
        }),
        "外部追加 ended 后 done 最终为真"
    );

    write_meta(&root.join("b"), &meta("b2"));
    std::fs::rename(root.join("b"), root.join("b2")).expect("外部重命名目录");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| {
                    s.list.iter().any(|v| v.name == "b2") && !s.list.iter().any(|v| v.name == "b")
                })
                .unwrap_or(false)
        }),
        "外部重命名最终可见"
    );
    assert_eq!(h.meta("b2").expect("新名权威读取").name, "b2");
    assert!(h.meta("b").is_err(), "旧名权威读取应失败");

    std::fs::remove_dir_all(root.join("c")).expect("外部删除");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| !s.list.iter().any(|v| v.name == "c"))
                .unwrap_or(false)
        }),
        "外部删除最终从列表消失"
    );
    assert!(
        h.snapshot().expect("快照").damaged.is_empty(),
        "正常外部改动不误报损坏"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：done 的外部恢复只读有界转录尾部：结尾的 ended 在大文件里也能被恢复。
#[test]
fn done_recovery_reads_the_bounded_transcript_tail() {
    let root = scratch("fs-history-tail");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("big")).expect("建大会话");
    let mut big = String::new();
    for i in 0..2000 {
        big.push_str(&format!(r#"{{"type":"say","text":"line-{i}"}}"#));
        big.push('\n');
    }
    big.push_str("{\"type\":\"ended\"}\n");
    assert!(big.len() > 32 * 1024, "转录应大于尾部窗口");
    std::fs::write(root.join("big").join("transcript.jsonl"), big).expect("写大转录");
    let listed = h.list().expect("列表");
    assert!(
        listed.iter().any(|v| v.name == "big" && v.done),
        "大转录末尾的 ended 由有界尾部恢复"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：半写坏 meta 在稳定窗口内不误报损坏；持续损坏稳定后只报告一条，修复后恢复。
#[test]
fn bad_meta_is_debounced_until_stable_and_reported_once() {
    let root = scratch("fs-history-bad-meta");
    let mut timing = fast_history_timing();
    timing.stable_window = Duration::from_millis(300);
    let h = FsHistory::with_timing(root.clone(), timing);
    h.create(&meta("s")).expect("建会话");
    let meta_path = root.join("s").join("meta.yaml");
    let original = std::fs::read_to_string(&meta_path).expect("读回 meta");
    let before = h.snapshot().expect("初始快照");
    assert!(before.list.iter().any(|v| v.name == "s"));

    std::fs::write(&meta_path, "spec: [不是字符串").expect("写入半写 meta");
    std::thread::sleep(Duration::from_millis(60));
    std::fs::write(&meta_path, original.as_bytes()).expect("补全 meta");
    let until = Instant::now() + Duration::from_millis(480);
    while Instant::now() < until {
        let snap = h.snapshot().expect("快照");
        assert!(snap.damaged.is_empty(), "半写/未稳定期间不误报损坏");
        assert!(
            snap.list.iter().any(|v| v.name == "s"),
            "半写期间旧有效记录保留"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    let corrupted = format!("{original}delegate: false\n");
    std::fs::write(&meta_path, corrupted).expect("写入稳定损坏 meta");
    assert!(
        wait_until(Duration::from_secs(5), || !h
            .snapshot()
            .expect("快照")
            .damaged
            .is_empty()),
        "持续损坏在稳定窗口后进入 damaged"
    );
    let snap = h.snapshot().expect("损坏快照");
    assert!(
        !snap.list.iter().any(|v| v.name == "s"),
        "损坏会话不进有效列表"
    );
    assert_eq!(snap.damaged.len(), 1, "损坏条目只报告一条");
    assert_eq!(snap.damaged[0].name, "s");
    assert_eq!(snap.damaged[0].path, "s/meta.yaml");
    assert!(snap.damaged[0].error.contains("unknown field"));
    let version = snap.version;
    for _ in 0..5 {
        let again = h.snapshot().expect("重复查询");
        assert_eq!(again.damaged.len(), 1, "重复查询不做多报");
        assert_eq!(again.version, version, "未变化的重复查询不提升版本");
    }
    std::fs::write(&meta_path, original.as_bytes()).expect("修复 meta");
    assert!(
        wait_until(Duration::from_secs(5), || {
            let s = h.snapshot().expect("修复后快照");
            s.damaged.is_empty() && s.list.iter().any(|v| v.name == "s")
        }),
        "修复后恢复为有效会话"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：写失败不改读模型；成功写立即更新版本与 done；动作前提的 meta / 写路径读权威新鲜盘面。
#[test]
fn write_failures_keep_snapshot_and_actions_read_authoritative_disk() {
    let root = scratch("fs-history-authority");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("s")).expect("建 s");
    let before = h.snapshot().expect("初始快照");
    let version0 = before.version;
    std::fs::write(root.join("blocked"), "x").expect("占位文件阻止建目录");
    assert!(
        h.create(&meta("blocked")).is_err(),
        "目标路径被文件占用时建会话失败"
    );
    assert!(
        Arc::ptr_eq(&before, &h.snapshot().expect("失败后快照")),
        "写失败不改读模型"
    );
    assert_eq!(h.snapshot().expect("失败后快照").version, version0);
    let events = Content::of_events(&[serde_json::json!({"type": "say", "text": "x"})]);
    assert!(h.append("ghost", &events).is_err());
    assert!(h.replace("ghost", &events).is_err());
    assert!(!h.delete("ghost").expect("删不存在"));
    assert!(h.retire("ghost").expect("墓碑不存在").is_none());
    assert!(Arc::ptr_eq(&before, &h.snapshot().expect("失败后快照")));
    assert_eq!(h.snapshot().expect("失败后快照").version, version0);

    h.append(
        "s",
        &Content::of_events(&[serde_json::json!({"type": "ended"})]),
    )
    .expect("追加 ended");
    let after_append = h.snapshot().expect("追加后快照");
    assert!(after_append.version > version0, "成功写后版本提升");
    assert!(
        after_append.list.iter().any(|v| v.name == "s" && v.done),
        "append ended 立即更新 done，不等监视器回灌"
    );
    h.replace("s", &events).expect("整体替换");
    let after_replace = h.snapshot().expect("替换后快照");
    assert!(after_replace.version > after_append.version);
    assert!(
        after_replace.list.iter().any(|v| v.name == "s" && !v.done),
        "replace 按完整内容重算 done"
    );

    let s_meta = root.join("s").join("meta.yaml");
    let mut changed = meta("s");
    changed.run = RunState::Stopped;
    changed.task = Some("external".to_string());
    std::fs::write(&s_meta, yaml_serde::to_string(&changed).expect("序列化")).expect("外部改 meta");
    let fresh = h.meta("s").expect("权威读 meta");
    assert_eq!(fresh.run, RunState::Stopped, "动作前提读权威新鲜 meta");
    assert_eq!(fresh.task.as_deref(), Some("external"));

    write_meta(&root.join("s"), &meta("s2"));
    std::fs::rename(root.join("s"), root.join("s2")).expect("外部改名");
    assert!(h.meta("s").is_err(), "旧名读不到");
    assert_eq!(h.meta("s2").expect("新名权威读取").name, "s2");
    assert!(h.delete("s2").expect("按名删除"));
    assert!(
        wait_until(Duration::from_secs(3), || {
            h.snapshot()
                .map(|s| s.list.iter().all(|v| v.name != "s2" && v.name != "s"))
                .unwrap_or(false)
        }),
        "删除后读模型不泄漏旧位置的会话"
    );
    assert!(h.list().expect("列表").is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：墓碑（内部 retire 与外部移入 .trash）不泄漏子会话；缺 meta 的残目录稳定后只列一次损坏。
#[test]
fn retire_tombstone_and_stale_directory_cleanup_never_leak() {
    let root = scratch("fs-history-tombstone");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("p")).expect("建父会话");
    let mut child = meta("p--a");
    child.parent = Some("p".to_string());
    h.create(&child).expect("建子会话");
    assert_eq!(h.list().expect("列表").len(), 2);
    let handle = h.retire("p").expect("墓碑").expect("盘上有它");
    let snap = h.snapshot().expect("墓碑后快照");
    assert!(snap.list.is_empty(), "墓碑立刻从列表消失");
    assert!(snap.damaged.is_empty(), "墓碑不报损坏");
    assert!(h.meta("p").is_err());
    assert!(h.meta("p--a").is_err(), "子会话不泄漏");
    assert!(h.drop_retired(&handle).expect("清墓碑"));

    h.create(&meta("q")).expect("建 q");
    assert!(h.list().expect("列表").iter().any(|v| v.name == "q"));
    let trash = root.join(".trash");
    std::fs::create_dir_all(&trash).expect("建墓碑区");
    std::fs::rename(root.join("q"), trash.join("q--ext")).expect("外部移入墓碑");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.list.iter().all(|v| v.name != "q"))
                .unwrap_or(false)
        }),
        "外部移入墓碑后最终从列表消失"
    );
    assert!(
        h.snapshot().expect("快照").damaged.is_empty(),
        "墓碑里目录不报损坏"
    );

    std::fs::create_dir_all(root.join("stray")).expect("造缺 meta 目录");
    assert!(
        wait_until(Duration::from_secs(5), || {
            let d = h.snapshot().expect("快照").damaged.clone();
            d.len() == 1 && d[0].name == "stray"
        }),
        "缺 meta 的目录稳定后作为损坏条目列出"
    );
    assert_eq!(
        h.snapshot().expect("快照").damaged.len(),
        1,
        "重复查询不做多报"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：监视器不可用（目录启动时不存在、重试间隔很长）时周期对账仍吸收新建 / 修改 / 删除。
#[test]
fn degraded_watcher_falls_back_to_periodic_reconciliation() {
    let base = scratch("fs-history-degraded");
    let root = base.join("session-root");
    assert!(!root.exists(), "启动时目录还不存在，原生订阅会失败并降级");
    let mut timing = fast_history_timing();
    timing.healthy_interval = Duration::from_secs(60);
    timing.degraded_interval = Duration::from_millis(15);
    timing.retry_interval = Duration::from_secs(60);
    let h = FsHistory::with_timing(root.clone(), timing);
    std::thread::sleep(Duration::from_millis(40));
    let dir = root.join("late");
    std::fs::create_dir_all(&dir).expect("建会话根与会话目录");
    std::fs::write(
        dir.join("meta.yaml"),
        yaml_serde::to_string(&meta("late")).expect("序列化"),
    )
    .expect("写 meta");
    assert!(
        wait_until(Duration::from_secs(3), || {
            h.list()
                .map(|l| l.iter().any(|v| v.name == "late"))
                .unwrap_or(false)
        }),
        "原生监视不可用时周期对账仍发现新会话"
    );
    let mut changed = meta("late");
    changed.ts = 123;
    changed.task = Some("degraded".to_string());
    std::fs::write(
        dir.join("meta.yaml"),
        yaml_serde::to_string(&changed).expect("序列化"),
    )
    .expect("外部改 meta");
    assert!(
        wait_until(Duration::from_secs(3), || {
            h.list()
                .map(|l| l.iter().any(|v| v.name == "late" && v.ts == 123))
                .unwrap_or(false)
        }),
        "降级周期对账最终吸收 meta 修改"
    );
    std::fs::remove_dir_all(&dir).expect("外部删除");
    assert!(
        wait_until(Duration::from_secs(3), || {
            h.list()
                .map(|l| l.iter().all(|v| v.name != "late"))
                .unwrap_or(false)
        }),
        "降级周期对账最终吸收删除"
    );
    let _ = std::fs::remove_dir_all(&base);
}

// ---------- D1：路径感知局部更新与可计数加载证明 ----------
struct CountingHistoryIo {
    inner: Arc<dyn HistoryIo>,
    meta: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    transcript: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    overrides: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
}

impl CountingHistoryIo {
    fn new() -> Arc<CountingHistoryIo> {
        Arc::new(CountingHistoryIo {
            inner: fs_history_io(),
            meta: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            transcript: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            overrides: std::sync::Mutex::new(std::collections::BTreeMap::new()),
        })
    }
    fn bump(
        map: &std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
        dir: &std::path::Path,
    ) {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        *map.lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(name)
            .or_insert(0) += 1;
    }
    fn reset(&self) {
        self.meta.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.transcript
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
    fn set_meta_override(&self, name: &str, bytes: Vec<u8>) {
        self.overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), bytes);
    }
    fn meta_reads(&self, name: &str) -> usize {
        self.meta
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .copied()
            .unwrap_or(0)
    }
    fn transcript_reads(&self, name: &str) -> usize {
        self.transcript
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .copied()
            .unwrap_or(0)
    }
}

impl HistoryIo for CountingHistoryIo {
    fn read_meta(&self, dir: &std::path::Path) -> std::io::Result<Vec<u8>> {
        Self::bump(&self.meta, dir);
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(bytes) = self
            .overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&name)
            .cloned()
        {
            return Ok(bytes);
        }
        self.inner.read_meta(dir)
    }
    fn transcript_status(&self, dir: &std::path::Path) -> (bool, String, u64) {
        Self::bump(&self.transcript, dir);
        self.inner.transcript_status(dir)
    }
}

fn seed_three_sessions(root: &std::path::Path) {
    let setup = FsHistory::with_timing(root.to_path_buf(), fast_history_timing());
    for name in ["s1", "s2", "s3"] {
        setup.create(&meta(name)).expect("建会话");
        setup
            .append(
                name,
                &Content::of_events(&[serde_json::json!({"type": "say", "text": "hi"})]),
            )
            .expect("写非结束流水");
    }
}

fn settle_initial(h: &FsHistory) {
    assert!(
        wait_until(Duration::from_secs(5), || h.hint_epoch() >= 1),
        "原生订阅应发出启动全量提示"
    );
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = h.snapshot().expect("初始快照");
            h.hints_settled()
        }),
        "启动全量提示应完成对账"
    );
}

fn counted_history(
    root: &std::path::Path,
    mut timing: HistoryTiming,
) -> (FsHistory, Arc<CountingHistoryIo>) {
    timing.degraded_interval = Duration::from_secs(60);
    timing.retry_interval = Duration::from_secs(60);
    let io = CountingHistoryIo::new();
    let h = FsHistory::with_timing_and_io(root.to_path_buf(), timing, io.clone());
    settle_initial(&h);
    io.reset();
    (h, io)
}

/// 目的：单个会话 meta 外部变化只重读并解析该会话，其他会话不读 meta/转录。
#[test]
fn incremental_meta_reload_only_touches_the_changed_session() {
    let root = scratch("fs-history-local-meta");
    seed_three_sessions(&root);
    let (h, io) = counted_history(&root, long_interval_timing());
    let mut changed = meta("s2");
    changed.ts = 321;
    changed.task = Some("external-meta".to_string());
    std::fs::write(
        root.join("s2").join("meta.yaml"),
        yaml_serde::to_string(&changed).expect("序列化"),
    )
    .expect("外部改 meta");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.records.get("s2").is_some_and(|r| r.view.ts == 321))
                .unwrap_or(false)
        }),
        "外部 meta 变化收敛"
    );
    assert!(io.meta_reads("s2") >= 1, "目标会话必须重读 meta");
    assert_eq!(io.meta_reads("s1"), 0, "未变会话不得重读 meta");
    assert_eq!(io.meta_reads("s3"), 0, "未变会话不得重读 meta");
    assert_eq!(io.transcript_reads("s1"), 0);
    assert_eq!(io.transcript_reads("s2"), 0, "仅 meta 提示不读目标转录");
    assert_eq!(io.transcript_reads("s3"), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：单个会话 transcript 追加只读该会话尾部更新 done，其他会话不重读且不解析 meta。
#[test]
fn incremental_transcript_reload_only_reads_changed_session_tail() {
    let root = scratch("fs-history-local-transcript");
    seed_three_sessions(&root);
    let (h, io) = counted_history(&root, long_interval_timing());
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(root.join("s2").join("transcript.jsonl"))
        .expect("打开转录");
    std::io::Write::write_all(&mut file, b"{\"type\":\"ended\"}\n").expect("追加 ended");
    drop(file);
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.list.iter().any(|v| v.name == "s2" && v.done))
                .unwrap_or(false)
        }),
        "转录尾部更新收敛"
    );
    assert!(io.transcript_reads("s2") >= 1, "目标会话只读尾部状态");
    assert_eq!(io.transcript_reads("s1"), 0, "未变会话不得重读转录");
    assert_eq!(io.transcript_reads("s3"), 0, "未变会话不得重读转录");
    assert_eq!(io.meta_reads("s1"), 0, "transcript 提示不重读其他 meta");
    assert_eq!(io.meta_reads("s2"), 0, "transcript 提示不重读目标 meta");
    assert_eq!(io.meta_reads("s3"), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：内部 save_meta 的原子临时文件 + rename 仍走局部重载，其他会话零读。
#[test]
fn internal_save_meta_atomic_write_only_reads_target_session() {
    let root = scratch("fs-history-internal-save-meta");
    seed_three_sessions(&root);
    let (h, io) = counted_history(&root, long_interval_timing());
    let mut changed = meta("s2");
    changed.ts = 777;
    changed.task = Some("internal-meta".to_string());
    h.save_meta(&changed).expect("内部保存 meta");
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = h.snapshot().expect("快照");
            io.meta_reads("s2") >= 1
        }),
        "内部原子写提示最终触发目标会话局部重读"
    );
    let snap = h.snapshot().expect("快照");
    assert!(
        snap.records.get("s2").is_some_and(|r| r.view.ts == 777),
        "内部保存的 meta 收敛"
    );
    assert_eq!(io.meta_reads("s1"), 0, "其他会话不得重读 meta");
    assert_eq!(io.meta_reads("s3"), 0, "其他会话不得重读 meta");
    assert_eq!(io.transcript_reads("s1"), 0);
    assert_eq!(io.transcript_reads("s3"), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：内部 replace 的原子临时文件 + rename 仍走局部重载，只读目标转录尾部。
#[test]
fn internal_replace_atomic_write_only_reads_target_transcript() {
    let root = scratch("fs-history-internal-replace");
    seed_three_sessions(&root);
    let (h, io) = counted_history(&root, long_interval_timing());
    h.replace(
        "s2",
        &Content::of_events(&[serde_json::json!({"type": "ended"})]),
    )
    .expect("内部替换转录");
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = h.snapshot().expect("快照");
            io.transcript_reads("s2") >= 1
        }),
        "内部原子写提示最终触发目标会话局部尾部读取"
    );
    let snap = h.snapshot().expect("快照");
    assert!(
        snap.list.iter().any(|v| v.name == "s2" && v.done),
        "内部替换后的 done 收敛"
    );
    assert_eq!(io.transcript_reads("s1"), 0, "其他会话不得重读转录");
    assert_eq!(io.transcript_reads("s3"), 0, "其他会话不得重读转录");
    assert_eq!(io.meta_reads("s1"), 0, "替换提示不重读 meta");
    assert_eq!(io.meta_reads("s2"), 0, "替换提示不重读 meta");
    assert_eq!(io.meta_reads("s3"), 0, "替换提示不重读 meta");
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：真实目录新增/删除仍全量兜底，未被 hint 指向的会话也被重读。
#[test]
fn structural_directory_changes_still_rebuild_all_sessions() {
    let root = scratch("fs-history-structural-full");
    seed_three_sessions(&root);
    let (h, io) = counted_history(&root, long_interval_timing());
    write_meta(&root.join("s4"), &meta("s4"));
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.list.iter().any(|v| v.name == "s4"))
                .unwrap_or(false)
        }),
        "新增目录最终可见"
    );
    for name in ["s1", "s2", "s3", "s4"] {
        assert!(
            io.meta_reads(name) >= 1,
            "目录新增走全量兜底必须重扫 {}",
            name
        );
    }
    io.reset();
    std::fs::remove_dir_all(root.join("s4")).expect("外部删除目录");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.list.iter().all(|v| v.name != "s4"))
                .unwrap_or(false)
        }),
        "删除目录最终收敛"
    );
    for name in ["s1", "s2", "s3"] {
        assert!(
            io.meta_reads(name) >= 1,
            "目录删除走全量兜底必须重扫 {}",
            name
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：外部未知临时文件（非内部原子写命名）仍触发全量重扫。
#[test]
fn external_unknown_temp_atomic_write_triggers_full_rebuild() {
    let root = scratch("fs-history-external-temp");
    seed_three_sessions(&root);
    let (h, io) = counted_history(&root, long_interval_timing());
    let s2 = root.join("s2");
    let mut changed = meta("s2");
    changed.ts = 888;
    let tmp = s2.join(".meta.yaml.external.tmp");
    std::fs::write(&tmp, yaml_serde::to_string(&changed).expect("序列化")).expect("外部临时文件");
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = h.snapshot().expect("快照");
            io.meta_reads("s1") >= 1
        }),
        "未知临时文件必须触发全量构建"
    );
    for name in ["s1", "s2", "s3"] {
        assert!(
            io.meta_reads(name) >= 1,
            "未知临时文件全量兜底必须重扫 {}",
            name
        );
    }
    std::fs::rename(&tmp, s2.join("meta.yaml")).expect("外部原子发布");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.records.get("s2").is_some_and(|r| r.view.ts == 888))
                .unwrap_or(false)
        }),
        "外部原子发布最终收敛"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：路径提示缺失时周期对账仍全量重扫全部会话并收敛。
#[test]
fn periodic_reconcile_reads_all_sessions_without_hints() {
    let root = scratch("fs-history-periodic-full");
    seed_three_sessions(&root);
    let mut timing = fast_history_timing();
    timing.healthy_interval = Duration::from_millis(80);
    let (h, io) = counted_history(&root, timing);
    assert!(
        wait_until(Duration::from_secs(5), || {
            let _ = h.snapshot().expect("快照");
            io.meta_reads("s1") >= 1 && io.meta_reads("s2") >= 1 && io.meta_reads("s3") >= 1
        }),
        "周期对账必须全量重扫全部会话"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：持续局部 hint 期间周期全量仍按 interval 发生，并发现没有 hint 的会话变化。
#[test]
fn continuous_local_hints_do_not_starve_periodic_full_reconcile() {
    let root = scratch("fs-history-local-starve-full");
    seed_three_sessions(&root);
    let mut timing = long_interval_timing();
    timing.healthy_interval = Duration::from_millis(120);
    timing.debounce = Duration::from_millis(2);
    timing.max_debounce = Duration::from_millis(10);
    let (h, io) = counted_history(&root, timing);
    let mut changed = meta("s2");
    changed.ts = 444;
    io.set_meta_override(
        "s2",
        yaml_serde::to_string(&changed)
            .expect("序列化")
            .into_bytes(),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut seq = 0i64;
    while io.meta_reads("s2") == 0 && Instant::now() < deadline {
        seq += 1;
        let mut active = meta("s1");
        active.ts = seq;
        let before_hint = h.hint_epoch();
        std::fs::write(
            root.join("s1").join("meta.yaml"),
            yaml_serde::to_string(&active).expect("序列化"),
        )
        .expect("持续制造局部 hint");
        assert!(
            wait_until(Duration::from_secs(1), || h.hint_epoch() > before_hint),
            "持续写入应持续产生局部 hint"
        );
        let _ = h.snapshot().expect("快照");
    }
    assert_eq!(
        io.meta_reads("s2"),
        1,
        "持续局部 hint 期间仍须发生一次周期全量构建并读取无 hint 会话"
    );
    let snap = h.snapshot().expect("快照");
    assert!(
        snap.records.get("s2").is_some_and(|r| r.view.ts == 444),
        "周期全量必须发现无 hint 会话变化"
    );
    assert!(io.meta_reads("s1") >= 1, "局部目标会话仍被处理");
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：坏 meta 稳定窗口内仍只局部处理该会话；其他会话不重读，稳定后只报一条损坏。
#[test]
fn bad_meta_stable_window_stays_local_and_reports_once() {
    let root = scratch("fs-history-local-bad-meta");
    seed_three_sessions(&root);
    let mut timing = long_interval_timing();
    timing.stable_window = Duration::from_millis(100);
    let (h, io) = counted_history(&root, timing);
    let meta_path = root.join("s2").join("meta.yaml");
    std::fs::write(&meta_path, "spec: [不是字符串").expect("写坏 meta");
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.snapshot()
                .map(|s| s.damaged.iter().any(|d| d.name == "s2"))
                .unwrap_or(false)
        }),
        "坏 meta 稳定后进入损坏列表"
    );
    assert!(io.meta_reads("s2") >= 2, "稳定窗口到期重读目标 meta");
    assert_eq!(io.meta_reads("s1"), 0, "坏 meta 局部路径不重读其他会话");
    assert_eq!(io.meta_reads("s3"), 0, "坏 meta 局部路径不重读其他会话");
    assert_eq!(io.transcript_reads("s1"), 0);
    assert_eq!(io.transcript_reads("s3"), 0);
    let version = h.snapshot().expect("快照").version;
    for _ in 0..4 {
        let snap = h.snapshot().expect("重复查询");
        assert_eq!(snap.damaged.len(), 1, "损坏只报一次");
        assert_eq!(snap.version, version, "重复查询不推进版本");
    }
    assert_eq!(io.meta_reads("s1"), 0);
    assert_eq!(io.meta_reads("s3"), 0);
    let _ = std::fs::remove_dir_all(&root);
}

struct HistoryReadGate {
    state: std::sync::Mutex<(bool, bool)>,
    cv: std::sync::Condvar,
}

struct GatedHistoryIo {
    inner: Arc<dyn HistoryIo>,
    gate: Arc<HistoryReadGate>,
    target: std::sync::Mutex<Option<String>>,
}

impl GatedHistoryIo {
    fn new() -> Arc<GatedHistoryIo> {
        Arc::new(GatedHistoryIo {
            inner: fs_history_io(),
            gate: Arc::new(HistoryReadGate {
                state: std::sync::Mutex::new((false, false)),
                cv: std::sync::Condvar::new(),
            }),
            target: std::sync::Mutex::new(None),
        })
    }
    fn arm(&self, dir_name: &str) {
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir_name.to_string());
    }
    fn wait_entered(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut s = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        while !s.0 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            if remaining.is_zero() {
                return false;
            }
            let (next, _) = self
                .gate
                .cv
                .wait_timeout(s, remaining)
                .unwrap_or_else(|e| e.into_inner());
            s = next;
        }
        true
    }
    fn release(&self) {
        let mut s = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        s.1 = true;
        self.gate.cv.notify_all();
    }
}

impl HistoryIo for GatedHistoryIo {
    fn read_meta(&self, dir: &std::path::Path) -> std::io::Result<Vec<u8>> {
        let bytes = self.inner.read_meta(dir);
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let hit = {
            let mut target = self.target.lock().unwrap_or_else(|e| e.into_inner());
            if target.as_deref() == Some(name.as_str()) {
                target.take();
                true
            } else {
                false
            }
        };
        if hit {
            let mut s = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
            s.0 = true;
            self.gate.cv.notify_all();
            while !s.1 {
                s = self.gate.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        }
        bytes
    }
    fn transcript_status(&self, dir: &std::path::Path) -> (bool, String, u64) {
        self.inner.transcript_status(dir)
    }
}

fn new_gated_history(root: &std::path::Path, io: &Arc<GatedHistoryIo>) -> Arc<FsHistory> {
    let h = Arc::new(FsHistory::with_timing_and_io(
        root.to_path_buf(),
        long_interval_timing(),
        io.clone(),
    ));
    settle_initial(&h);
    h
}

/// 目的：构建期间到达的新 hint 不丢失：旧构建发布后下一次读取立即按新 hint 局部收敛。
#[test]
fn hint_during_build_is_not_lost() {
    let root = scratch("fs-history-hint-during-build");
    seed_three_sessions(&root);
    let io = GatedHistoryIo::new();
    let h = new_gated_history(&root, &io);

    let before_first = h.hint_epoch();
    let mut first = meta("s1");
    first.ts = 111;
    std::fs::write(
        root.join("s1").join("meta.yaml"),
        yaml_serde::to_string(&first).expect("序列化"),
    )
    .expect("第一次外部改 meta");
    assert!(
        wait_until(Duration::from_secs(5), || h.hint_epoch() > before_first),
        "第一次外部修改必须产生新 hint"
    );
    io.arm("s1");
    let reader = Arc::clone(&h);
    let join = std::thread::spawn(move || reader.snapshot().expect("构建快照"));
    if !io.wait_entered(Duration::from_secs(5)) {
        io.release();
        let _ = join.join();
        panic!("reader 未在超时内进入读取栅栏");
    }
    let before_second = h.hint_epoch();
    let mut second = meta("s1");
    second.ts = 222;
    std::fs::write(
        root.join("s1").join("meta.yaml"),
        yaml_serde::to_string(&second).expect("序列化"),
    )
    .expect("构建期间再次外部改 meta");
    assert!(
        wait_until(Duration::from_secs(5), || h.hint_epoch() > before_second),
        "构建期间的新 hint 必须进入队列"
    );
    io.release();
    let built = join.join().expect("线程");
    assert!(
        built.records.get("s1").is_some_and(|r| r.view.ts == 111),
        "旧构建读取的是第一次内容"
    );
    let next = h.snapshot().expect("新 hint 应立刻收敛");
    assert!(
        next.records.get("s1").is_some_and(|r| r.view.ts == 222),
        "构建期间到达的 hint 不得丢失"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：并发构建期间写路径 apply 已发布新版本；旧构建必须丢弃重试，不回退也不覆盖写后状态。
#[test]
fn write_apply_during_build_is_not_overwritten() {
    let root = scratch("fs-history-write-during-build");
    seed_three_sessions(&root);
    let io = GatedHistoryIo::new();
    let h = new_gated_history(&root, &io);
    let before = h.snapshot().expect("构建前快照").version;

    let before_hint = h.hint_epoch();
    let mut changed = meta("s1");
    changed.ts = 333;
    std::fs::write(
        root.join("s1").join("meta.yaml"),
        yaml_serde::to_string(&changed).expect("序列化"),
    )
    .expect("外部改 meta");
    assert!(
        wait_until(Duration::from_secs(5), || h.hint_epoch() > before_hint),
        "外部修改必须产生新 hint"
    );
    io.arm("s1");
    let reader = Arc::clone(&h);
    let join = std::thread::spawn(move || reader.snapshot().expect("并发构建"));
    if !io.wait_entered(Duration::from_secs(5)) {
        io.release();
        let _ = join.join();
        panic!("reader 未在超时内进入读取栅栏");
    }
    h.append(
        "s2",
        &Content::of_events(&[serde_json::json!({"type": "ended"})]),
    )
    .expect("构建期间写路径提交");
    io.release();
    let after = join.join().expect("线程");
    assert!(after.version > before, "旧构建不得回退写后版本");
    assert!(
        after.records.get("s2").is_some_and(|r| r.view.done),
        "旧构建不得覆盖写路径发布的 done"
    );
    let current = h.snapshot().expect("最终快照");
    assert!(current.version >= after.version);
    assert!(
        current.records.get("s1").is_some_and(|r| r.view.ts == 333),
        "局部 meta 变化仍收敛"
    );
    assert!(
        current.records.get("s2").is_some_and(|r| r.view.done),
        "写后 done 保留"
    );
    let _ = std::fs::remove_dir_all(&root);
}
