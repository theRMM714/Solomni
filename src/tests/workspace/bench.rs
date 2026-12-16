//! 目的：工作树是会话属性——默认独立工作树、显式共享工作树、子会话继承，工作区始终铺版本库。
//! 管：创建链路（`SessionSpec.worktree` → 会话 meta 的 `worktree`）与铺局、执行环境匹配的实际落盘。
//! 不管：工具面与版本库流程（见 `src/tests/workspace/work/` 与 versions 测试）。
//! 联动：`src/units/business/session_ops/service/create.rs`、`docs/storage/README.md`。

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

/// 目的：默认独立工作树；工作区恒有版本库，记录里不再存策略。
#[test]
pub(crate) fn the_default_session_uses_a_worktree_and_workspace_always_lays_out_a_store() {
    let (mut core, product) = core_at("bench-default");
    let sid = core
        .create_work(work("w", SINGLE, &["a"]))
        .expect("默认工作树能建")
        .sid;
    let (meta, _) = core.history_read(&sid).expect("读回会话");
    assert!(meta.worktree, "缺省使用独立工作树");
    assert_eq!(
        meta.workspace.id, "default",
        "无根会话落产品默认工作区，会话只记它的 id"
    );
    let dir = product.join("workspaces").join("default");
    let record = std::fs::read_to_string(dir.join("workspace.yaml")).expect("读工作区记录");
    assert!(
        !record.contains("policy"),
        "工作区记录里不再有策略：{record}"
    );
    assert!(dir.join(".work").is_dir(), "工作区恒有版本库目录");
    assert!(dir.join("work").is_dir(), "共享区仍要建");
    assert!(dir.join("trees").join("w").is_dir(), "会话树铺在工作区下");
}

/// 目的：共享工作树会话不强制围栏，也不放弃工作区的版本库目录（以后自动提交 main 要用）。
#[test]
pub(crate) fn a_shared_worktree_session_skips_a_private_checkout_but_workspace_keeps_its_store() {
    let (mut core, product) = core_at("bench-shared");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.sandbox = none_decl();
    spec.worktree = false;
    let sid = core.create_work(spec).expect("共享工作树能建").sid;
    let (meta, _) = core.history_read(&sid).expect("读回会话");
    assert!(!meta.worktree, "meta 记下共享工作树");
    assert_eq!(meta.workspace.id, "default");
    let dir = product.join("workspaces").join("default");
    assert!(dir.join(".work").is_dir(), "工作区仍铺版本库目录");
    assert!(dir.join("work").is_dir(), "共享区仍要建");
    assert!(dir.join("trees").join("w").join("a").is_dir(), "私沙仍要建");
}

/// 目的：共享工作树也允许带文件围栏的会话。
#[test]
pub(crate) fn a_fenced_session_can_use_the_shared_worktree() {
    let (mut core, _product) = core_at("bench-shared-fenced");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.worktree = false;
    core.create_work(spec)
        .expect("共享工作树不强制围栏，带围栏的 host 也能建");
}

/// 目的：无沙箱的会话不能用独立工作树——共享区在无沙箱进程里可直写，分支 / 提交的语义会被绕过。
#[test]
pub(crate) fn an_unfenced_session_cannot_use_a_worktree() {
    let (mut core, _product) = core_at("bench-worktree-unfenced");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.sandbox = none_decl();
    let err = core.create_work(spec).expect_err("无沙箱不能建独立工作树");
    assert!(err.contains("无沙箱只能用不需要文件围栏"), "{err}");
    assert!(err.contains("共享工作树"), "要指出能改选哪个：{err}");
}

/// 目的：子会话沿父会话继承工作树；自带的开关值不生效。
#[test]
pub(crate) fn a_child_inherits_the_parents_worktree() {
    let (mut core, _product) = core_at("bench-child");
    let mut root_spec = work("w", SINGLE, &["a"]);
    root_spec.sandbox = none_decl();
    root_spec.worktree = false;
    core.create_work(root_spec).expect("根会话建共享工作树");
    let (prepared, boot) = core
        .prepare_work(work("w--a", SINGLE, &["a"]), Some("w"))
        .expect("子会话沿父继承能建");
    assert!(boot.is_none(), "本机档不要起 guest");
    let sid = core.commit_work(prepared).expect("落盘子会话").sid;
    let (meta, _) = core.history_read(&sid).expect("读回子会话");
    assert_eq!(meta.parent.as_deref(), Some("w"));
    assert!(!meta.worktree, "子会话继承父会话的共享工作树");
    assert_eq!(meta.workspace.id, "default", "子会话挂进同一个默认工作区");
}

/// 目的：同一工作区可以混合有/无工作树的会话——工作树不是工作区策略。
#[test]
pub(crate) fn one_workspace_mixes_sessions_with_and_without_worktree() {
    let (mut core, _product) = core_at("bench-mixed");
    let first = work("first", SINGLE, &["a"]);
    let s1 = core.create_work(first).expect("先建独立工作树会话").sid;
    let mut second = work("second", SINGLE, &["a"]);
    second.sandbox = none_decl();
    second.worktree = false;
    let s2 = core.create_work(second).expect("再建共享工作树会话").sid;
    let (m1, _) = core.history_read(&s1).expect("读回第一会话");
    let (m2, _) = core.history_read(&s2).expect("读回第二会话");
    assert_eq!(m1.workspace.id, m2.workspace.id, "同一工作区");
    assert!(m1.worktree && !m2.worktree, "两条会话各自可用不同工作树");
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

/// 目的：执行环境候选按工作树的围栏需求匹配：独立工作树不合无沙箱，共享工作树两侧都合配。
#[test]
pub(crate) fn sandbox_choices_match_the_worktree_fence_requirement() {
    use crate::units::business::sandbox::api::{HOST_POLICY, NONE_POLICY};
    use crate::units::business::session_ops::api::{SandboxChoice, SandboxChoices};
    let (core, _product) = core_at("bench-choices-fence");
    fn pick<'a>(choices: &'a SandboxChoices, id: &str) -> &'a SandboxChoice {
        choices
            .policies
            .iter()
            .find(|p| p.decl.id == id)
            .expect("策略要在候选表里")
    }
    let worktree = core.sandbox_choices(None, Some(true));
    let shared = core.sandbox_choices(None, Some(false));
    assert!(
        pick(&worktree, HOST_POLICY).available,
        "独立工作树配带围栏的 host"
    );
    let none_v = pick(&worktree, NONE_POLICY);
    assert!(!none_v.available, "独立工作树要围栏，无沙箱不合配");
    assert!(
        none_v.refusal.contains("无沙箱只能用不需要文件围栏"),
        "{:?}",
        none_v.refusal
    );
    let host_p = pick(&shared, HOST_POLICY);
    assert!(host_p.available, "共享工作树不强制围栏，带围栏的 host 合配");
    assert!(pick(&shared, NONE_POLICY).available, "共享工作树配无沙箱");
}

/// 目的：虚拟机档的稳定根按**工作区**取，不按会话树取：同一工作区开第二棵树不移动挂载点，guest 因此能跨会话复用。
/// 约束：会话树根一定在工作区根之下，所以它不单独成挂载；共享区在内部绑定下也不重复挂。
#[test]
pub(crate) fn vm_stable_root_is_the_workspace_not_the_session_tree() {
    use crate::units::business::session_ops::api::{check_stable_roots, stable_roots};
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
    use crate::units::business::session_ops::api::stable_roots;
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
