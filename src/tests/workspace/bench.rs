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
        real_workdirs(root.join("session")),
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
        meta.workspace.policy,
        crate::units::business::workbench::api::VERSIONED_POLICY,
        "没选就是带围栏会话的缺省策略"
    );
    let dir = product.join("session").join(&sid);
    assert!(dir.join(".work").is_dir(), "版本控制要建版本库目录");
    assert!(dir.join("work").is_dir(), "共享区仍要建");
}

/// 目的：plain 不建版本库目录（没有提交 / 回档 / 留档的落点），但共享区与私沙照旧。
/// 约束：plain 的共享区就是工作树，所以它只跟无沙箱的执行环境配对。
#[test]
pub(crate) fn plain_workbench_skips_the_store_and_keeps_the_shared_area() {
    let (mut core, product) = core_at("bench-plain");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.sandbox = none_decl();
    spec.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    let sid = core.create_work(spec).expect("plain 能建").sid;
    let (meta, _) = core.history_read(&sid).expect("读回会话");
    assert_eq!(meta.workspace.policy, "plain");
    let dir = product.join("session").join(&sid);
    assert!(!dir.join(".work").exists(), "不版本控制就不该留版本库目录");
    assert!(dir.join("work").is_dir(), "共享区仍要建");
    assert!(dir.join("a").is_dir(), "私沙仍要建");
}

/// 目的：带文件围栏的会话不能选 plain——那等于让围栏把整棵共享树授成可写，共享区就不再是共享区。
#[test]
pub(crate) fn a_fenced_session_cannot_pick_the_plain_bench() {
    let (mut core, _product) = core_at("bench-plain-fenced");
    let mut spec = work("w", SINGLE, &["a"]);
    spec.bench = Some(crate::units::business::workbench::api::PLAIN_POLICY.to_string());
    let err = core.create_work(spec).expect_err("带围栏不能建 plain");
    assert!(err.contains("带文件围栏的执行环境不能用"), "{err}");
    assert!(err.contains("共享区就是工作树"), "{err}");
    assert!(
        err.contains("versioned") || err.contains("版本控制"),
        "要指出能改选哪个：{err}"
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
    assert!(err.contains("不版本控制"), "要指出能改选哪个：{err}");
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
    assert_eq!(
        meta.workspace.policy, "plain",
        "子会话的声明要随根会话的工作台"
    );
    assert_eq!(meta.workspace.root, None, "外部根仍然只记在根会话上");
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
