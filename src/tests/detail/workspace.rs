//! 目的：工作区根边界在真实文件系统身份上的用例。
//! 管：文本写法互不包含但落点包含（`..` 别名）时 `check_bounds` 拒绝。
//! 不管：纯文本包含与外部根策略（在 `workspace/service/roots.rs` 内联用例）。
//! 联动：`src/units/business/workspace/service/roots.rs`；隔离根 `tests::scratch`。

use crate::kernel::api::locus::place_contains;
use crate::tests::scratch;
use crate::units::business::workspace::service::roots::check_bounds;

#[test]
fn check_bounds_catches_place_identity_containment_when_text_differs() {
    let base = scratch("ws-roots-place-bounds");
    std::fs::create_dir_all(base.join("a")).expect("建中间目录");
    std::fs::create_dir_all(base.join("real").join("prod")).expect("建真实目录");
    let alias = base.join("a").join("..").join("real");
    let real = base.join("real");
    let prod = real.join("prod");
    assert!(
        !alias.starts_with(&prod) && !prod.starts_with(&alias) && alias != prod,
        "两边文本写法互不包含：{alias:?} / {prod:?}"
    );
    let first = place_contains(&alias, &prod);
    let reverse = place_contains(&prod, &alias);
    assert!(
        first && !reverse,
        "只有 root 物理包含 product：{first}/{reverse}"
    );
    assert!(
        check_bounds(&alias, &prod).is_err(),
        "落点身份要抓住 alias 根"
    );

    let alias_prod = alias.join("prod");
    assert!(
        !alias_prod.starts_with(&real) && !real.starts_with(&alias_prod) && alias_prod != real,
        "反向的两边文本写法也互不包含"
    );
    let first = place_contains(&alias_prod, &real);
    let reverse = place_contains(&real, &alias_prod);
    assert!(
        !first && reverse,
        "只有 product 物理包含 root：{first}/{reverse}"
    );
    assert!(
        check_bounds(&alias_prod, &real).is_err(),
        "落点身份要抓住 alias 的产品根"
    );

    let _ = std::fs::remove_dir_all(&base);
}
