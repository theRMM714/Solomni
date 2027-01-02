//! 目的：会话建立、校验、历史与删除。
//! 管：创建/校验、树形历史、删除级联与运行态拒绝、工作根回溯、身份取机制与席。
//! 不管：回合生成与回档。
//! 联动：`tests::builders`；落盘见 docs/session/session-model.md。

use super::super::builders::*;
use super::super::prelude::*;
#[test]
pub(crate) fn create_work_persists_and_history_replays() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let sid = core
        .create_work(work("工作一", "single", &["a"]))
        .unwrap()
        .sid;
    assert_eq!(sid, "工作一");
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "你好",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let list = core.lifecycle.history_list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "工作一");
    assert_eq!(list[0].agent, "a");
    let (meta, events) = core.lifecycle.history_open("工作一").unwrap();
    assert!(meta.spec.tools.iter().any(|t| t == "shell"));
    assert!(!meta.spec.tools.iter().any(|t| t == "create_session"));
    assert!(
        events
            .iter()
            .any(|e| e.get("type").and_then(|t| t.as_str()) == Some("transcript")),
        "历史里应有转录事件"
    );
    // 重名（磁盘已存在）被拒
    assert!(
        core.create_work(work("工作一", "single", &["a"]))
            .unwrap_err()
            .contains("已存在")
    );
    // 删除会话：内存与磁盘一起删，之后名字可复用
    assert!(
        core.lifecycle
            .history_delete(&mut core.turn, "工作一")
            .unwrap()
    );
    assert!(core.lifecycle.history_list().is_empty());
    assert!(core.create_work(work("工作一", "single", &["a"])).is_ok());
}

/// 目的：删父带子：整个子树一起消失；子会话不允许单独删（它由核心按节点派生）。
#[test]
pub(crate) fn history_delete_cascades_to_children_and_refuses_child_delete() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    // 不存在的会话：只清内存并如实回 false（非落盘会话没有围栏收尾段）。
    assert!(
        !core
            .lifecycle
            .history_delete(&mut core.turn, "does-not-exist")
            .unwrap(),
        "不存在的会话要回 false"
    );
    let parent = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    // 子会话不允许单独删，理由要明确，且拒绝后它仍在。
    let err = core
        .lifecycle
        .history_delete(&mut core.turn, &child)
        .unwrap_err();
    assert!(err.contains("子会话"), "{}", err);
    assert!(hist.load(&child).is_ok(), "拒绝删除后子会话仍在");
    // 删父会话：子会话随之消失。
    assert!(
        core.lifecycle
            .history_delete(&mut core.turn, &parent)
            .unwrap()
    );
    assert!(hist.load(&parent).is_err());
    assert!(hist.load(&child).is_err(), "子会话随父一起消失");
}

/// 目的：在真实 FsWorkspace 上验证删父会话连带子会话，并清掉整棵树的私沙、`.works/<树>` 与锚点索引。
/// 约束：`discard_layout` 回收三类树级落点，主 work、共享区与工作区记录保留。
#[test]
pub(crate) fn history_delete_clears_child_sessions_and_the_whole_tree_layout() {
    let base = crate::tests::scratch("delete-tree-layout");
    let product = base.join("product");
    std::fs::create_dir_all(&product).expect("建隔离产品根");
    let mut core = core_with_workdirs(
        product.clone(),
        vec![module_of("a")],
        gw(BTreeMap::new(), vec![]),
        real_workdirs(product.join("workspaces")),
    );
    let ws = core
        .create_workspace(crate::units::business::workspace::api::WorkspaceSpec {
            name: Some("ws-tree".to_string()),
            root: None,
        })
        .expect("建真实工作区");
    let mut spec = work("tree-root", "single", &["a"]);
    spec.workspace = Some(ws.id.clone());
    let parent = core.create_work(spec).expect("建父会话").sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .expect("建子会话");
    let dir = product.join("workspaces").join(&ws.id);
    let anchor = dir.join(".anchors").join(format!("{parent}.json"));
    std::fs::create_dir_all(anchor.parent().expect("锚点目录")).expect("建锚点目录");
    std::fs::write(&anchor, b"{}").expect("写一条锚点索引");
    assert!(dir.join("trees").join(&parent).join("a").is_dir());
    assert!(
        dir.join(".works")
            .join(&parent)
            .join("a")
            .join(".work")
            .is_dir(),
        "铺树会建会话 work 实例"
    );
    assert!(anchor.is_file());

    assert!(
        core.lifecycle
            .history_delete(&mut core.turn, &parent)
            .expect("删父会话")
    );
    assert!(core.lifecycle.history_open(&parent).is_err(), "父会话消失");
    assert!(
        core.lifecycle.history_open(&child).is_err(),
        "子会话一起消失"
    );
    assert!(!dir.join("trees").join(&parent).exists(), "私沙一起删");
    assert!(
        !dir.join(".works").join(&parent).exists(),
        "会话 work 实例一起删"
    );
    assert!(!anchor.exists(), "锚点索引一起删");
    assert!(dir.join(".work").is_dir(), "主 work 不随一棵树消失");
    assert!(dir.join("work").is_dir(), "共享区不随一棵树消失");
    assert!(
        core.session_ops
            .workspaces()
            .expect("列工作区")
            .iter()
            .any(|w| w.id == ws.id && w.trees.is_empty()),
        "工作区记录保留，只摘掉这棵树"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：删除收尾里的围栏撤权**不占调用方等待路径**：目录先删完，再在后台线程按租约撤权。
///   回调被闸门挡住时 `run()` 仍要立刻返回；回调里能看到会话已经删掉（先删目录的快分支前提）。
#[test]
pub(crate) fn session_delete_releases_fences_in_background_after_directories() {
    use crate::units::business::lifecycle::api::SessionDelete;
    use crate::units::business::vm::api::GuestStop;
    use crate::units::business::vm::api::Vm;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let store = Arc::new(InMemoryHistory::new());
    seed_session(
        &store,
        "w",
        "single",
        vec![agent_meta("a", &[], None)],
        TargetSpec::default(),
    );
    let hist = test_history_of(Arc::clone(&store));
    let vm: Arc<dyn Vm + Send + Sync> = Arc::new(crate::tests::doubles::RecordingVm::default());
    let gone = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let release: crate::units::business::lifecycle::api::ReleaseByLease = {
        let gone = Arc::clone(&gone);
        let started = Arc::clone(&started);
        let done = Arc::clone(&done);
        let hist = Arc::clone(&hist);
        Arc::new(move |_lease: &str| {
            gone.store(hist.load("w").is_err(), Ordering::SeqCst);
            started.store(true, Ordering::SeqCst);
            let _ = gate_rx.lock().expect("锁").recv();
            done.store(true, Ordering::SeqCst);
            Ok(())
        })
    };
    let delete = SessionDelete::for_test_with_fences(
        GuestStop::new(vm, Vec::new()),
        hist,
        vec!["w".to_string()],
        "w".to_string(),
        vec!["lease-w".to_string()],
        release,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    let before = Instant::now();
    assert!(delete.run().expect("删除收尾"), "会话目录该删掉");
    assert!(
        before.elapsed() < Duration::from_secs(2),
        "撤权在后台：调用方不该等它"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !started.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(started.load(Ordering::SeqCst), "后台撤权要真的开始");
    assert!(
        gone.load(Ordering::SeqCst),
        "撤权必须发生在目录删除之后（路径不在 → 只销账的快分支）"
    );
    gate_tx.send(()).expect("放行后台撤权");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(done.load(Ordering::SeqCst), "后台撤权要跑完");
}

/// 目的：没有租约时不起后台撤权线程（空清单直接返回）。
#[test]
pub(crate) fn session_delete_with_no_fence_leases_skips_release() {
    use crate::units::business::lifecycle::api::SessionDelete;
    use crate::units::business::vm::api::GuestStop;
    use crate::units::business::vm::api::Vm;
    use std::sync::atomic::{AtomicBool, Ordering};

    let store = Arc::new(InMemoryHistory::new());
    seed_session(
        &store,
        "w",
        "single",
        vec![agent_meta("a", &[], None)],
        TargetSpec::default(),
    );
    let hist = test_history_of(Arc::clone(&store));
    let vm: Arc<dyn Vm + Send + Sync> = Arc::new(crate::tests::doubles::RecordingVm::default());
    let called = Arc::new(AtomicBool::new(false));
    let release: crate::units::business::lifecycle::api::ReleaseByLease = {
        let called = Arc::clone(&called);
        Arc::new(move |_lease: &str| {
            called.store(true, Ordering::SeqCst);
            Ok(())
        })
    };
    let delete = SessionDelete::for_test_with_fences(
        GuestStop::new(vm, Vec::new()),
        hist,
        vec!["w".to_string()],
        "w".to_string(),
        Vec::new(),
        release,
        Arc::new(crate::kernel::ports::NoopLog),
    );
    assert!(delete.run().expect("删除收尾"), "会话目录该删掉");
    assert!(!called.load(Ordering::SeqCst), "没有租约就不该调用撤权");
}

/// 目的：后台撤权失败要如实记日志（失败条目留在台账，下次重试）。
#[test]
pub(crate) fn session_delete_logs_background_release_failures() {
    use crate::units::business::lifecycle::api::SessionDelete;
    use crate::units::business::vm::api::GuestStop;
    use crate::units::business::vm::api::Vm;
    use std::time::{Duration, Instant};

    let store = Arc::new(InMemoryHistory::new());
    seed_session(
        &store,
        "w",
        "single",
        vec![agent_meta("a", &[], None)],
        TargetSpec::default(),
    );
    let hist = test_history_of(Arc::clone(&store));
    let vm: Arc<dyn Vm + Send + Sync> = Arc::new(crate::tests::doubles::RecordingVm::default());
    let called = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let release: crate::units::business::lifecycle::api::ReleaseByLease = {
        let called = Arc::clone(&called);
        Arc::new(move |_lease: &str| {
            called.store(true, std::sync::atomic::Ordering::SeqCst);
            Err("模拟撤权失败".to_string())
        })
    };
    let log = Arc::new(crate::tests::doubles::RecordingLog::new());
    let log_dyn: Arc<dyn crate::kernel::ports::Log + Send + Sync> = log.clone();
    let delete = SessionDelete::for_test_with_fences(
        GuestStop::new(vm, Vec::new()),
        hist,
        vec!["w".to_string()],
        "w".to_string(),
        vec!["lease-w".to_string()],
        release,
        log_dyn,
    );
    assert!(delete.run().expect("删除收尾"), "会话目录该删掉");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !log.has("模拟撤权失败") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        called.load(std::sync::atomic::Ordering::SeqCst),
        "后台撤权要真的执行"
    );
    assert!(
        log.has("模拟撤权失败"),
        "撤权失败要进日志（位置 lifecycle::release_fences）"
    );
}

/// 目的：工作根沿父链走到顶：代理 → 多 agent 子会话 → 它的节点子会话，第三层也锚在**顶层**那一个 work/ 上。
#[test]
pub(crate) fn work_root_walks_to_the_top_across_nested_sub_sessions() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let top = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let mid = core
        .turn
        .spawn_agent_session(&top, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    let low = core
        .turn
        .spawn_agent_session(&mid, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    let history = core.history_handle();
    let root_of = |sid: &str| {
        crate::units::business::conversation::session::api::work_root(history.as_ref(), sid)
    };
    assert_eq!(root_of(&top).unwrap(), top);
    assert_eq!(root_of(&mid).unwrap(), top, "第二层锚在顶");
    assert_eq!(root_of(&low).unwrap(), top, "第三层也锚在顶");
}

/// 目的：身份块（L0）只写整场会话不变的事实：**不带机制说明**，也逐字可复现。
#[test]
pub(crate) fn identity_carries_no_mechanism_and_renders_the_same_twice() {
    let prompt = test_prompts();
    let mode = crate::units::pure::registry_model::api::ToolMode::Envelope;
    let p = test_params("a");
    let identity = p.identity(&prompt, mode);
    assert_eq!(
        identity,
        p.identity(&prompt, mode),
        "同一份参数渲染两次必须逐字相等"
    );
    for (label, tools) in [
        ("standard", Vec::<String>::new()),
        (
            "proxy",
            vec!["create_session".to_string(), "observe_session".to_string()],
        ),
    ] {
        let mechanism = prompt.mechanism(&tools);
        assert!(!mechanism.trim().is_empty(), "{} 有机制说明", label);
        assert!(
            !identity.contains(mechanism.trim()),
            "{} 的机制说明不该进身份块（L0），应随回合注入：{}",
            label,
            identity
        );
    }
}

/// 目的：子树里任一节点在生成中就**整体拒绝**：不能删到一半留下半个状态。
#[test]
pub(crate) fn history_delete_refuses_when_any_node_in_the_subtree_is_running() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let parent = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    core.turn
        .take_single(&child)
        .expect("把子会话交给工作线程（标记生成中）");
    let err = core
        .lifecycle
        .history_delete(&mut core.turn, &parent)
        .unwrap_err();
    assert!(err.contains("正在生成"), "{}", err);
    assert!(
        hist.load(&parent).is_ok() && hist.load(&child).is_ok(),
        "整体拒绝：父与子都还在"
    );
}

/// 目的：人的写版本动作（sync / pull / restore）在整棵工作树生成中整体拒绝（同 set_thinking 口径）。
#[test]
pub(crate) fn human_write_version_actions_refuse_while_generating() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let sid = core.create_work(work("wv", "single", &["a"])).unwrap().sid;
    core.turn
        .take_single(&sid)
        .expect("把会话交给工作线程（标记生成中）");
    let err = core
        .session_ops
        .work_sync(&core.turn, &sid, &[])
        .unwrap_err();
    assert!(err.contains("正在生成"), "{err}");
    let err = core
        .session_ops
        .work_pull(&core.turn, &sid, None)
        .unwrap_err();
    assert!(err.contains("正在生成"), "{err}");
    let err = core
        .session_ops
        .work_restore(&core.turn, &sid, None, &["f.txt".to_string()])
        .unwrap_err();
    assert!(err.contains("正在生成"), "{err}");
}
/// 目的：创建工作的执行环境来自用户选择；虚拟机声明没给虚拟根就如实拒绝（与「开始」的校验同源）。
#[test]
pub(crate) fn create_work_uses_the_chosen_sandbox_and_refuses_a_vm_without_a_guest() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let host = core.create_work(work("h", "single", &["a"])).unwrap().sid;
    assert_eq!(
        core.lifecycle.history_open(&host).unwrap().0.facts.side,
        Side::Host
    );
    let mut vm = work("v", "single", &["a"]);
    vm.sandbox = decl_of(Side::Guest, None);
    let err = core.create_work(vm).unwrap_err();
    assert!(err.contains("虚拟机策略要一个虚拟根"), "{}", err);
    assert!(
        core.lifecycle.history_open("v").is_err(),
        "拒绝就该什么都不留下"
    );
}

#[test]
pub(crate) fn create_work_validates_user_choices() {
    let mut core = core_with(
        vec![module_of("a"), module_of("b")],
        gw(BTreeMap::new(), vec!["[]".into()]),
    );
    assert!(
        core.create_work(work("", "single", &["a"]))
            .unwrap_err()
            .contains("工作名不能为空")
    );
    assert!(
        core.create_work(work("x", "single", &["ghost"]))
            .unwrap_err()
            .contains("无此模块")
    );
    // 模块可以为空：零模块 agent 照样建得出来（经 shell / CLI 读写文件）。
    let opened = core
        .create_work(work("零模块", "single", &[]))
        .expect("零模块 agent 合法");
    assert_eq!(opened.agents.len(), 1);
    assert!(
        core.lifecycle
            .history_open("零模块")
            .expect("读 meta")
            .0
            .agents[0]
            .modules
            .is_empty()
    );
    let _ = core.lifecycle.history_delete(&mut core.turn, "零模块");
    // 单模式的**组合语义**：点名多个 = 并成一个临时组合（模块去重、保序；模型取核心默认）。
    let two_agents = SessionSpec {
        context_docs: None,
        worktree: true,
        name: "x".to_string(),
        agent: None,
        tools: None,
        agents: vec![
            AgentMeta {
                name: "甲".to_string(),
                transient: true,
                modules: vec!["a".to_string()],
                connections: Vec::new(),
                model: None,
                chara: String::new(),
            },
            AgentMeta {
                name: "乙".to_string(),
                transient: true,
                modules: vec!["b".to_string()],
                connections: Vec::new(),
                model: None,
                chara: String::new(),
            },
        ],
        task: None,
        permission: None,
        sandbox: decl_of(crate::units::pure::exec_model::api::Side::Host, None),
        workspace: None,
        root: None,
    };
    let opened = core
        .create_work(two_agents)
        .expect("单模式点名多个应并成一个，不是报错");
    assert_eq!(opened.agents, vec!["x".to_string()], "并出来的组合用工作名");
    let meta = core.lifecycle.history_open("x").expect("读 meta").0;
    assert_eq!(
        meta.agents[0].modules,
        vec!["a".to_string(), "b".to_string()]
    );
    assert!(meta.agents[0].transient, "并出来的是临时 agent");
    let _ = core.lifecycle.history_delete(&mut core.turn, "x");
    let mut bad_model = work("x", "single", &["a"]);
    bad_model.agents[0].model = Some("ghost".to_string());
    assert!(
        core.create_work(bad_model)
            .unwrap_err()
            .contains("无此模型")
    );
    // 建一次成功后重名被拒
    assert!(core.create_work(work("同名", "single", &["a"])).is_ok());
    assert!(
        core.create_work(work("同名", "single", &["a"]))
            .unwrap_err()
            .contains("已存在")
    );
    // 非法字符（将来要当目录名）
    assert!(
        core.create_work(work("a/b", "single", &["a"]))
            .unwrap_err()
            .contains("不能包含")
    );
}

/// 目的：建会话时按名单把约定文档注入**历史头部**：上下文是 user 角色的第一条，转录是自成一组
///   的系统行，`payload` 带路径与整份指纹；名单里不存在的文档跳过、不占行也不报错。
/// 约束：正文必须活在行里——重建按它还原消息，所以 `payload` 只放不参与还原的元数据。
#[test]
pub(crate) fn context_docs_inject_at_dialogue_head() {
    let body = "只做测试，不写机器路径。\n";
    let ws = Arc::new(InMemoryWorkspace::new());
    ws.seed_text("default", "CLAUDE.md", body);
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::clone(&ws),
    );
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;

    let (_, raw) = core.history_read(&sid).expect("读历史");
    let lines: Vec<_> = raw.lines().collect();
    // 登记处默认两条（CLAUDE.md + AGENTS.md）：AGENTS.md 不在 → 只有这一条注入行，没有别的行。
    assert_eq!(
        lines.len(),
        1,
        "不在的文档要静默跳过，不占行：{:?}",
        lines.iter().map(|l| l.render()).collect::<Vec<_>>()
    );
    let doc = &lines[0];
    assert_eq!(doc.id, 0, "注入行是会话的第一行");
    assert_eq!(doc.kind, "system");
    assert!(doc.system, "界面按系统行渲染，不长得像用户发的");
    assert_eq!(doc.reply, doc.id, "注入行自成一条回复");
    let payload = doc.payload.clone().expect("注入行要带结构化元数据");
    assert_eq!(payload["doc"], "CLAUDE.md");
    assert_eq!(payload["bytes"], body.len());
    assert_eq!(payload["truncated"], false);
    assert_eq!(
        payload["sha256"],
        crate::kernel::api::hash::content_hash(body.as_bytes())
    );
    assert!(
        doc.line.contains(body),
        "正文要在行里，重建才还原得出同一条消息：{}",
        doc.line
    );

    let history = core.single_history(&sid).expect("会话在内存里");
    assert_eq!(history.len(), 1, "注入行进了对话：{:?}", history.len());
    assert_eq!(
        history[0].role,
        crate::units::business::llm::api::Role::User,
        "上下文里是 user 角色（全 system 的请求被供应商拒收）"
    );
    assert_eq!(history[0].content, doc.line, "对话正文与转录行逐字相同");
}

/// 目的：约定文档账本（路径 → 整份指纹与可做行差异的正文）在**重建后与实时逐条一致**。
/// 约束：账本不落盘，重建时由转录里的注入行派生（`replay_docs`）——指纹与正文都必须是同一份，
///   否则"变了没"的判据在重启后会失真（要么漏报、要么每回合都误报）。
#[test]
pub(crate) fn context_doc_ledger_survives_a_rebuild() {
    let ws = Arc::new(InMemoryWorkspace::new());
    ws.seed_text("default", "CLAUDE.md", "规矩一\n");
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::clone(&ws),
    );
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;
    let live = core.single_docs(&sid).expect("在内存里");
    assert_eq!(live.len(), 1, "默认名单里只有 CLAUDE.md 存在：{:?}", live);
    let seen = live.get("CLAUDE.md").expect("账本按路径记");
    assert_eq!(
        seen.sha256,
        crate::kernel::api::hash::content_hash("规矩一\n".as_bytes())
    );
    assert_eq!(seen.body.as_deref(), Some("规矩一\n"), "完整注入过才留正文");

    core.turn
        .ensure_session(&sid, core.registry.as_ref(), core.probe.as_ref())
        .expect("重建");
    let rebuilt = core.single_docs(&sid).expect("重建后的会话");
    assert_eq!(rebuilt, live, "回放的约定文档账本必须与实时逐条一致");
}

/// 目的：压缩把注入行带进摘要后，**重新注入**约定文档：新行排在压缩记录行之后、内容与指纹与账本一致。
/// 约束：重注入用的是账本里已知的最新正文（不额外读盘），并与压缩记录行同批落盘——转录与上下文不能分叉。
#[test]
pub(crate) fn compaction_reinjects_context_docs() {
    let ws = Arc::new(InMemoryWorkspace::new());
    let doc = "规矩一\n只留这条就够；压缩后必须还能看见它。\n";
    ws.seed_text("default", "CLAUDE.md", doc);
    let long = "长".repeat(4000);
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(
            BTreeMap::from([(
                "a".to_string(),
                vec![
                    long.clone(),
                    "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"自动摘要\"}}"
                        .to_string(),
                    "{\"type\":\"say\",\"text\":\"收到\"}".to_string(),
                ],
            )]),
            vec![],
        ),
        Arc::clone(&ws),
    );
    // 阈值压到 1%、尾部保留 0：这一回合就会自动压缩，把注入行一起带进摘要。
    let mut st = core.registry().app_settings();
    st.compact_at_percent = 1;
    st.compact_keep_percent = 0;
    st.sandbox.machine.windows.write_acl = true;
    let version = core.registry().version();
    core.registry_mut()
        .set_app_settings(version, st)
        .expect("写设置");

    // 预算在建会话时按登记处算，所以设置要先落再建。
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "先做一件事",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("跑一回合");
    // 自动压缩发生在**回合开始**、按上一轮的用量判：所以要有第二句才会真的压。
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "再做一件事",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("跑第二回合");

    let (_, raw) = core.history_read(&sid).expect("读历史");
    let lines: Vec<_> = raw.lines().collect();
    let compacted = lines
        .iter()
        .find(|l| l.kind == "compacted")
        .expect("这一回合应当压过");
    let re = lines
        .iter()
        .filter(|l| {
            l.payload
                .as_ref()
                .and_then(|p| p.get("doc"))
                .and_then(|v| v.as_str())
                == Some("CLAUDE.md")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        re.len(),
        2,
        "注入行 + 压缩后的重注入行：{:?}",
        re.iter().map(|l| l.id).collect::<Vec<_>>()
    );
    let first = re[0];
    let again = re[1];
    assert!(first.id < compacted.id, "原注入行在压缩之前");
    assert!(again.id > compacted.id, "重注入行必须在压缩记录行之后");
    assert_eq!(again.reply, again.id, "重注入行同样自成一条回复");
    assert!(
        again.line.contains("只留这条就够"),
        "重注入要带回正文，不是只报个名字：{}",
        again.line
    );
    assert_eq!(
        again.payload.as_ref().unwrap()["sha256"],
        crate::kernel::api::hash::content_hash(doc.as_bytes()),
        "指纹与原注入一致"
    );
    // 上下文里也得有它（转录落了，对话也必须带——两侧同源）。
    let history = core.single_history(&sid).expect("会话在内存里");
    assert!(
        history.iter().any(|m| m.content.contains("只留这条就够")),
        "压缩后模型仍要在上下文里看到约定文档"
    );
    // 账本改指到新行：下一回合再压缩时不该重复注入。
    let held = core.single_docs(&sid).expect("账本");
    assert_eq!(
        held["CLAUDE.md"].line, again.id,
        "账本要跟着挪到重注入的那一行"
    );
}

/// 目的：盘上的约定文档被改后，**下一次问模型之前**追加一条回执；没改就一条都不追加。
/// 约束：回执是追加、不改已发出的行（已缓存前缀因此不动）；账本跟着换到新指纹，一条变化只报一次。
#[test]
pub(crate) fn changed_context_doc_gets_one_receipt_on_the_next_turn() {
    let ws = Arc::new(InMemoryWorkspace::new());
    let old = "规矩一\n规矩三\n";
    let now = "规矩一\n规矩二\n规矩三\n";
    ws.seed_text("default", "CLAUDE.md", old);
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(
            BTreeMap::new(),
            vec![
                "{\"type\":\"say\",\"text\":\"收到\"}".to_string(),
                "{\"type\":\"say\",\"text\":\"再收到\"}".to_string(),
            ],
        ),
        Arc::clone(&ws),
    );
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;
    let changed_lines = |core: &mut Core| -> Vec<String> {
        core.history_read(&sid)
            .expect("读历史")
            .1
            .lines()
            .filter(|l| {
                l.payload
                    .as_ref()
                    .and_then(|p| p.get("changed"))
                    .and_then(|v| v.as_bool())
                    == Some(true)
            })
            .map(|l| l.line.clone())
            .collect()
    };

    // 第一回合：盘上没动 → 一条回执都不该有（不重复通知，也不每回合重发）。
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "第一句",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("跑一回合");
    assert!(
        changed_lines(&mut core).is_empty(),
        "没变就不该追加回执：{:?}",
        changed_lines(&mut core)
    );

    // 盘上改了 → 第二回合问模型之前追加一条。
    ws.seed_text("default", "CLAUDE.md", now);
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "第二句",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("再跑一回合");

    let receipts = changed_lines(&mut core);
    assert_eq!(receipts.len(), 1, "一条变化只回执一次：{:?}", receipts);
    let held = core.single_docs(&sid).expect("在内存里");
    assert_eq!(
        held["CLAUDE.md"].sha256,
        crate::kernel::api::hash::content_hash(now.as_bytes()),
        "账本要换到新指纹，否则下一回合又报一次"
    );
    // 第三回合：已经报过 → 不再重复。
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "第三句",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("跑第三回合");
    assert_eq!(
        changed_lines(&mut core).len(),
        1,
        "同一处变化不能每回合重发"
    );

    let (_, raw) = core.history_read(&sid).expect("读历史");
    let lines: Vec<_> = raw.lines().collect();
    let receipt = lines
        .iter()
        .find(|l| {
            l.payload
                .as_ref()
                .and_then(|p| p.get("changed"))
                .and_then(|v| v.as_bool())
                == Some(true)
        })
        .expect("有回执行");
    assert_eq!(receipt.kind, "system");
    assert!(receipt.system, "界面按系统行渲染");
    assert_eq!(receipt.reply, receipt.id, "回执自成一条回复");
    let payload = receipt.payload.clone().expect("回执要带元数据");
    assert_eq!(payload["doc"], "CLAUDE.md");
    assert_eq!(
        payload["sha256"],
        crate::kernel::api::hash::content_hash(now.as_bytes())
    );
    assert!(
        receipt.line.contains("约定文档已更新"),
        "回执要点名是哪份文档：{}",
        receipt.line
    );
    // 小改动走 diff 那一档：新插的那一行要出现在摘要里。
    assert!(
        receipt.line.contains("规矩二"),
        "小改动要带 unified 摘要：{}",
        receipt.line
    );
    // 顺序：回执紧跟本轮的用户行、在该回合的模型发言之前（它在 run(...) 之前落）。
    let user = lines
        .iter()
        .find(|l| l.kind == "user" && l.line.contains("第二句"))
        .expect("本轮用户行");
    let reply = lines
        .iter()
        .find(|l| l.kind == "msg" && l.id > receipt.id)
        .expect("回执之后要有本轮的模型发言");
    assert_eq!(receipt.id, user.id + 1, "回执紧跟本轮输入");
    assert!(receipt.id < reply.id, "回执必须在问模型之前");
}

/// 目的：超过注入上限的约定文档只注入开头并标 `truncated`，但**指纹覆盖整份文件**——
///   截断不能削弱后续回合的"盘上还是不是这一份"判定。
#[test]
pub(crate) fn oversized_context_doc_keeps_whole_file_fingerprint() {
    use crate::units::business::session_model::api::CONTEXT_DOC_MAX_BYTES;

    let big = "x".repeat(40 * 1024);
    let ws = Arc::new(InMemoryWorkspace::new());
    ws.seed_text("default", "AGENTS.md", &big);
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::clone(&ws),
    );
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;

    let (_, raw) = core.history_read(&sid).expect("读历史");
    let doc = raw.lines().next().expect("AGENTS.md 要注入");
    let payload = doc.payload.clone().expect("注入行要带元数据");
    assert_eq!(payload["bytes"], big.len() as u64, "大小报的是整份文件");
    assert_eq!(payload["truncated"], true);
    assert_eq!(
        payload["sha256"],
        crate::kernel::api::hash::content_hash(big.as_bytes()),
        "注入被截断，指纹仍要覆盖全文"
    );
    assert!(
        doc.line.contains("已截断"),
        "要告诉模型只注入了开头：{}",
        &doc.line[..80.min(doc.line.len())]
    );
    assert!(
        doc.line.len() < big.len() + 512,
        "正文按上限截，别把整份塞进历史：{} vs {}",
        doc.line.len(),
        big.len()
    );
    assert!(
        doc.line.len() <= CONTEXT_DOC_MAX_BYTES as usize + 512,
        "注入量要受单份上限约束：{}",
        doc.line.len()
    );
}

/// 目的：名单是**候选 + 意图**：建会话时盘上没有的那份，在它出现后的那个回合边界补注入，且只注入一次。
/// 约束：没注入过 ≠ 一条事实——盘上没有时什么都不做也不记账（不谎报"已删除"），所以下一回合照样再试。
#[test]
pub(crate) fn context_doc_written_after_creation_gets_injected_later() {
    let ws = Arc::new(InMemoryWorkspace::new());
    // 登记处默认名单是 CLAUDE.md + AGENTS.md：建会话时只有前者在盘上。
    ws.seed_text("default", "CLAUDE.md", "规矩一\n");
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(
            BTreeMap::new(),
            vec![
                "{\"type\":\"say\",\"text\":\"收到\"}".to_string(),
                "{\"type\":\"say\",\"text\":\"再收到\"}".to_string(),
            ],
        ),
        Arc::clone(&ws),
    );
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;
    let doc_lines = |core: &mut Core| -> Vec<String> {
        core.history_read(&sid)
            .expect("读历史")
            .1
            .lines()
            .filter(|l| {
                l.payload
                    .as_ref()
                    .and_then(|p| p.get("doc"))
                    .and_then(|v| v.as_str())
                    == Some("AGENTS.md")
            })
            .map(|l| l.line.clone())
            .collect()
    };
    let say = |core: &mut Core, text: &str| {
        with_turn_io(|io, cancel, emit| {
            core.turn.single_say(
                &sid,
                text,
                io,
                cancel,
                emit,
                core.registry.as_ref(),
                core.probe.as_ref(),
            )
        })
    };

    // 第一回合：AGENTS.md 还不在盘上 → 不占行、不记账（名单里的缺项是常态，不是事实）。
    say(&mut core, "第一句").expect("跑一回合");
    assert!(doc_lines(&mut core).is_empty(), "盘上没有就不该注入");
    assert!(
        !core
            .single_docs(&sid)
            .expect("在内存里")
            .contains_key("AGENTS.md"),
        "没注入过就不进账本，否则下一回合不再试了"
    );

    // 这时把它写出来 → 下一回合补注入，落成与首次注入同一种行（带 doc/sha256，不带 changed）。
    ws.seed_text("default", "AGENTS.md", "第二条规矩\n");
    say(&mut core, "第二句").expect("再跑一回合");
    let lines = doc_lines(&mut core);
    assert_eq!(lines.len(), 1, "补注入一条就够：{:?}", lines);
    assert!(
        lines[0].contains("[约定文档 · AGENTS.md]"),
        "行首要报路径：{}",
        lines[0]
    );
    let held = core.single_docs(&sid).expect("在内存里");
    let seen = held.get("AGENTS.md").expect("补注入要记账");
    assert_eq!(
        seen.sha256,
        crate::kernel::api::hash::content_hash("第二条规矩\n".as_bytes())
    );
    assert_eq!(
        seen.body.as_deref(),
        Some("第二条规矩\n"),
        "完整注入过才留正文"
    );
    let dialogue = core.single_history(&sid).expect("会话在内存里");
    assert!(
        dialogue.iter().any(|m| m.content.contains("第二条规矩")),
        "补注入的内容要真的进上下文"
    );
}

/// 目的：把一份文档移出名单 = **停止跟踪**：不再报它的变化，重建后也不复活；已注入的正文仍是转录事实。
/// 约束：改名单会丢掉内存会话按新名单重建（名单是落盘事实），所以断言都看落盘行与重建后的账本。
#[test]
pub(crate) fn dropping_a_doc_from_the_list_stops_tracking_it() {
    let ws = Arc::new(InMemoryWorkspace::new());
    ws.seed_text("default", "CLAUDE.md", "规矩一\n");
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(
            BTreeMap::new(),
            vec![
                "{\"type\":\"say\",\"text\":\"收到\"}".to_string(),
                "{\"type\":\"say\",\"text\":\"再收到\"}".to_string(),
            ],
        ),
        Arc::clone(&ws),
    );
    let sid = core
        .create_work(work("default", "single", &["a"]))
        .expect("建会话")
        .sid;
    assert!(
        core.single_docs(&sid)
            .expect("在内存里")
            .contains_key("CLAUDE.md"),
        "创建时按默认名单跟踪着"
    );

    core.set_context_docs(&sid, Vec::new()).expect("清空名单");

    // 盘上改了：名单里已经没有它 → 一条回执都不追加，也不再注入。
    with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "改过之后问一句",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .expect("跑一回合");
    let (_, raw) = core.history_read(&sid).expect("读历史");
    let tracked = raw
        .lines()
        .filter(|l| l.payload.as_ref().is_some_and(|p| p.get("doc").is_some()))
        .collect::<Vec<_>>();
    assert_eq!(
        tracked.len(),
        1,
        "只剩建会话时那一条注入行：{:?}",
        tracked.len()
    );
    assert!(
        !tracked[0]
            .payload
            .as_ref()
            .and_then(|p| p.get("changed"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        "不该追加变更回执"
    );
    assert!(
        tracked[0].line.contains("规矩一"),
        "停止跟踪不改已发出的行：已注入的正文仍是转录事实"
    );

    // 重建：账本按新名单过滤，被移出名单的文档不复活（复活就会重新报变化）。
    core.turn
        .ensure_session(&sid, core.registry.as_ref(), core.probe.as_ref())
        .expect("重建");
    assert!(
        core.single_docs(&sid).expect("重建后的会话").is_empty(),
        "名单外的事项不从转录复活"
    );
}

/// 目的：删除墓碑——改名后整棵子树立刻从列表与按名读取里消失（内存账已摘）；
///  启动续删（sweep_retired）接着清回收区，且可重复调用。
#[test]
pub(crate) fn deletion_tombstone_hides_subtree_and_startup_sweep_finishes_it() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let parent = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    let plan = core.lifecycle.delete_plan(&parent).unwrap();
    core.lifecycle.delete_detach(&mut core.turn, &plan).unwrap();
    core.lifecycle.delete_reap_residents(&plan);
    let handle = core
        .lifecycle
        .retire_plan(&plan)
        .unwrap()
        .expect("墓碑句柄");
    assert!(
        core.lifecycle.history_list().is_empty(),
        "墓碑后列表立刻为空"
    );
    assert!(core.lifecycle.history_open(&parent).is_err());
    assert!(core.lifecycle.history_open(&child).is_err());
    assert_eq!(hist.retired().unwrap(), vec![handle.clone()]);
    // 模拟“改名后进程崩了”：没跑收尾，启动时 sweep_retired 接着删。
    assert_eq!(core.lifecycle.sweep_retired(), 1);
    assert!(hist.retired().unwrap().is_empty(), "续删清掉回收区");
    assert_eq!(core.lifecycle.sweep_retired(), 0, "幂等：没有就清 0 个");
}

/// 目的：启动续删不只删墓碑目录——续删账里记的撤树也要补做（guest / 围栏同一份账）。
#[test]
pub(crate) fn startup_sweep_resumes_the_tree_discard_from_the_retire_note() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let parent = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let ws = hist.meta(&parent).unwrap().workspace.id.clone();
    assert_eq!(
        core.turn.workspace.trees(&ws).unwrap(),
        vec![parent.clone()]
    );
    let plan = core.lifecycle.delete_plan(&parent).unwrap();
    core.lifecycle.delete_detach(&mut core.turn, &plan).unwrap();
    core.lifecycle.delete_reap_residents(&plan);
    let handle = core
        .lifecycle
        .retire_plan(&plan)
        .unwrap()
        .expect("墓碑句柄");
    assert!(core.lifecycle.sweep_retired() >= 1, "启动续删要接着做");
    assert!(
        core.turn.workspace.trees(&ws).unwrap().is_empty(),
        "续删账里的撤树要补做"
    );
    assert!(hist.retired().unwrap().is_empty());
    assert!(hist.retired_note(&handle).unwrap().is_none());
}
