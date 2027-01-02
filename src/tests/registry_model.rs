//! 目的：登记处读模型验收——共享快照版本一致性、四份 yaml 外部合法变更收敛、非法内容稳定窗口 / 错误态 / 修复清除、
//!   写前权威校验与 expected_version 冲突拒绝（含 watcher 已吸收外部修改后的旧表单保存）。
//! 管：`RegistryService` + `RegistryModel` + `YamlSettingsStore` 的真实落盘与 watcher 对账。
//! 不管：yaml 字段级校验规则（registry.rs）与 llm 探测（其他测试）。
//! 联动：`catalog::registry::service::registry_model`。

use crate::units::business::catalog::registry::api::Registry;
use crate::units::business::catalog::registry::api::Settings;
use crate::units::business::catalog::registry::detail::yaml_settings::YamlSettingsStore;
use crate::units::business::catalog::registry::ports::SettingsStore;
use crate::units::business::catalog::registry::service::RegistryService;
use crate::units::business::catalog::registry::service::registry_model::RegistryTiming;
use crate::units::pure::registry_model::api::{
    Agent, AgentPreset, AgentPresets, ModelEntry, Provider,
};
use crate::units::resource::home::api::Home;
use crate::units::resource::home::detail::FsHome;
use crate::units::resource::home::service::HomeService;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn fast() -> RegistryTiming {
    RegistryTiming {
        stable_window: Duration::from_millis(60),
        debounce: Duration::from_millis(10),
        max_debounce: Duration::from_millis(40),
        healthy_interval: Duration::from_millis(40),
        degraded_interval: Duration::from_millis(10),
        retry_interval: Duration::from_millis(20),
    }
}

fn slow() -> RegistryTiming {
    RegistryTiming {
        stable_window: Duration::from_secs(60),
        debounce: Duration::from_secs(60),
        max_debounce: Duration::from_secs(60),
        healthy_interval: Duration::from_secs(60),
        degraded_interval: Duration::from_secs(60),
        retry_interval: Duration::from_secs(60),
    }
}

fn presets() -> AgentPresets {
    AgentPresets {
        base: "standard".to_string(),
        presets: vec![AgentPreset {
            id: "standard".to_string(),
            name: "标准".to_string(),
            note: String::new(),
            chara: String::new(),
            modules: Vec::new(),
            model: None,
            tools: vec!["shell".to_string()],
        }],
    }
}

fn wait_until<F: Fn() -> bool>(timeout: Duration, cond: F) -> bool {
    let deadline = Instant::now() + timeout;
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

struct Fixture {
    home: PathBuf,
    store: Arc<dyn SettingsStore + Send + Sync>,
    service: RegistryService,
}

fn fixture(tag: &str, timing: RegistryTiming) -> Fixture {
    let root = crate::tests::scratch(&format!("registry-model-{tag}"));
    let home = root.join("data/.home");
    let _ = std::fs::create_dir_all(&home);
    let home_port: Arc<dyn Home> = Arc::new(HomeService::new(Box::new(FsHome::new(home.clone()))));
    let store: Arc<dyn SettingsStore + Send + Sync> =
        Arc::new(YamlSettingsStore::new(Arc::clone(&home_port)));
    let mut service = RegistryService::with_timing(
        Arc::clone(&store),
        crate::tests::doubles::test_llm_demo(),
        Arc::new(crate::kernel::ports::NoopLog),
        presets(),
        timing,
    )
    .expect("装配登记处");
    service.watch_home(home.clone());
    Fixture {
        home,
        store,
        service,
    }
}

fn external(store: &dyn SettingsStore, change: impl FnOnce(&mut Settings)) {
    let mut s = store.load().expect("外部读");
    change(&mut s);
    store.save(&s).expect("外部写");
}

#[test]
fn state_view_is_same_version_and_any_legal_external_change_converges() {
    let mut fx = fixture("four-files", fast());
    let version = fx.service.version();
    fx.service
        .provider_upsert(version, "p1", "http://x", "k")
        .expect("写供应商");
    let base = fx.service.version();
    let state = fx.service.state_view();
    assert_eq!(state.version, base);
    assert_eq!(state.providers.len(), 1);

    external(fx.store.as_ref(), |s| {
        s.providers.insert(
            "p2".to_string(),
            Provider {
                base_url: "http://p2".to_string(),
                api_key: "k2".to_string(),
            },
        );
    });
    assert!(
        wait_until(Duration::from_secs(3), || {
            let st = fx.service.state_view();
            st.version > base && st.providers.iter().any(|p| p.id == "p2")
        }),
        "外部改 providers.yaml 提升版本并收敛"
    );

    let v = fx.service.version();
    external(fx.store.as_ref(), |s| {
        s.models.insert(
            "m2".to_string(),
            ModelEntry {
                name: "M2".to_string(),
                api_model: "m2".to_string(),
                provider: "p1".to_string(),
                note: String::new(),
                tools: Default::default(),
                context: 32_000,
                thinking: Default::default(),
            },
        );
    });
    assert!(
        wait_until(Duration::from_secs(3), || {
            let st = fx.service.state_view();
            st.version > v && st.models.iter().any(|m| m.id == "m2")
        }),
        "外部改 models.yaml 提升版本并收敛"
    );

    let v = fx.service.version();
    external(fx.store.as_ref(), |s| s.app.streaming = false);
    assert!(
        wait_until(Duration::from_secs(3), || {
            let st = fx.service.state_view();
            st.version > v && !st.settings.streaming
        }),
        "外部改 settings.yaml 提升版本并收敛"
    );

    let v = fx.service.version();
    external(fx.store.as_ref(), |s| {
        s.agents.insert(
            "a1".to_string(),
            Agent {
                modules: Vec::new(),
                connections: Vec::new(),
                model: None,
                note: String::new(),
                chara: String::new(),
                tools: Vec::new(),
            },
        );
    });
    assert!(
        wait_until(Duration::from_secs(3), || {
            let st = fx.service.state_view();
            st.version > v && st.agents.iter().any(|a| a.name == "a1")
        }),
        "外部改 agents.yaml 提升版本并收敛"
    );
    assert_eq!(fx.service.state_view().version, fx.service.version());
}

#[test]
fn malformed_external_yaml_keeps_last_good_then_reports_error_and_recovers() {
    let mut fx = fixture("invalid", fast());
    let version = fx.service.version();
    fx.service
        .provider_upsert(version, "p1", "http://x", "k")
        .expect("写供应商");
    let base = fx.service.version();

    // 半写/坏内容：稳定窗口内保留 last-good，不报错也不覆盖盘面。
    let providers_path = fx.home.join("providers.yaml");
    let good_text = std::fs::read_to_string(&providers_path).expect("原 providers");
    std::fs::write(&providers_path, "providers: [").expect("写坏内容");
    std::thread::sleep(Duration::from_millis(25));
    let during = fx.service.state_view();
    assert!(during.error.is_none(), "稳定窗口内不发布错误态");
    assert!(during.providers.iter().any(|p| p.id == "p1"));

    // 超过稳定窗口：发布 last-good + 错误态并升版本；读仍可用但错误可见。
    assert!(
        wait_until(Duration::from_secs(3), || {
            fx.service
                .state_view()
                .error
                .as_deref()
                .is_some_and(|e| e.contains("providers.yaml"))
        }),
        "超过稳定窗口后发布 registry_error"
    );
    let errored = fx.service.state_view();
    assert!(errored.version > base, "错误态发布提升版本");
    assert!(
        errored.providers.iter().any(|p| p.id == "p1"),
        "读侧保留 last-good"
    );
    assert!(fx.service.load_error().is_some());
    let err_version = errored.version;
    // 错误期间任何写动作都拒绝（即使只改其他文件 / 盘面是好的文件）。
    let app = fx.service.app_settings();
    let rejected = fx.service.set_app_settings(errored.version, app);
    assert!(rejected.unwrap_err().contains("非法"));
    assert_eq!(fx.service.version(), err_version, "被拒绝的写不推进版本");

    // 外部修好：错误自动清除并再升版本；旧错误版本上的写仍拒绝，新版本可写。
    std::fs::write(&providers_path, &good_text).expect("修好 providers");
    assert!(
        wait_until(Duration::from_secs(3), || {
            let st = fx.service.state_view();
            st.version > err_version && st.error.is_none()
        }),
        "修好后自动清除错误并推进版本"
    );
    let fixed = fx.service.version();
    assert!(
        fx.service
            .provider_upsert(err_version, "p9", "http://x", "k")
            .is_err()
    );
    fx.service
        .provider_upsert(fixed, "p9", "http://x", "k")
        .expect("修复后当前版本可以写");

    // 稳定窗口内修复：不发布错误态。
    let before = fx.service.version();
    std::fs::write(&providers_path, "providers: [").expect("再次写坏");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&providers_path, &good_text).expect("窗口内修好");
    std::thread::sleep(Duration::from_millis(180));
    let after = fx.service.state_view();
    assert!(after.error.is_none(), "窗口内修复不留下永久错误");
    assert!(after.version >= before);
}

#[test]
fn stale_expected_version_is_rejected_even_after_watcher_absorbed_external_change() {
    let mut fx = fixture("stale", fast());
    let v = fx.service.version();
    fx.service
        .provider_upsert(v, "p1", "http://x", "k")
        .expect("写供应商");
    let observed = fx.service.version();
    external(fx.store.as_ref(), |s| s.app.streaming = false);
    assert!(
        wait_until(Duration::from_secs(3), || {
            let st = fx.service.state_view();
            st.version > observed && !st.settings.streaming
        }),
        "watcher 先吸收外部合法修改"
    );
    let latest = fx.service.version();
    assert_ne!(latest, observed);
    let err = fx
        .service
        .provider_upsert(observed, "p3", "http://x", "k")
        .unwrap_err();
    assert!(
        err.contains("版本已变化") || err.contains("外部修改"),
        "旧表单保存被拒并提示刷新：{err}"
    );
    assert_eq!(fx.service.version(), latest, "冲突拒绝不推进版本");
    assert!(
        !fx.service.provider_views().iter().any(|p| p.id == "p3"),
        "旧表单内容不能写进盘面"
    );
    fx.service
        .provider_upsert(latest, "p3", "http://x", "k")
        .expect("刷新后重试成功");
}

#[test]
fn write_before_watcher_absorbs_external_change_refreshes_snapshot_and_rejects() {
    let mut fx = fixture("preflight", slow());
    let v = fx.service.version();
    fx.service
        .provider_upsert(v, "p1", "http://x", "k")
        .expect("写供应商");
    let _ = fx.service.state_view();
    std::thread::sleep(Duration::from_millis(80));
    let _ = fx.service.state_view();
    let before = fx.service.version();
    external(fx.store.as_ref(), |s| s.app.streaming = false);
    let err = fx
        .service
        .provider_upsert(before, "p3", "http://x", "k")
        .unwrap_err();
    assert!(
        err.contains("已在外部修改"),
        "写前权威读盘发现外部修改：{err}"
    );
    let after = fx.service.state_view();
    assert!(after.version > before, "发布外部最新快照");
    assert!(!after.settings.streaming);
    assert!(!after.providers.iter().any(|p| p.id == "p3"));
    fx.service
        .provider_upsert(after.version, "p3", "http://x", "k")
        .expect("用新版本重试成功");
}

struct ToggleFailStore {
    inner: Arc<dyn SettingsStore + Send + Sync>,
    fail_save: Arc<AtomicBool>,
}

impl SettingsStore for ToggleFailStore {
    fn load(&self) -> Result<Settings, String> {
        self.inner.load()
    }
    fn save(&self, settings: &Settings) -> Result<(), String> {
        if self.fail_save.load(Ordering::Acquire) {
            return Err("注入写失败".to_string());
        }
        self.inner.save(settings)
    }
}

#[test]
fn failed_save_keeps_snapshot_and_version_and_next_write_still_works() {
    let root = crate::tests::scratch("registry-model-save-fail");
    let home = root.join("data/.home");
    let _ = std::fs::create_dir_all(&home);
    let home_port: Arc<dyn Home> = Arc::new(HomeService::new(Box::new(FsHome::new(home.clone()))));
    let inner: Arc<dyn SettingsStore + Send + Sync> =
        Arc::new(YamlSettingsStore::new(Arc::clone(&home_port)));
    let fail_save = Arc::new(AtomicBool::new(false));
    let store: Arc<dyn SettingsStore + Send + Sync> = Arc::new(ToggleFailStore {
        inner: Arc::clone(&inner),
        fail_save: Arc::clone(&fail_save),
    });
    let mut service = RegistryService::with_timing(
        store,
        crate::tests::doubles::test_llm_demo(),
        Arc::new(crate::kernel::ports::NoopLog),
        presets(),
        fast(),
    )
    .expect("装配");
    service.watch_home(home.clone());
    let v = service.version();
    service
        .provider_upsert(v, "p1", "http://x", "k")
        .expect("写供应商");
    let before = service.version();
    let state_before = service.state_view();
    fail_save.store(true, Ordering::Release);
    let err = service
        .provider_upsert(before, "p2", "http://x", "k")
        .unwrap_err();
    assert!(err.contains("注入写失败"), "{err}");
    let after = service.state_view();
    assert_eq!(after.version, before, "失败不动版本");
    assert_eq!(after.providers.len(), state_before.providers.len());
    assert!(!after.providers.iter().any(|p| p.id == "p2"));
    fail_save.store(false, Ordering::Release);
    service
        .provider_upsert(before, "p2", "http://x", "k")
        .expect("恢复后同版本可写");
    assert!(service.version() > before);
}
