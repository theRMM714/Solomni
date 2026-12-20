//! 目的：会话类型声明的装载契约：产品自带的表要合法，缺文件与坏规则都如实报。
//! 管：`YamlDecls::load` 的正反用例；表本身就是产品的 `systools/profiles.yaml`。
//! 不管：校验规则逐条（在 `session_model/domain/profile.rs` 的内联用例）；目录与读盘（在 `assets`）。
//! 联动：隔离根 `tests::scratch`。

use super::*;

#[test]
fn the_shipped_table_covers_the_two_modes() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let decls = YamlDecls::new(assets_at(&root))
        .load()
        .expect("产品自带会话类型声明必须合法");
    for kind in ["single", "proxy"] {
        assert!(decls.known(kind), "缺会话类型：{}", kind);
    }
    assert!(decls.profiles().profiles.iter().all(|p| !p.id.is_empty()));
}

#[test]
fn a_missing_or_broken_table_is_an_assembly_error() {
    let root = scratch("yaml-decls");
    let missing = YamlDecls::new(assets_at(&root.join("nope")))
        .load()
        .unwrap_err();
    assert!(missing.contains("会话类型表读不了"), "{}", missing);

    let empty = root.join("empty");
    std::fs::create_dir_all(empty.join("systools")).expect("造空目录");
    assert!(
        YamlDecls::new(assets_at(&empty))
            .load()
            .unwrap_err()
            .contains("会话类型表读不了"),
        "缺文件不能静默造默认"
    );

    let broken = root.join("broken");
    let dir = broken.join("systools");
    std::fs::create_dir_all(&dir).expect("造坏目录");
    std::fs::write(dir.join("profiles.yaml"), "profiles: [").expect("造坏表");
    assert!(
        YamlDecls::new(assets_at(&broken))
            .load()
            .unwrap_err()
            .contains("会话类型表非法"),
        "语法坏要如实报"
    );

    // 语法对、规则不对：同样装配失败，文案点名文件与出问题的那一项。
    let dup = "profiles:\n  - id: single\n  - id: single\n";
    std::fs::write(dir.join("profiles.yaml"), dup).expect("造重复类型的表");
    let err = YamlDecls::new(assets_at(&broken)).load().unwrap_err();
    assert!(err.contains("会话类型重复：single"), "{}", err);

    let _ = std::fs::remove_dir_all(&root);
}
