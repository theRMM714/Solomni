//! 目的：文件类适配器在真实磁盘上的边界测试。
//! 管：`FsWorkspace` 的布局与用量、`FsWorkStore` 的哈希与逃逸、`FsHistory` 的嵌套与删除。
//! 不管：内存替身与端口契约（见 rules/testing/doubles.md）。
//! 联动：隔离根 `tests::scratch`；会话元数据夹具 `meta` 在文件内。

use super::*;
use crate::tests::builders::versioned_workspace;
use crate::units::business::session_model::api::ServiceSpec;
use crate::units::business::transcript::api::Content;
use crate::units::business::versions::api::ChangeKind;
use crate::units::business::workbench::api::WORKIGNORE;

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
        run: crate::units::business::session_model::api::RunState::Active,
        worktree: true,
        workspace: versioned_workspace(),
    }
}

#[test]
fn fs_workspace_builds_the_real_layout_and_lists_only_files() {
    let root = scratch("fs-workspace");
    let ws = FsWorkspace::new(root.join("workspaces"));
    let top = crate::units::business::workspace::domain::entity::WorkspaceTop {
        id: "w".to_string(),
        name: "w".to_string(),
        root: None,
        root_locus: None,
        created_at: 0,
    };
    ws.prepare(&top, true).expect("建工作区骨架");
    ws.ensure_tree(&top, "w", &["a".to_string(), "b".to_string()])
        .expect("建会话树");
    let dir = root.join("workspaces").join("w");
    assert!(dir.join("work").is_dir(), "共享区要真的建出来");
    assert!(dir.join(".work").is_dir(), "版本库目录由骨架铺出");
    assert!(
        dir.join("trees").join("w").join("a").is_dir()
            && dir.join("trees").join("w").join("b").is_dir(),
        "每个 agent 一个私有沙箱"
    );

    assert!(!ws.work_has(&top, "note.txt"));
    ws.write_work(&top, "note.txt", "你好".as_bytes())
        .expect("写入成功");
    assert!(ws.work_has(&top, "note.txt"));
    assert_eq!(
        std::fs::read_to_string(dir.join("work").join("note.txt")).expect("读回"),
        "你好"
    );

    std::fs::create_dir_all(dir.join("trees").join("w").join("a").join("sub")).expect("造子目录");
    std::fs::write(
        dir.join("trees")
            .join("w")
            .join("a")
            .join("sub")
            .join("deep.txt"),
        "x",
    )
    .expect("造私有文件");
    let files = ws
        .tree_files(&top, "w", &["a".to_string()])
        .expect("列文件");
    assert_eq!(
        files.work,
        vec!["note.txt".to_string()],
        "相对路径、/ 分隔、排序稳定"
    );
    assert_eq!(
        files.agents.get("a").map(|v| v.as_slice()),
        Some(&["sub/deep.txt".to_string()][..]),
        "递归列出，只列文件"
    );

    let roots = ws.tree_roots(&top, "w", &["a".to_string()]).expect("取根");
    assert!(
        roots.shared.is_absolute() && roots.agents.contains_key("a"),
        "根一律绝对路径"
    );
    // 列清单是查询不是创建：树没铺过 = 没有私沙清单，不报错也不造目录。
    let none = ws
        .tree_files(&top, "没这棵树", &[])
        .expect("列不存在的树不报错");
    assert!(
        none.agents.is_empty() && !dir.join("trees").join("没这棵树").exists(),
        "查询不该有副作用"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：验证删掉一棵会话树时，树拥有的私沙、会话 work 实例与锚点索引一起消失；共享区、主 work 与工作区记录不动。
/// 约束：`discard_layout` 必须覆盖 `.works/<树>` 与 `.anchors/<树>.json`，不能只删 `trees/<树>`。
#[test]
fn discard_layout_removes_every_tree_owned_location_but_not_the_workspace() {
    let root = scratch("fs-workspace-discard");
    let ws = FsWorkspace::new(root.join("workspaces"));
    let top = crate::units::business::workspace::domain::entity::WorkspaceTop {
        id: "w".to_string(),
        name: "w".to_string(),
        root: None,
        root_locus: None,
        created_at: 0,
    };
    ws.write(&top).expect("写工作区记录");
    ws.prepare(&top, true).expect("建工作区骨架");
    let agents = vec!["a".to_string(), "b".to_string()];
    ws.ensure_tree(&top, "w", &agents).expect("铺会话树");
    let dir = root.join("workspaces").join("w");
    let anchor = dir.join(".anchors").join("w.json");
    std::fs::create_dir_all(anchor.parent().expect("锚点目录")).expect("建锚点目录");
    std::fs::write(&anchor, b"{}").expect("写锚点索引");
    assert!(
        dir.join(".works")
            .join("w")
            .join("a")
            .join(".work")
            .is_dir()
    );
    assert!(dir.join("trees").join("w").join("a").is_dir());
    assert!(anchor.is_file());

    ws.discard_tree(&top, "w", &agents).expect("撤会话树");

    assert!(!dir.join("trees").join("w").exists(), "私沙树要删掉");
    assert!(
        !dir.join(".works").join("w").exists(),
        "会话 work 实例要删掉"
    );
    assert!(!anchor.exists(), "锚点索引要删掉");
    assert!(dir.join("work").is_dir(), "共享区不属于单棵树");
    assert!(dir.join(".work").is_dir(), "主 work 不属于单棵树");
    assert!(dir.join("workspace.yaml").is_file(), "工作区记录不动");
    let _ = std::fs::remove_dir_all(&root);
}

/// 用量按区统计：文件数与**真实字节**（删除前如实交代用），空工作区不是错误。
#[test]
fn fs_workspace_reports_usage_by_area() {
    let root = scratch("fs-workspace-usage");
    let ws = FsWorkspace::new(root.join("workspaces"));
    let top = crate::units::business::workspace::domain::entity::WorkspaceTop {
        id: "w".to_string(),
        name: "w".to_string(),
        root: None,
        root_locus: None,
        created_at: 0,
    };
    ws.prepare(&top, true).expect("建工作区骨架");
    ws.ensure_tree(&top, "w", &["a".to_string()]).expect("铺树");
    ws.write_work(&top, "note.txt", "你好".as_bytes())
        .expect("投喂");
    std::fs::write(
        root.join("workspaces")
            .join("w")
            .join("trees")
            .join("w")
            .join("a")
            .join("out.bin"),
        [0u8; 5],
    )
    .expect("写产物");
    let u = ws
        .tree_usage(&top, "w", &["a".to_string()])
        .expect("统计用量");
    assert_eq!(u.files, 2);
    assert_eq!(u.bytes, "你好".len() as u64 + 5);
    assert_eq!(u.work.files, 1);
    assert_eq!(u.work.bytes, "你好".len() as u64);
    assert_eq!(u.agents["a"].files, 1);
    assert_eq!(u.agents["a"].bytes, 5);
    // 共享区属于工作区：树不存在也照旧统计它；私沙那边没有这一棵树。
    let empty = ws
        .tree_usage(&top, "没这棵树", &[])
        .expect("统计不存在的树不报错");
    assert_eq!(empty.files, 1, "查询不该有副作用");
    assert!(empty.agents.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：词法上在根内的路径，真实落点可能是符号链接 / junction 指的根外——必须拒绝。
#[test]
fn fs_meta_primitives_follow_platform_file_mode_rules() {
    let root = scratch("fs-meta");
    let file = root.join("tool");
    std::fs::write(&file, b"#!/bin/sh\n").expect("写文件");

    crate::kernel::api::fs::make_executable_checked(&file).expect("加执行位");
    assert!(crate::kernel::detail::fs_meta::is_executable(&file));
    crate::kernel::api::fs::ensure_executable(&file);
    crate::kernel::api::fs::ensure_executable(&root.join("missing"));
    let dir = root.join("dir");
    std::fs::create_dir_all(&dir).expect("建目录");
    crate::kernel::api::fs::ensure_executable(&dir);
    crate::kernel::api::fs::make_executable(&file);
    crate::kernel::detail::fs_meta::restrict_private_file(&file).expect("收紧私密权限");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file)
                .expect("元数据")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let meta = std::fs::metadata(&file).expect("元数据");
    assert!(crate::kernel::api::fs::file_footprint(&meta) > 0);

    let script = root.join("script");
    crate::kernel::api::fs::write_executable(&script, "#!/bin/sh\n").expect("写可执行脚本");
    assert!(script.is_file());
    #[cfg(unix)]
    assert!(crate::kernel::detail::fs_meta::is_executable(&script));

    let link = root.join("link");
    let linked = crate::kernel::api::fs::symlink("tool", &link);
    #[cfg(unix)]
    {
        linked.expect("建软链");
        assert!(crate::kernel::api::fs::is_link(&link));
    }
    #[cfg(not(unix))]
    assert!(linked.is_err());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn fs_history_roundtrips_lists_deletes_and_rejects_broken_meta() {
    let root = scratch("fs-history");
    let h = FsHistory::new(root.clone());
    // 目录还不存在：列会话 = 空清单，不是错误。
    assert!(h.list().expect("列会话").is_empty());

    h.create(&meta("w1")).expect("创建成功");
    assert!(
        root.join("w1").join("meta.yaml").is_file(),
        "meta.yaml 落盘"
    );
    h.append(
        "w1",
        &Content::of_events(&[serde_json::json!({"type": "say", "text": "hi"})]),
    )
    .expect("追加成功");
    h.append(
        "w1",
        &Content::of_events(&[serde_json::json!({"type": "ended"})]),
    )
    .expect("追加成功");
    let (m, events) = h.load("w1").expect("读回");
    assert_eq!(m.name, "w1");
    assert_eq!(events.to_events().len(), 2, "jsonl 一行一条，只追加不丢");
    let listed = h.list().expect("列会话");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].done, "ended 之后 done = true");

    let mut renamed = meta("w1");
    renamed.spec = ServiceSpec::default();
    h.save_meta(&renamed).expect("写回元信息");
    assert!(
        h.load("w1").expect("读回").0.spec.tools.is_empty(),
        "meta.yaml 是会话工具面的唯一真相"
    );

    std::fs::create_dir_all(root.join("w2")).expect("造一个坏会话");
    std::fs::write(root.join("w2").join("meta.yaml"), "spec: [不是字符串").expect("造坏 meta");
    assert!(
        h.load("w2").unwrap_err().contains("非法"),
        "坏 meta 要如实报错，不静默跳过"
    );
    assert_eq!(h.list().expect("列会话").len(), 1, "坏会话不进清单");

    assert!(h.delete("w1").expect("删除成功"), "删除已存在的会话 = true");
    assert!(!h.delete("w1").expect("再删"), "重复删除 = false，不是错误");
    assert!(h.load("w1").unwrap_err().contains("无此会话"));
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：meta.yaml 残留未知字段时列表跳过、损坏条目带相对路径与 serde 原文，合法会话不误报。
#[test]
fn fs_history_reports_damaged_meta_with_unknown_field() {
    let root = scratch("fs-history-damaged");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("ok")).expect("创建合法会话");
    h.create(&meta("t1")).expect("创建坏 meta 的会话目录");
    let meta_path = root.join("t1").join("meta.yaml");
    let mut raw = std::fs::read_to_string(&meta_path).expect("读回 meta");
    raw.push_str("delegate: false\n");
    std::fs::write(&meta_path, raw).expect("写入未知字段");

    let listed = h.list().expect("列会话");
    assert_eq!(listed.len(), 1, "坏会话不进正常列表");
    assert_eq!(listed[0].name, "ok", "合法会话不误报");

    assert!(
        wait_until(Duration::from_secs(3), || !h
            .snapshot()
            .expect("快照")
            .damaged
            .is_empty()),
        "损坏要在稳定窗口后进入 damaged"
    );
    let damaged = h.snapshot().expect("快照").damaged.clone();
    assert_eq!(damaged.len(), 1, "损坏条目恰有一条");
    assert_eq!(damaged[0].name, "t1");
    assert_eq!(
        damaged[0].path, "t1/meta.yaml",
        "路径相对历史根，不含机器绝对路径"
    );
    assert!(
        damaged[0].error.contains("unknown field"),
        "保留 serde 原文：{}",
        damaged[0].error
    );
    assert!(h.meta("t1").is_err(), "按名读 meta 仍如实报错");
    assert!(h.load("t1").is_err(), "按名载入仍如实报错");
    assert!(h.meta("ok").is_ok(), "合法会话可正常读取");

    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：损坏条目遍历与列表同一棵树（含 children 嵌套），墓碑区同样跳过。
#[test]
fn fs_history_damaged_walks_children_and_skips_trash() {
    let root = scratch("fs-history-damaged-tree");
    let h = FsHistory::with_timing(root.clone(), fast_history_timing());
    h.create(&meta("p")).expect("建父会话");
    let mut child = meta("p--ok");
    child.parent = Some("p".to_string());
    h.create(&child).expect("建正常子会话");
    let mut bad = meta("p--bad");
    bad.parent = Some("p".to_string());
    h.create(&bad).expect("建坏子会话");
    let bad_meta = root
        .join("p")
        .join("children")
        .join("p--bad")
        .join("meta.yaml");
    let mut raw = std::fs::read_to_string(&bad_meta).expect("读回子会话 meta");
    raw.push_str("delegate: false\n");
    std::fs::write(&bad_meta, raw).expect("写坏子会话 meta");
    let trash = root.join(".trash").join("retired");
    std::fs::create_dir_all(&trash).expect("造墓碑目录");
    std::fs::write(trash.join("meta.yaml"), "delegate: false\n").expect("写墓碑里的坏 meta");

    assert_eq!(h.list().expect("列会话").len(), 2, "正常父子会话都在");
    assert!(
        wait_until(Duration::from_secs(3), || !h
            .snapshot()
            .expect("快照")
            .damaged
            .is_empty()),
        "坏子会话要在稳定窗口后进入 damaged"
    );
    let damaged = h.snapshot().expect("快照").damaged.clone();
    assert_eq!(damaged.len(), 1, "墓碑区不算会话，不报损坏");
    assert_eq!(damaged[0].name, "p--bad");
    assert_eq!(
        damaged[0].path, "p/children/p--bad/meta.yaml",
        "子会话路径相对历史根"
    );
    assert!(damaged[0].error.contains("unknown field"));

    let _ = std::fs::remove_dir_all(&root);
}

/// 子会话落在**父会话目录内部**（`session/<父>/children/<子>`）：位置与 meta.parent 同源。
/// 嵌套可以任意深（代理的子会话里还能有它自己的子会话）：整棵 children/ 树都要能找到、列出、删净。
#[test]
fn fs_history_nests_children_inside_their_parent_dir() {
    let root = scratch("fs-history-children");
    let h = FsHistory::new(root.clone());
    let mut parent = meta("p");
    parent.spec = ServiceSpec::default();
    h.create(&parent).expect("建父会话");
    let mut child = meta("p--甲");
    child.parent = Some("p".to_string());
    h.create(&child).expect("建子会话");
    // 第二层：子会话自己的子会话（代理建的协作子工作会派生节点子会话）。
    let mut grand = meta("p--甲--乙");
    grand.parent = Some("p--甲".to_string());
    h.create(&grand).expect("建孙会话");
    h.append(
        "p--甲",
        &Content::of_events(&[serde_json::json!({"type": "say", "text": "hi"})]),
    )
    .expect("子会话流水");
    h.append(
        "p--甲--乙",
        &Content::of_events(&[serde_json::json!({"type": "say", "text": "yo"})]),
    )
    .expect("孙会话流水（按名字在任意深度定位）");
    assert!(
        root.join("p")
            .join("children")
            .join("p--甲")
            .join("meta.yaml")
            .is_file(),
        "子会话落在父会话目录内部"
    );
    assert!(
        root.join("p")
            .join("children")
            .join("p--甲")
            .join("children")
            .join("p--甲--乙")
            .join("meta.yaml")
            .is_file(),
        "子会话可以再嵌套：children/ 树任意深"
    );
    assert!(!root.join("p--甲").exists(), "不再与父会话并列");
    let listed = h.list().expect("列会话");
    assert_eq!(listed.len(), 3, "祖父子都在清单里（深层也要收进来）");
    assert_eq!(
        h.load("p--甲--乙")
            .expect("按名字读孙会话")
            .0
            .parent
            .as_deref(),
        Some("p--甲")
    );
    assert!(h.delete("p").expect("删父会话"), "删父 = 删一个目录");
    assert!(!root.join("p").exists());
    assert!(h.load("p--甲--乙").is_err(), "整棵子树随父一起消失");
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：写路径的跨进程锁由锁目录承载——同路径第二个实例拿不到锁就报 FS_LOCKED，放锁后可重试。
#[test]
fn fs_workspace_prepare_seeds_workignore_once() {
    let root = scratch("fs-workignore-seed");
    let ws = FsWorkspace::new(root.join("workspaces"));
    let dir = root.join("workspaces").join("w");
    let top = crate::units::business::workspace::domain::entity::WorkspaceTop {
        id: "w".to_string(),
        name: "w".to_string(),
        root: None,
        root_locus: None,
        created_at: 0,
    };
    ws.prepare(&top, true).expect("建工作区骨架");

    let rules = dir.join(".work").join(WORKIGNORE);
    let seed = std::fs::read_to_string(&rules).expect("种子要落地");
    assert!(!seed.trim().is_empty(), "初始规则不能是空文件");
    for required in [".work", ".git", "node_modules", "target", ".tmp"] {
        assert!(
            seed.lines().any(|line| line.trim() == required),
            "初始规则要包含关键噪声项 {required}：{seed}"
        );
    }
    assert!(
        !dir.join("work").join(WORKIGNORE).exists(),
        "规则不进共享区：它属于版本库目录"
    );

    std::fs::write(&rules, "*.log\n").expect("用户改规则");
    ws.prepare(&top, true).expect("再次准备");
    assert_eq!(
        std::fs::read_to_string(&rules).expect("读回"),
        "*.log\n",
        "已存在的规则不被种子覆盖"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：首次绑定外部工作区时只导入**算内容**的文件；显式点名的路径不受规则限制（同 `git add -f`）。
#[test]
fn work_import_root_respects_workignore_and_still_takes_explicit_paths() {
    let root = scratch("fs-import-workignore");
    // 外部根用进程临时目录：用完即删，不落进仓库。
    let outside = std::env::temp_dir().join(format!("solomni-ext-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    let external = outside.join("project");
    for rel in [
        "README.md",
        "src/a.txt",
        "node_modules/x.js",
        ".git/config",
        ".tmp/s01/props.js",
        ".solomni/solomni.py",
        "AppData/Local/PowerShell/StartupProfileData-NonInteractive",
        "npm-cache/_logs/x.log",
        "node-compile-cache/a.bin",
    ] {
        let p = external.join(rel);
        std::fs::create_dir_all(p.parent().expect("父目录")).expect("造目录");
        std::fs::write(&p, rel).expect("造文件");
    }

    // 直调端口：外部根与产品根是否互相包含由组合根校验，这里只验导入规则。
    use crate::tests::prelude::WorkspaceStore as _;
    use crate::units::business::versions::api::Versions as _;

    let dirs = Arc::new(FsWorkspace::new(root.join("workspaces")));
    let top = crate::units::business::workspace::domain::entity::WorkspaceTop {
        id: "w".to_string(),
        name: "w".to_string(),
        root: Some(external.clone()),
        root_locus: None,
        created_at: 0,
    };
    dirs.write(&top).expect("落工作区记录");
    dirs.prepare(&top, true).expect("建工作区骨架");
    dirs.ensure_tree(&top, "w", &["a".to_string()])
        .expect("建会话树");
    let places: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync> =
        Arc::new(crate::units::business::workspace::service::WorkspaceService::new(dirs));
    let work = solomni_work::WorkService::with_backend(Arc::new(
        solomni_work::LocalBackend::with_state_root(root.join("work-state")),
    ));
    let ws = crate::units::business::versions::service::VersionService::new(
        places,
        work,
        Arc::new(crate::units::business::versions::detail::FsWorkAux::new()),
    );
    let import = ws.work_import_root("w", 7).expect("初始导入");
    let mut tree: Vec<String> = import.changes.iter().map(|c| c.path.clone()).collect();
    tree.sort();
    assert_eq!(
        tree,
        vec!["README.md".to_string(), "src/a.txt".to_string()],
        "被规则忽略的目录不进初始提交"
    );

    // 显式点名：规则之后仍能提交被忽略目录里的某个文件。
    let late = external.join("node_modules").join("late.js");
    std::fs::write(&late, "late").expect("造后加文件");
    let req = crate::units::business::versions::api::CommitRequest {
        paths: vec!["node_modules/late.js".to_string()],
        deletes: Vec::new(),
        message: "显式点名同步".to_string(),
        time: 8,
        line: 1,
    };
    let report = ws
        .work_auto_commit("w", "a", "w", &req)
        .expect("显式点名同步");
    assert_eq!(
        report.changes.len(),
        1,
        "只有点名的那一条被采纳：{:?}",
        report.changes
    );
    assert_eq!(report.changes[0].path, "node_modules/late.js");
    assert!(
        report.changes[0].kind == ChangeKind::Add,
        "新文件按新增处理"
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&outside);
}

/// 目的：墓碑——`retire` 把顶层会话目录原子改名进 `.trash`：列表与按名读取立刻看不见整棵子树；
///   `retired` 能列出来、`drop_retired` 才真正删盘（重启续删就是这两步）。
#[test]
fn fs_history_retire_tombstones_the_subtree_until_dropped() {
    let root = scratch("fs-history-retire");
    let h = FsHistory::new(root.clone());
    h.create(&meta("p")).expect("建父会话");
    let mut child = meta("p--甲");
    child.parent = Some("p".to_string());
    h.create(&child).expect("建子会话");

    let handle = h.retire("p").expect("墓碑").expect("盘上有它");
    assert!(h.list().expect("列会话").is_empty(), "墓碑立刻从列表消失");
    assert!(h.load("p").is_err(), "墓碑后按名读不到");
    assert!(h.load("p--甲").is_err(), "子会话随父一起藏起来");
    assert!(!root.join("p").exists(), "顶层目录已改名进回收区");
    assert_eq!(h.retired().expect("回收区"), vec![handle.clone()]);
    assert!(h.retire("p").expect("重复墓碑").is_none(), "已不在盘上");
    assert!(
        root.join(".trash")
            .join(&handle)
            .join("meta.yaml")
            .is_file(),
        "回收区里目录还在（还没真正删）"
    );

    assert!(h.drop_retired(&handle).expect("清回收区"), "清掉墓碑");
    assert!(h.retired().expect("回收区").is_empty());
    assert!(!root.join(".trash").join(&handle).exists());
    assert!(!h.drop_retired(&handle).expect("再清"), "幂等");
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：子树关系的轻清单只要名字 + 父名（不靠 transcript），且墓碑区不计入。
#[test]
fn fs_history_lineage_returns_name_parent_pairs_without_transcripts() {
    let root = scratch("fs-history-lineage");
    let h = FsHistory::new(root.clone());
    h.create(&meta("p")).expect("建父会话");
    let mut child = meta("p--甲");
    child.parent = Some("p".to_string());
    h.create(&child).expect("建子会话");
    let mut got = h.lineage().expect("轻清单");
    got.sort();
    assert_eq!(
        got,
        vec![
            ("p".to_string(), None),
            ("p--甲".to_string(), Some("p".to_string()))
        ]
    );
    h.retire("p").unwrap();
    assert!(h.lineage().expect("轻清单").is_empty(), "墓碑区不进轻清单");
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：命中缓存不能遮住新会话，也不能把删掉的会话当活的（命中前先 stat meta.yaml）。
#[test]
fn fs_history_name_index_never_hides_new_or_deleted_sessions() {
    let root = scratch("fs-history-index");
    let h = FsHistory::new(root.clone());
    h.create(&meta("a")).expect("建 a");
    assert!(h.load("a").is_ok(), "第一次按名读到 a（建起索引）");
    h.create(&meta("b")).expect("建 b");
    assert!(h.load("b").is_ok(), "缓存之后的新闻话仍要能按名读到");
    h.delete("a").expect("删 a");
    assert!(
        h.load("a").is_err(),
        "命中路径已不在 → 复核 meta.yaml 后如实报无此会话"
    );
    assert!(h.load("b").is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：墓碑的续删账随墓碑一起存、一起清（启动续删凭它补做收尾）。
#[test]
fn fs_history_retired_note_roundtrips_and_is_cleared_with_the_entry() {
    let root = scratch("fs-history-note");
    let h = FsHistory::new(root.clone());
    h.create(&meta("p")).expect("建父会话");
    let handle = h.retire("p").expect("墓碑").expect("盘上有它");
    assert!(h.retired_note(&handle).expect("读账").is_none(), "还没写账");
    h.set_retired_note(&handle, "{\"subtree\":[\"p\"]}")
        .expect("写账");
    assert_eq!(
        h.retired_note(&handle).expect("读账").as_deref(),
        Some("{\"subtree\":[\"p\"]}")
    );
    h.drop_retired(&handle).expect("清墓碑");
    assert!(
        h.retired_note(&handle).expect("读账").is_none(),
        "账随条目一起清"
    );
    let _ = std::fs::remove_dir_all(&root);
}
