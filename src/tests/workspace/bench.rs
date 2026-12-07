//! 目的：创建会话时的工作台取舍：默认版本控制、plain 不建版本库、未知策略被拒、子会话沿父继承。
//! 管：创建链路（`WorkSpec.bench` → 会话 meta 的 `workspace.policy`）与铺局的实际落盘。
//! 不管：策略自己的工具面与版本库流程（见 `src/tests/workspace/work/` 与 versions 测试）。
//! 联动：`src/units/business/work/service/create.rs` 的 `resolve_workspace_decl`、`docs/storage/README.md`。

use super::super::prelude::*;
use crate::tests::builders::none_decl;
use crate::units::business::session_model::api::SINGLE;

/// 目的：装配一个真实文件系统工作区 + 隔离产品根（布局断言要真目录）。
fn core_at(tag: &str) -> (Core, PathBuf) {
    let root = crate::tests::scratch(tag);
    let core = core_with_workdirs(
        root.clone(),
        vec![module_of("a")],
        gw(BTreeMap::new(), vec![]),
        real_workdirs(root.join("workspaces")),
    );
    (core, root)
}

/// 目的：不选工作台就是版本控制：meta 记 versioned，铺局建出版本库目录与过滤规则。
#[test]
pub(crate) fn the_default_workbench_is_versioned_and_lays_out_a_store() {
    let (mut core, product) = core_at("bench-default");
    let sid = core
        .create_work(work("w", SINGLE, &["a"]))
        .expect("默认工作台能建")
        .sid;
    let (meta, _) = core.history_read(&sid).expect("读回会话");
    assert_eq!(
        meta.workspace.id, "default",
        "无根会话落产品默认工作区，会话只记它的 id"
    );
    let dir = product.join("workspaces").join("default");
    let record = std::fs::read_to_string(dir.join("workspace.yaml")).expect("读工作区记录");
    assert!(
        record.contains("versioned"),
        "没选就是带围栏会话的缺省策略：{record}"
    );
    assert!(dir.join(".work").is_dir(), "版本控制要建版本库目录");
    assert!(dir.join("work").is_dir(), "共享区仍要建");
    assert!(dir.join("trees").join("w").is_dir(), "会话树铺在工作区下");
}

/// 目的：plain 不建版本库目录（没有提交 / 回档 / 留档的落点），但共享区与私沙照旧。
/// 约束：plain 的共享区就是可写工作树，不强制围栏——无沙箱与带围栏的执行环境都能配。
#[test]
pub(crate) fn plain_workbench_skips_the_store_and_keeps_the_shared_area() {
    let (mut core, product) = core_at("bench-plain");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.sandbox = none_decl();
    spec.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    let sid = core.create_work(spec).expect("plain 能建").sid;
    let (meta, _) = core.history_read(&sid).expect("读回会话");
    assert_eq!(meta.workspace.id, "default");
    let dir = product.join("workspaces").join("default");
    let record = std::fs::read_to_string(dir.join("workspace.yaml")).expect("读工作区记录");
    assert!(
        record.contains("plain"),
        "会话选了 plain，工作区就按 plain 建：{record}"
    );
    assert!(!dir.join(".work").exists(), "不版本控制就不该留版本库目录");
    assert!(dir.join("work").is_dir(), "共享区仍要建");
    assert!(dir.join("trees").join("w").join("a").is_dir(), "私沙仍要建");
}

/// 目的：plain 不强制围栏——带文件围栏的会话也能选它：共享树当可写 home 整棵授，进程仍受围栏约束。
/// 约束：这与 versioned 不同（versioned 强制围栏、共享主副本只读）；plain×fence 没有逐路径写归属与提交纪律，
///   信任级由呈现与文档按组合陈述。这里用产品内工作区（host 的目标 ACL 围栏只授本产品拥有的目录）。
#[test]
pub(crate) fn a_fenced_session_can_pick_the_plain_bench() {
    let (mut core, product) = core_at("bench-plain-fenced");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    let sid = core
        .create_work(spec)
        .expect("plain 不强制围栏，带围栏的 host 也能建")
        .sid;
    let (meta, _) = core.history_read(&sid).expect("读回会话");
    assert_eq!(meta.workspace.id, "default");
    let dir = product.join("workspaces").join("default");
    assert!(!dir.join(".work").exists(), "plain 不建版本库目录");
    assert!(
        dir.join("work").is_dir(),
        "共享区仍要建：带围栏时它就是可写 home"
    );
}

/// 目的：无沙箱的会话不能选 versioned——共享区在无沙箱进程里可直写，提交 / 回档的语义会被绕过。
#[test]
pub(crate) fn an_unfenced_session_cannot_pick_the_versioned_bench() {
    let (mut core, _product) = core_at("bench-versioned-unfenced");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.sandbox = none_decl();
    spec.bench = Some(crate::units::business::workbench::api::VERSIONED_POLICY.to_string());
    let err = core.create_work(spec).expect_err("无沙箱不能建 versioned");
    assert!(err.contains("无沙箱只能用不需要文件围栏的工作台"), "{err}");
    assert!(err.contains("无版本控制"), "要指出能改选哪个：{err}");
}

/// 目的：策略只认登记表：没登记的 id 如实拒绝，并把可选值列出来（界面照同一份表渲染）。
#[test]
pub(crate) fn an_unknown_workbench_is_rejected_with_the_choices() {
    let (mut core, _product) = core_at("bench-unknown");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.bench = Some("nope".to_string());
    let err = core.create_work(spec).expect_err("没登记的策略建不出来");
    assert!(err.contains("没有这个工作台策略"), "{err}");
    assert!(err.contains("nope"), "要报出是哪个 id：{err}");
    assert!(
        err.contains("versioned") && err.contains("plain"),
        "要列出可选值：{err}"
    );
}

/// 目的：子会话沿父会话继承工作台，且不接受自选（工作台按本会话 meta 取，所以策略要落到子会话身上）。
#[test]
pub(crate) fn a_child_inherits_the_parents_workbench_and_cannot_pick_its_own() {
    let (mut core, _product) = core_at("bench-child");
    let mut root_spec = work("w", SINGLE, &["a"]);
    root_spec.sandbox = none_decl();
    root_spec.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    core.create_work(root_spec).expect("根会话建 plain");

    let mut child = work("w--a", SINGLE, &["a"]);
    child.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    let err = match core.prepare_work(child, Some("w")) {
        Ok(_) => panic!("子会话不该能自选工作台"),
        Err(e) => e,
    };
    assert!(err.contains("子会话不能自选工作台"), "{err}");
    assert!(err.contains("沿父会话继承"), "{err}");

    let (prepared, boot) = core
        .prepare_work(work("w--a", SINGLE, &["a"]), Some("w"))
        .expect("子会话沿父继承能建");
    assert!(boot.is_none(), "本机档不要起 guest");
    let sid = core.commit_work(prepared).expect("落盘子会话").sid;
    let (meta, _) = core.history_read(&sid).expect("读回子会话");
    assert_eq!(meta.parent.as_deref(), Some("w"));
    assert_eq!(meta.workspace.id, "default", "子会话挂进同一个默认工作区");
}

/// 目的：创建界面拿到的清单与策略表同源：缺省 = 第一个，选项带名字与说明。
#[test]
pub(crate) fn the_creation_choices_come_from_the_registry() {
    let (core, _product) = core_at("bench-choices");
    let choices = core.bench_choices();
    assert_eq!(
        choices.default, "versioned",
        "缺省是登记表里第一个带围栏要求的策略"
    );
    let ids: Vec<&str> = choices.policies.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["versioned", "plain"]);
    for p in &choices.policies {
        assert!(!p.name.trim().is_empty(), "策略要能自称：{}", p.id);
        assert!(!p.hint.trim().is_empty(), "策略要给一句说明：{}", p.id);
    }
}

/// 目的：无根会话都落同一个产品默认工作区——第二条会话复用而非另建，工作区下挂两棵会话树。
#[test]
pub(crate) fn no_root_sessions_share_one_default_workspace() {
    let (mut core, product) = core_at("bench-default-reuse");
    core.create_work(work("w1", SINGLE, &["a"]))
        .expect("第一条无根会话建默认工作区");
    let sid2 = core
        .create_work(work("w2", SINGLE, &["a"]))
        .expect("第二条无根会话复用默认工作区")
        .sid;
    let (meta2, _) = core.history_read(&sid2).expect("读回第二条");
    assert_eq!(meta2.workspace.id, "default", "第二条仍落默认工作区");
    let view = core
        .workspace_at(None)
        .expect("查询不报错")
        .expect("默认工作区已建");
    assert_eq!(view.id, "default");
    assert!(view.root.is_none(), "默认工作区是产品内根");
    assert!(
        view.trees.iter().any(|t| t == "w1") && view.trees.iter().any(|t| t == "w2"),
        "两棵会话树挂同一工作区：{:?}",
        view.trees
    );
    let dir = product.join("workspaces").join("default");
    assert!(dir.join("trees").join("w1").is_dir() && dir.join("trees").join("w2").is_dir());
}

/// 目的：默认工作区的工作台策略首建后固定——后来者要换策略只能删掉重建，不能静默改判。
#[test]
pub(crate) fn the_default_workspace_policy_is_fixed_after_first_create() {
    let (mut core, _product) = core_at("bench-default-fixed");
    core.create_work(work("first", SINGLE, &["a"]))
        .expect("首建默认工作区是 versioned");
    let mut spec = work("second", SINGLE, &["a"]);
    spec.sandbox = none_decl();
    spec.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    let err = core
        .create_work(spec)
        .expect_err("默认工作区策略已固定，不能改成 plain");
    assert!(err.contains("默认工作区的工作台策略"), "{err}");
    assert!(err.contains("不能改成"), "{err}");
}

/// 目的：执行环境候选按工作台围栏需求匹配——与创建落点同源（bench_fence_refusal）：
///   versioned 强制围栏则无沙箱不合配；plain 不强制围栏，带围栏与无沙箱都合配。
#[test]
pub(crate) fn sandbox_choices_match_the_workbench_fence_requirement() {
    use crate::units::business::sandbox::api::{HOST_POLICY, NONE_POLICY};
    use crate::units::business::work::api::{SandboxChoice, SandboxChoices};
    let (core, _product) = core_at("bench-choices-fence");
    fn pick<'a>(choices: &'a SandboxChoices, id: &str) -> &'a SandboxChoice {
        choices
            .policies
            .iter()
            .find(|p| p.decl.id == id)
            .expect("策略要在候选表里")
    }
    let versioned = core.sandbox_choices(
        None,
        Some(crate::units::business::workbench::api::VERSIONED_POLICY),
    );
    let plain = core.sandbox_choices(
        None,
        Some(crate::units::business::workbench::api::PLAIN_POLICY),
    );
    assert!(
        pick(&versioned, HOST_POLICY).available,
        "versioned 配带围栏的 host"
    );
    let none_v = pick(&versioned, NONE_POLICY);
    assert!(!none_v.available, "versioned 要围栏，无沙箱不合配");
    assert!(
        none_v.refusal.contains("无沙箱只能用不需要文件围栏"),
        "{:?}",
        none_v.refusal
    );
    let host_p = pick(&plain, HOST_POLICY);
    assert!(
        host_p.available,
        "plain 不强制围栏，带围栏的 host 合配（共享树当可写 home）"
    );
    assert!(pick(&plain, NONE_POLICY).available, "plain 配无沙箱");
}

/// 目的：虚拟机档的稳定根按**工作区**取，不按会话树取：同一工作区开第二棵树不移动挂载点，guest 因此能跨会话复用。
/// 约束：会话树根一定在工作区根之下，所以它不单独成挂载；共享区在内部绑定下也不重复挂。
#[test]
pub(crate) fn vm_stable_root_is_the_workspace_not_the_session_tree() {
    use crate::units::business::work::api::{check_stable_roots, stable_roots};
    let workspace = PathBuf::from("workspaces").join("w");
    let tree_one = workspace.join("trees").join("w");
    let tree_two = workspace.join("trees").join("w2");
    let boxes = |tree: &std::path::Path| crate::units::business::workbench::api::Benches {
        shared: workspace.join("work"),
        workspace_root: workspace.clone(),
        tree_root: tree.to_path_buf(),
        list: Vec::new(),
        codec: None,
    };
    let (rw_one, ro_one) = stable_roots(&boxes(&tree_one));
    let (rw_two, ro_two) = stable_roots(&boxes(&tree_two));
    assert_eq!(
        rw_one,
        vec![workspace.clone()],
        "稳定根是工作区根：{:?}",
        rw_one
    );
    assert_eq!(rw_one, rw_two, "换一棵会话树不改变挂载点");
    assert!(ro_one.is_empty() && ro_two.is_empty(), "稳定根本身整棵可写");
    assert!(
        !rw_one.contains(&tree_one) && !rw_one.contains(&tree_two),
        "会话树不单独成挂载：{:?}",
        rw_one
    );
    let bridge =
        crate::units::business::vm::api::PathBridge::for_session(std::env::consts::OS, None);
    check_stable_roots(&boxes(&tree_two), &bridge).expect("工作区里的树要能挂");
    let stray = crate::units::business::workbench::api::Benches {
        shared: workspace.join("work"),
        workspace_root: workspace.clone(),
        tree_root: PathBuf::from("elsewhere").join("trees").join("w"),
        list: Vec::new(),
        codec: None,
    };
    let why = check_stable_roots(&stray, &bridge).expect_err("树不在工作区里要拒");
    assert!(why.contains("会话树根不在工作区内"), "{why}");
}

/// 目的：外部绑定的共享区在用户盘上，与工作区根互不包含：虚拟机档要各挂一条，不能漏挂共享区。
#[test]
pub(crate) fn vm_stable_roots_keep_the_external_shared_area() {
    use crate::units::business::work::api::stable_roots;
    let workspace = PathBuf::from("workspaces").join("w");
    let external = PathBuf::from("D:").join("proj").join("shared");
    let boxes = crate::units::business::workbench::api::Benches {
        shared: external.clone(),
        workspace_root: workspace.clone(),
        tree_root: workspace.join("trees").join("w"),
        list: Vec::new(),
        codec: None,
    };
    let (rw, _ro) = stable_roots(&boxes);
    assert_eq!(
        rw,
        vec![external, workspace],
        "两条稳定根：外共享区 + 工作区"
    );
}
