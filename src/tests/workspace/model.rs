//! 目的：工作区读模型的验收用例——共享不可变快照、并发未命中合并、外部改盘收敛、工作树事件不误触发、写后版本与动作前新鲜读。
//! 管：记录 / 树名目录索引 / 根失联 / 损坏记录与版本；watcher 提示 + 周期对账的最终收敛。
//! 不管：落盘格式细节（detail/fs）与版本库 / 文件内容（其他 workspace 测试）。
//! 联动：`workspace::detail::fs_workspace`、`workspace_model`、`service::facade`。

use crate::units::business::workspace::api::{Workspace, WorkspaceTop};
use crate::units::business::workspace::detail::fs_workspace::FsWorkspace;
use crate::units::business::workspace::detail::workspace_model::WorkspaceTiming;
use crate::units::business::workspace::service::WorkspaceService;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn fast() -> WorkspaceTiming {
    WorkspaceTiming {
        debounce: Duration::from_millis(10),
        max_debounce: Duration::from_millis(40),
        healthy_interval: Duration::from_millis(30),
        degraded_interval: Duration::from_millis(10),
        retry_interval: Duration::from_millis(20),
    }
}

fn slow() -> WorkspaceTiming {
    WorkspaceTiming {
        debounce: Duration::from_secs(60),
        max_debounce: Duration::from_secs(60),
        healthy_interval: Duration::from_secs(60),
        degraded_interval: Duration::from_secs(60),
        retry_interval: Duration::from_secs(60),
    }
}

fn wait_until<F: Fn() -> bool>(timeout: Duration, cond: F) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn top(id: &str, name: &str, root: Option<PathBuf>) -> WorkspaceTop {
    WorkspaceTop {
        id: id.to_string(),
        name: name.to_string(),
        root,
        root_locus: None,
        created_at: 1,
    }
}

fn write_raw(root: &Path, top: &WorkspaceTop) {
    let dir = root.join(&top.id);
    std::fs::create_dir_all(&dir).expect("建工作区目录");
    let text = yaml_serde::to_string(top).expect("序列化记录");
    std::fs::write(dir.join("workspace.yaml"), text).expect("写记录");
}

fn service(tag: &str, timing: WorkspaceTiming) -> (PathBuf, Arc<WorkspaceService>) {
    let root = crate::tests::scratch(&format!("ws-model-{tag}"));
    std::fs::create_dir_all(&root).expect("建工作区根");
    let store = FsWorkspace::with_timing(root.clone(), timing);
    (
        root.clone(),
        Arc::new(WorkspaceService::new(Arc::new(store))),
    )
}

/// 目的：首次与并发读共享同一份不可变快照（singleflight），同版本重复读不再重建。
#[test]
fn concurrent_first_reads_share_one_snapshot_and_reuse_it() {
    let root = crate::tests::scratch("ws-model-singleflight");
    std::fs::create_dir_all(&root).expect("建根");
    write_raw(&root, &top("a", "甲", None));
    write_raw(&root, &top("b", "乙", None));
    let svc = Arc::new(WorkspaceService::new(Arc::new(FsWorkspace::with_timing(
        root.clone(),
        fast(),
    ))));
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let svc = Arc::clone(&svc);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            let snapshot = svc.snapshot().expect("并发快照");
            (Arc::as_ptr(&snapshot) as usize, snapshot.version)
        }));
    }
    let results: Vec<(usize, u64)> = handles
        .into_iter()
        .map(|h| h.join().expect("线程"))
        .collect();
    let first = results[0];
    assert!(
        results.iter().all(|r| *r == first),
        "并发未命中只建一份快照"
    );
    assert!(first.1 >= 1, "快照有版本");
    let s1 = svc.snapshot().expect("复用快照");
    let s2 = svc.snapshot().expect("重复读");
    assert!(Arc::ptr_eq(&s1, &s2), "同版本重复读复用同一份 Arc");
    assert_eq!(svc.list().expect("列表").len(), 2);
    assert_eq!(svc.top("a").expect("记录").name, "甲");
    assert!(Arc::ptr_eq(&s1, &svc.snapshot().expect("读后仍复用")));
}

/// 目的：外部新建 / 改 meta / 删除 / 改名与损坏记录最终收敛到快照；普通工作树文件变化不推进版本。
#[test]
fn external_record_and_tree_changes_converge_without_worktree_churn() {
    let (root, svc) = service("external", fast());
    write_raw(&root, &top("a", "甲", None));
    write_raw(&root, &top("b", "乙", None));
    std::fs::create_dir_all(root.join("a/trees/t1/agent")).expect("建树目录");
    let first = svc.snapshot().expect("首份快照");
    let v0 = first.version;
    assert_eq!(first.records.len(), 2);

    // 工作树 / 共享区普通文件变化不应让工作区快照版本推进。
    std::fs::create_dir_all(root.join("a/work")).expect("建共享区");
    std::fs::write(root.join("a/work/note.txt"), b"x").expect("写普通文件");
    std::fs::write(root.join("a/trees/t1/agent/x.txt"), b"y").expect("写树内文件");
    std::thread::sleep(Duration::from_millis(220));
    assert_eq!(
        svc.snapshot().expect("未变快照").version,
        v0,
        "工作树普通文件变化不推进版本"
    );

    // 外部新建 + 改 meta + 删目录（含损坏记录）。
    write_raw(&root, &top("c", "丙", None));
    let mut edited = top("a", "甲改", None);
    edited.created_at = 9;
    write_raw(&root, &edited);
    std::fs::remove_dir_all(root.join("b")).expect("删 b");
    assert!(
        wait_until(Duration::from_secs(3), || {
            let s = svc.snapshot().expect("等待快照");
            s.version > v0
                && s.records.contains_key("c")
                && s.records.get("a").is_some_and(|t| t.name == "甲改")
                && !s.records.contains_key("b")
                && s.damaged.is_empty()
        }),
        "外部新建 / 改 meta / 删除应最终收敛"
    );

    // 外部改名目录：旧 id 消失，新 id 出现。
    let before_rename = svc.snapshot().expect("改名快照").version;
    std::fs::rename(root.join("c"), root.join("c2")).expect("改目录名");
    let mut moved = top("c2", "丙二", None);
    moved.created_at = 2;
    write_raw(&root, &moved);
    assert!(
        wait_until(Duration::from_secs(3), || {
            let s = svc.snapshot().expect("改名后快照");
            s.version > before_rename
                && s.records.contains_key("c2")
                && !s.records.contains_key("c")
        }),
        "外部改名（id 变化）最终收敛"
    );

    // 坏记录进入 damaged，list 如实报错；修正后恢复。
    let bad = root.join("bad");
    std::fs::create_dir_all(&bad).expect("建坏目录");
    std::fs::write(bad.join("workspace.yaml"), "id: bad\nname: [").expect("写坏 yaml");
    assert!(
        wait_until(Duration::from_secs(3), || svc
            .snapshot()
            .expect("坏记录快照")
            .damaged
            .contains_key("bad")),
        "坏记录进入快照 damaged"
    );
    assert!(svc.list().is_err(), "损坏记录不能静默当作有效清单");
    write_raw(&root, &top("bad", "修好", None));
    assert!(
        wait_until(Duration::from_secs(3), || {
            let s = svc.snapshot().expect("修复快照");
            s.records.contains_key("bad") && !s.damaged.contains_key("bad")
        }),
        "修复坏记录后仍能收敛"
    );
}

/// 目的：树名目录索引外部变化与写入变化均推进版本；根失联在周期对账中收敛。
#[test]
fn tree_index_and_root_missing_converge() {
    let (root, svc) = service("tree-root", fast());
    let external = crate::tests::scratch("ws-model-external-root");
    std::fs::create_dir_all(&external).expect("建外部根");
    write_raw(&root, &top("a", "甲", Some(external.clone())));
    let first = svc.snapshot().expect("首份快照");
    assert!(!first.root_missing_of("a"));
    let v0 = first.version;
    std::fs::create_dir_all(root.join("a/trees/t-ext")).expect("外部建树目录");
    assert!(
        wait_until(Duration::from_secs(3), || {
            let s = svc.snapshot().expect("树快照");
            s.version > v0
                && s.trees_of("a")
                    .is_ok_and(|t| t.contains(&"t-ext".to_string()))
        }),
        "外部树名目录进入快照索引"
    );
    std::fs::remove_dir_all(&external).expect("外部根移走");
    assert!(
        wait_until(Duration::from_secs(3), || {
            let s = svc.snapshot().expect("失联快照");
            s.version > v0 && s.root_missing_of("a")
        }),
        "外部根失联经周期对账收敛"
    );
}

/// 目的：读侧共享快照可滞后但动作前 fresh 读取权威盘面；写成功推进版本，写失败版本不动。
#[test]
fn reads_use_snapshot_actions_read_fresh_and_failed_writes_keep_version() {
    let (root, svc) = service("fresh", slow());
    write_raw(&root, &top("a", "甲", None));
    let _ = svc.snapshot().expect("首份快照");
    std::thread::sleep(Duration::from_millis(80));
    let _ = svc.snapshot().expect("稳定 watcher 起点");
    let before = svc.snapshot().expect("版本").version;
    let external_root = crate::tests::scratch("ws-model-action-root");
    std::fs::create_dir_all(&external_root).expect("建外部根");
    let external = top("a", "外部改", Some(external_root.clone()));
    write_raw(&root, &external);

    assert_eq!(
        svc.top("a").expect("缓存读").name,
        "甲",
        "读侧暂时仍是旧快照"
    );
    assert_eq!(
        svc.fresh_top("a").expect("新鲜读").name,
        "外部改",
        "动作前读到外部刚写的新记录"
    );
    let renamed = svc.rename("a", "重命名").expect("改名动作");
    assert_eq!(
        renamed.root,
        Some(external_root.clone()),
        "改名保留外部根，不用旧快照覆盖"
    );
    let after = svc.snapshot().expect("写后快照");
    assert!(after.version > before);
    assert_eq!(after.read("a").expect("记录").name, "重命名");
    let version = after.version;
    assert!(svc.rename("a", "   ").is_err(), "非法名字写前失败");
    assert_eq!(
        svc.snapshot().expect("失败后版本").version,
        version,
        "写失败版本不动"
    );
    assert_eq!(
        svc.snapshot()
            .expect("失败后记录")
            .read("a")
            .expect("可读")
            .name,
        "重命名"
    );
}
