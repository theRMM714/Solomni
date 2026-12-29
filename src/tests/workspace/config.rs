//! 目的：配置视图的读、改与冻结。
//! 管：设置项读取、更新、冻结后的行为。
//! 不管：登记处（`src/tests/registry.rs`）。
//! 联动：`rules/specs/registry.md`。

use super::super::builders::*;
use super::super::prelude::*;
use crate::units::business::session_model::api::SINGLE;

#[test]
pub(crate) fn session_config_reports_tier_missing_and_runtimes_dir() {
    let hist = Arc::new(InMemoryHistory::new());
    let guest = crate::tests::test_guest("cfg-vm");
    seed_session(
        &hist,
        "w",
        SINGLE,
        vec![agent_meta("a", &["a"], Some("m"))],
        TargetSpec {
            side: Side::Guest,
            guest: Some(guest),
            ..Default::default()
        },
    );
    let core = core_with_pkgs(
        vec![module_with_runtimes("a", &["python"])],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    let cfg = core.session_config("w").unwrap();
    assert_eq!(cfg.sid, "w");
    assert_eq!(cfg.kind, SINGLE);
    assert!(!cfg.started, "没有内容的会话 = 还没开过");
    assert_eq!(cfg.sandbox.policy, "vm");
    assert_eq!(cfg.agents[0].model, "m");
    assert_eq!(
        cfg.runtime.missing.get("a"),
        Some(&vec!["python".to_string()])
    );
    assert!(
        cfg.runtimes_dir.ends_with("/runtimes"),
        "{}",
        cfg.runtimes_dir
    );
    assert!(core.session_config("没有这个会话").is_err());
}
