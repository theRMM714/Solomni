//! 目的：工作区身份不变量——id 是内部存储键、name 是显示标签、外部根按根复用（一根一工作区）。
//! 管：默认命名与显示名覆盖、重名放行与存储键静默去重、落点身份认根（同卷移走仍认出）、同根拒建第二个。
//! 不管：重命名 / 改根动作（呈现层用例）、共享区版本化（`work.rs`）。
//! 联动：`src/units/business/workspace/service/ops.rs`、`docs/storage/README.md`。

use crate::units::business::workbench::api::VERSIONED_POLICY;
use crate::units::business::workspace::api::{PlaceCtx, WorkspaceSpec};

/// 目的：本族用例的环境事实——真实宿主探针 + 产品根（外部根要真目录才过规范化与可写探测）。
fn ctx_of<'a>(
    probe: &'a dyn crate::kernel::ports::HostProbe,
    product: &'a std::path::Path,
) -> PlaceCtx<'a> {
    PlaceCtx {
        product,
        side: crate::units::pure::exec_model::api::Side::Host,
        probe,
    }
}

fn spec(name: Option<&str>, root: Option<std::path::PathBuf>) -> WorkspaceSpec {
    WorkspaceSpec {
        name: name.map(str::to_string),
        policy: VERSIONED_POLICY.to_string(),
        root,
    }
}

/// 目的：隔离产品根 + 兄弟外部根（都在 target/test-scratch 内）——外部根天然在产品根之外，互相包含校验才放行。
/// 约束：dev.js 注入的临时目录落在仓库内，不能当外部根；产品根也不用仓库根（同理会互相包含）。
fn fixture(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = crate::tests::scratch(&format!("ws-identity-{}", tag));
    let product = base.join("product");
    std::fs::create_dir_all(&product).expect("建隔离产品根");
    (base, product)
}

/// 目的：绑外部根不给显示名——存储键与显示名都取目录名，并记下根的落点身份。
#[test]
fn external_root_defaults_name_to_directory_and_records_locus() {
    let (ws, _dirs, _store) = super::support::work_ws();
    let probe = crate::tests::doubles::test_host_probe();
    let (base, product) = fixture("naming");
    let dir = base.join("proj");
    std::fs::create_dir_all(&dir).expect("造外部根");
    let top = ws
        .layout
        .create(
            &spec(None, Some(dir.clone())),
            &ctx_of(&*probe, &product),
            &*ws.bench,
        )
        .expect("建工作区");
    assert_eq!(top.id, "proj", "存储键取目录名");
    assert_eq!(top.name, "proj", "默认显示名取目录名");
    assert_eq!(
        top.root_locus.as_deref(),
        Some(
            crate::kernel::api::locus::locus_of(&dir)
                .expect("落点身份")
                .key()
                .as_str()
        ),
        "根的落点身份要记进记录"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：一根一工作区——同根 ensure 复用、同根 create 拒建第二个、策略不一致拒绝复用。
#[test]
fn one_root_one_workspace_reuse_and_refusal() {
    let (ws, _dirs, _store) = super::support::work_ws();
    let probe = crate::tests::doubles::test_host_probe();
    let (base, product) = fixture("oneroot");
    let dir = base.join("proj");
    std::fs::create_dir_all(&dir).expect("造外部根");
    let ctx = ctx_of(&*probe, &product);
    let first = ws
        .layout
        .create(&spec(None, Some(dir.clone())), &ctx, &*ws.bench)
        .expect("建工作区");
    let again = ws
        .layout
        .ensure(
            &spec(Some("别的显示名"), Some(dir.clone())),
            &ctx,
            &*ws.bench,
        )
        .expect("同根复用");
    assert_eq!(again.id, first.id, "同根加入已有工作区，不建第二个");
    assert_eq!(again.name, first.name, "复用不改已有显示名");
    let err = ws
        .layout
        .create(&spec(None, Some(dir.clone())), &ctx, &*ws.bench)
        .unwrap_err();
    assert!(err.contains("一个根只对应一个工作区"), "{err}");
    let mut other = spec(None, Some(dir.clone()));
    other.policy = crate::units::business::workbench::api::PLAIN_POLICY.to_string();
    let err = ws.layout.ensure(&other, &ctx, &*ws.bench).unwrap_err();
    assert!(err.contains("策略"), "策略不一致不能复用：{err}");
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：同卷移走 / 改名外部根——路径文本对不上时靠落点身份仍认出旧工作区（改根动作据此无缝换绑）。
#[test]
fn moved_root_same_volume_is_recognized_by_locus() {
    let (ws, _dirs, _store) = super::support::work_ws();
    let probe = crate::tests::doubles::test_host_probe();
    let (base, product) = fixture("move");
    let old = base.join("甲");
    let new = base.join("乙");
    std::fs::create_dir_all(&old).expect("造外部根");
    let ctx = ctx_of(&*probe, &product);
    let first = ws
        .layout
        .create(&spec(None, Some(old.clone())), &ctx, &*ws.bench)
        .expect("建工作区");
    std::fs::rename(&old, &new).expect("同卷改名");
    let found = ws
        .layout
        .by_root(&new)
        .expect("按根反查")
        .expect("落点身份要认出旧工作区");
    assert_eq!(found.id, first.id);
    let joined = ws
        .layout
        .ensure(&spec(None, Some(new.clone())), &ctx, &*ws.bench)
        .expect("同根（新路径）复用");
    assert_eq!(joined.id, first.id, "复用而不是新建");
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：显示名允许重名、允许目录非法字符；存储键静默去重，重名不靠名字唯一而靠 id 区分。
#[test]
fn display_names_may_duplicate_while_storage_keys_stay_unique() {
    let (ws, _dirs, _store) = super::support::work_ws();
    let probe = crate::tests::doubles::test_host_probe();
    let (base, product) = fixture("label");
    let ctx = ctx_of(&*probe, &product);
    let a = ws
        .layout
        .create(&spec(Some("重名"), None), &ctx, &*ws.bench)
        .expect("产品内建工作区");
    let b = ws
        .layout
        .create(&spec(Some("重名"), None), &ctx, &*ws.bench)
        .expect("重名放行");
    assert_eq!(a.name, b.name, "显示名允许重名");
    assert_eq!(a.id, "重名");
    assert_eq!(b.id, "重名-2", "存储键静默去重");
    let dir = base.join("proj");
    std::fs::create_dir_all(&dir).expect("造外部根");
    let c = ws
        .layout
        .create(&spec(Some("取 名:一"), Some(dir.clone())), &ctx, &*ws.bench)
        .expect("显示名覆盖目录名");
    assert_eq!(c.name, "取 名:一", "显示名不受目录文法约束");
    assert_eq!(c.id, "proj", "存储键仍取目录名");
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：显示名与产品内给名的边界——空 / 控制字符拒绝，产品内不给名拒绝。
#[test]
fn label_and_inner_name_boundaries_are_refused() {
    let (ws, _dirs, _store) = super::support::work_ws();
    let probe = crate::tests::doubles::test_host_probe();
    let (base, product) = fixture("badlabel");
    let ctx = ctx_of(&*probe, &product);
    let dir = base.join("proj");
    std::fs::create_dir_all(&dir).expect("造外部根");
    for bad in ["", "a\nb"] {
        let err = ws
            .layout
            .create(&spec(Some(bad), Some(dir.clone())), &ctx, &*ws.bench)
            .unwrap_err();
        assert!(err.starts_with("工作区名"), "{err}");
    }
    let err = ws
        .layout
        .create(&spec(None, None), &ctx, &*ws.bench)
        .unwrap_err();
    assert!(err.contains("产品内工作区必须给名字"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}
