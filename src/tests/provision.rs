//! 目的：补齐能力的入站面用例——只经组合根拿到 `Provision` 契约，不碰内部台账与端口实现。
//! 管：空根上的补齐状态、未知 id 的拒绝（都要求不联网、不装任何东西）。
//! 不管：清单解析与身份判定的纯规则（内联在实现旁）、真实端口下的整条管线（`src/tests/detail/provision/`）。
//! 联动：被测入口是 `crate::entry::assembly::provision` 与 `units::business::provision::api::Provision`。

use crate::entry::assembly;
use crate::units::business::provision::api::Provision;

/// 目的：给不存在的 id 要如实拒绝，且不碰网络——调用方不必知道清单里有哪些条目。
#[test]
fn unknown_dep_id_is_refused() {
    let root = crate::tests::scratch("provision-missing");
    let p = assembly::provision(&root);
    let err = p
        .ensure(&["不存在".to_string()], &mut |_| {})
        .expect_err("不存在的 id 要拒");
    assert!(err.contains("没有匹配"), "{}", err);
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：空根上的状态如实报「全都不在位」——界面据此提示要补什么，不是报错。
#[test]
fn status_on_an_empty_root_reports_everything_missing() {
    let root = crate::tests::scratch("provision-empty-status");
    let got = assembly::provision(&root).status().expect("状态要能读");
    assert!(!got.is_empty(), "清单非空，状态不能是空表");
    for d in &got {
        assert!(!d.present, "空根上 {} 不该算在位", d.id);
        assert!(!d.stale, "空根上 {} 没有可判 stale 的安装", d.id);
    }
    let _ = std::fs::remove_dir_all(&root);
}
