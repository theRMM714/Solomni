//! 目的：模块读模型验收——共享快照版本一致性、清单 / 启停 / 信任外部修改最终收敛、状态与信任非法内容稳定窗口 / 错误态 / 修复清除、
//!   写前权威读盘与 expected_version 冲突拒绝（含 watcher 已吸收外部修改后的旧表单保存）、写失败不动快照版本。
//! 管：`Modules` 入站面 + 真实 FsModules / YamlModuleState / YamlModuleTrust / FsConfigStore / watcher 对账（装配经测试替身层）。
//! 不管：模块契约逐条校验（detail::modules）与配置字段校验（config）。
//! 联动：catalog::modules::service。

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn wait_until<F: Fn() -> bool>(cond: F) -> bool {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn put_module(modules_dir: &Path, id: &str, yaml: &str) {
    let dir = modules_dir.join(id);
    std::fs::create_dir_all(&dir).expect("建模块目录");
    std::fs::write(dir.join("module.yaml"), yaml).expect("写清单");
}

fn manifest(id: &str, version: &str) -> String {
    format!("id: {id}\nversion: {version}\nbrief: 外部模块\nsystem: 用法：{id}\n")
}
#[test]
fn manifest_external_changes_converge_and_raise_version() {
    let fx = crate::tests::doubles::read_models::modules_model_service("manifest");
    let v0 = fx.service.version();
    assert_eq!(fx.service.state_view().version, v0);
    put_module(&fx.modules_dir, "ext", &manifest("ext", "0.1.0"));
    assert!(
        wait_until(|| {
            let st = fx.service.state_view();
            st.version > v0 && st.roster.pending.iter().any(|m| m.manifest.id == "ext")
        }),
        "外部新增第三方目录后进入待信任并推进版本"
    );
    let v1 = fx.service.version();
    fx.service.trust_module(v1, "ext").expect("信任");
    let trusted = fx.service.state_view();
    assert!(trusted.version > v1);
    assert!(
        trusted
            .roster
            .modules
            .iter()
            .any(|m| m.manifest.id == "ext")
    );
    assert!(trusted.roster.pending.is_empty());
    assert!(fx.service.module_enabled("ext"));
    assert_eq!(fx.service.state_view().version, fx.service.version());

    let v2 = fx.service.version();
    put_module(&fx.modules_dir, "ext", &manifest("ext", "0.2.0"));
    assert!(
        wait_until(|| {
            let st = fx.service.state_view();
            st.version > v2
                && st.roster.pending.iter().any(|m| m.manifest.id == "ext")
                && st.roster.modules.is_empty()
                && !fx.service.module_enabled("ext")
        }),
        "外部升级版本后信任不再匹配并回到待信任"
    );

    let v3 = fx.service.version();
    std::fs::remove_dir_all(fx.modules_dir.join("ext")).expect("移出模块");
    assert!(
        wait_until(|| {
            let st = fx.service.state_view();
            st.version > v3 && st.roster.modules.is_empty() && st.roster.pending.is_empty()
        }),
        "外部移出模块即从清单消失并推进版本"
    );
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn external_state_and_trust_errors_use_stable_window_and_recover() {
    let fx = crate::tests::doubles::read_models::modules_model_service("state-error");
    put_module(&fx.modules_dir, "ext", &manifest("ext", "0.1.0"));
    assert!(wait_until(|| fx
        .service
        .state_view()
        .roster
        .pending
        .iter()
        .any(|m| m.manifest.id == "ext")));
    let v = fx.service.version();
    fx.service.trust_module(v, "ext").expect("信任");
    assert!(fx.service.module_enabled("ext"));

    // 外部合法改 modules.yaml：升版本并让有效启停更新。
    let v1 = fx.service.version();
    let state_path = fx.home_dir.join("modules.yaml");
    std::fs::write(&state_path, "modules:\n  ext:\n    enabled: false\n").expect("外部改启停");
    assert!(
        wait_until(|| fx.service.version() > v1 && !fx.service.module_enabled("ext")),
        "外部改 modules.yaml 生效并推进版本"
    );
    assert!(
        fx.service
            .state_view()
            .switches
            .iter()
            .any(|s| s.id == "ext" && !s.enabled),
        "同一快照的开关视图反映外部启停"
    );

    // 非法 modules.yaml：稳定窗口内静默保留 last-good，稳定后发布错误并升版本。
    let base = fx.service.version();
    std::fs::write(&state_path, "modules: [").expect("写坏启停");
    std::thread::sleep(Duration::from_millis(25));
    assert!(fx.service.load_error().is_none(), "稳定窗口内不发布错误");
    assert!(
        !fx.service.module_enabled("ext"),
        "窗口内读仍保留 last-good"
    );
    assert!(
        wait_until(|| fx
            .service
            .load_error()
            .is_some_and(|e| e.contains("modules.yaml"))),
        "稳定窗口后发布模块错误态"
    );
    let errored = fx.service.state_view();
    assert!(errored.version > base);
    assert!(errored.error.is_some());
    assert!(!fx.service.module_enabled("ext"));
    let rejected = fx
        .service
        .set_module_enabled(errored.version, "ext", true)
        .unwrap_err();
    assert!(rejected.contains("非法"), "错误期间写动作拒绝：{rejected}");
    assert_eq!(
        fx.service.version(),
        errored.version,
        "被拒绝的写不推进版本"
    );

    // 外部修复：自动清错并推进版本；旧的错误版本写仍冲突。
    std::fs::write(&state_path, "modules: {}\n").expect("修好启停");
    assert!(
        wait_until(
            || fx.service.state_view().error.is_none() && fx.service.version() > errored.version
        ),
        "修复后自动清错并推进版本"
    );
    let fixed = fx.service.version();
    assert!(
        fx.service
            .set_module_enabled(errored.version, "ext", false)
            .is_err()
    );
    fx.service
        .set_module_enabled(fixed, "ext", false)
        .expect("修复后当前版本可写");
    assert!(!fx.service.module_enabled("ext"));

    // 信任文件非法：同样进入错误态、拒绝写、修复清除。
    let trust_path = fx.home_dir.join("modules-trust.yaml");
    std::fs::write(&trust_path, "versions: [").expect("写坏信任");
    assert!(
        wait_until(|| fx
            .service
            .load_error()
            .is_some_and(|e| e.contains("modules-trust.yaml"))),
        "信任文件非法也发布错误态"
    );
    let bad = fx.service.version();
    assert!(
        fx.service
            .untrust_module(bad, "ext")
            .unwrap_err()
            .contains("非法")
    );
    std::fs::write(&trust_path, "versions:\n  ext: 0.1.0\n").expect("修好信任");
    assert!(wait_until(
        || fx.service.state_view().error.is_none() && fx.service.version() > bad
    ));
    assert!(
        fx.service
            .state_view()
            .roster
            .modules
            .iter()
            .any(|m| m.manifest.id == "ext")
    );
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn stale_expected_version_is_rejected_after_watcher_absorbs_external_change() {
    let fx = crate::tests::doubles::read_models::modules_model_service("stale");
    put_module(&fx.modules_dir, "ext", &manifest("ext", "0.1.0"));
    assert!(wait_until(|| fx
        .service
        .state_view()
        .roster
        .pending
        .iter()
        .any(|m| m.manifest.id == "ext")));
    let v = fx.service.version();
    fx.service.trust_module(v, "ext").expect("信任");
    let observed = fx.service.version();
    std::fs::write(
        fx.home_dir.join("modules.yaml"),
        "modules:\n  ext:\n    enabled: false\n",
    )
    .expect("外部改启停");
    assert!(
        wait_until(|| fx.service.version() > observed && !fx.service.module_enabled("ext")),
        "watcher 先吸收外部修改"
    );
    let latest = fx.service.version();
    let err = fx
        .service
        .set_module_enabled(observed, "ext", true)
        .unwrap_err();
    assert!(
        err.contains("版本已变化") || err.contains("外部修改"),
        "旧表单保存被拒：{err}"
    );
    assert_eq!(fx.service.version(), latest);
    assert!(
        !fx.service.module_enabled("ext"),
        "旧表单内容不得覆盖外部修改"
    );
    fx.service
        .set_module_enabled(latest, "ext", true)
        .expect("刷新后重试成功");
    assert!(fx.service.module_enabled("ext"));
    let _ = std::fs::remove_dir_all(&fx.root);
}

#[test]
fn write_failures_keep_snapshot_and_version() {
    let fx = crate::tests::doubles::read_models::modules_model_fail_fixture("fail");
    let root = fx.root;
    let fail_state = fx.fail_state;
    let fail_trust = fx.fail_trust;
    let service = fx.service;
    assert!(wait_until(|| service
        .state_view()
        .roster
        .pending
        .iter()
        .any(|m| m.manifest.id == "ext")));
    let v = service.version();
    service.trust_module(v, "ext").expect("信任");
    let before = service.version();
    fail_state.store(true, Ordering::Release);
    let err = service
        .set_module_enabled(before, "ext", false)
        .unwrap_err();
    assert!(err.contains("注入模块启停写失败"), "{err}");
    assert_eq!(service.version(), before, "写失败不推进版本");
    assert!(service.module_enabled("ext"), "写失败不改有效启停");
    fail_state.store(false, Ordering::Release);
    service
        .set_module_enabled(before, "ext", false)
        .expect("恢复后同版本可写");
    assert!(service.version() > before);
    assert!(!service.module_enabled("ext"));
    let after_state = service.version();
    fail_trust.store(true, Ordering::Release);
    let err = service.untrust_module(after_state, "ext").unwrap_err();
    assert!(err.contains("注入模块信任写失败"), "{err}");
    assert_eq!(service.version(), after_state);
    assert!(
        service
            .state_view()
            .roster
            .modules
            .iter()
            .any(|m| m.manifest.id == "ext")
    );
    fail_trust.store(false, Ordering::Release);
    service
        .untrust_module(after_state, "ext")
        .expect("恢复后可撤销信任");
    assert!(service.version() > after_state);
    let _ = std::fs::remove_dir_all(&root);
}
