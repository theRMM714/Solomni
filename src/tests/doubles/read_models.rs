//! 目的：工作区 / 登记处 / 模块读模型测试的真实装配夹具（缩短 / 放慢节拍、可注入写失败）。
//! 管：把真实落盘适配器与 watcher 装进入站面；测试只拿 ::api / ::ports，不直接引用单元内实现。
//! 不管：用例断言本身（各业务测试文件）与替身实现（同目录其它替身）。
//! 联动：`src/tests/workspace/model.rs`、`src/tests/registry_model.rs`、`src/tests/modules_model.rs`。

use super::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
/// 目的：测试可缩短对账节拍的模块时间参数（来源戳 / 外部状态最终收敛用例）。
pub(crate) fn test_modules_timing_fast()
-> crate::units::business::catalog::modules::service::ModulesTiming {
    crate::units::business::catalog::modules::service::ModulesTiming {
        stable_window: std::time::Duration::from_millis(60),
        debounce: std::time::Duration::from_millis(10),
        max_debounce: std::time::Duration::from_millis(40),
        healthy_interval: std::time::Duration::from_millis(50),
        degraded_interval: std::time::Duration::from_millis(10),
        retry_interval: std::time::Duration::from_millis(20),
    }
}

/// 目的：模块读模型测试夹具（真实落盘 + watcher + 缩短节拍）。
pub(crate) struct ModulesModelFixture {
    pub root: PathBuf,
    pub modules_dir: PathBuf,
    pub home_dir: PathBuf,
    pub service: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
}

/// 目的：装配模块读模型夹具（真实 FsModules / YamlModuleState / YamlModuleTrust / FsConfigStore）。
pub(crate) fn modules_model_service(tag: &str) -> ModulesModelFixture {
    let root = crate::tests::scratch(&format!("modules-model-{tag}"));
    let modules_dir = root.join("modules");
    let home_dir = root.join("data/.home");
    std::fs::create_dir_all(&modules_dir).expect("建模块源目录");
    std::fs::create_dir_all(&home_dir).expect("建登记处目录");
    let content: Arc<dyn crate::units::resource::content::api::Content + Send + Sync> = Arc::new(
        crate::units::resource::content::service::ContentService::new(
            &root,
            Box::new(crate::units::resource::content::detail::FsContentFs),
        ),
    );
    let source = Arc::new(
        crate::units::business::catalog::modules::detail::FsModules::new(
            modules_dir.clone(),
            crate::units::pure::tool_names::api::names(),
            crate::units::business::catalog::modules::api::reserved_names(),
            content,
        ),
    );
    let home: Arc<dyn crate::units::resource::home::api::Home> = Arc::new(
        crate::units::resource::home::service::HomeService::new(Box::new(
            crate::units::resource::home::detail::FsHome::new(home_dir.clone()),
        )),
    );
    let state: Arc<
        dyn crate::units::business::catalog::modules::ports::ModuleStateStore + Send + Sync,
    > = Arc::new(
        crate::units::business::catalog::modules::detail::YamlModuleState::new(Arc::clone(&home)),
    );
    let trust: Arc<
        dyn crate::units::business::catalog::modules::ports::ModuleTrustStore + Send + Sync,
    > = Arc::new(
        crate::units::business::catalog::modules::detail::YamlModuleTrust::new(Arc::clone(&home)),
    );
    let service = crate::units::business::catalog::modules::service::ModulesService::with_timing(
        source,
        state,
        trust,
        Arc::new(crate::units::business::catalog::modules::detail::FsConfigStore),
        test_modules_timing_fast(),
    )
    .expect("装配模块服务");
    ModulesModelFixture {
        root,
        modules_dir,
        home_dir,
        service: Arc::new(service),
    }
}

/// 目的：模块写失败用例夹具（可注入状态 / 信任落盘失败）。
pub(crate) struct ModulesModelFailFixture {
    pub root: PathBuf,
    pub fail_state: Arc<AtomicBool>,
    pub fail_trust: Arc<AtomicBool>,
    pub service: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
}

struct ToggleFailState {
    inner: Arc<dyn crate::units::business::catalog::modules::ports::ModuleStateStore + Send + Sync>,
    fail_save: Arc<AtomicBool>,
}

impl crate::units::business::catalog::modules::ports::ModuleStateStore for ToggleFailState {
    fn load(
        &self,
    ) -> Result<crate::units::business::catalog::modules::domain::state::EnabledState, String> {
        self.inner.load()
    }
    fn save(
        &self,
        state: &crate::units::business::catalog::modules::domain::state::EnabledState,
    ) -> Result<(), String> {
        if self.fail_save.load(Ordering::Acquire) {
            return Err("注入模块启停写失败".to_string());
        }
        self.inner.save(state)
    }
    fn watch_roots(&self) -> Vec<PathBuf> {
        self.inner.watch_roots()
    }
}

struct ToggleFailTrust {
    inner: Arc<dyn crate::units::business::catalog::modules::ports::ModuleTrustStore + Send + Sync>,
    fail_save: Arc<AtomicBool>,
}

impl crate::units::business::catalog::modules::ports::ModuleTrustStore for ToggleFailTrust {
    fn load(
        &self,
    ) -> Result<crate::units::business::catalog::modules::domain::trust::ModuleTrust, String> {
        self.inner.load()
    }
    fn save(
        &self,
        state: &crate::units::business::catalog::modules::domain::trust::ModuleTrust,
    ) -> Result<(), String> {
        if self.fail_save.load(Ordering::Acquire) {
            return Err("注入模块信任写失败".to_string());
        }
        self.inner.save(state)
    }
    fn watch_roots(&self) -> Vec<PathBuf> {
        self.inner.watch_roots()
    }
}

/// 目的：装配模块写失败用例（真实落盘 + 可注入失败的包装端口）。
pub(crate) fn modules_model_fail_fixture(tag: &str) -> ModulesModelFailFixture {
    let root = crate::tests::scratch(&format!("modules-model-{tag}"));
    let modules_dir = root.join("modules");
    let home_dir = root.join("data/.home");
    std::fs::create_dir_all(&modules_dir).expect("建模块源目录");
    std::fs::create_dir_all(&home_dir).expect("建登记处目录");
    let dir = modules_dir.join("ext");
    std::fs::create_dir_all(&dir).expect("建外部模块目录");
    std::fs::write(
        dir.join("module.yaml"),
        "id: ext\nversion: 0.1.0\nbrief: 外部模块\nsystem: 用法：ext\n",
    )
    .expect("写外部模块清单");
    let content: Arc<dyn crate::units::resource::content::api::Content + Send + Sync> = Arc::new(
        crate::units::resource::content::service::ContentService::new(
            &root,
            Box::new(crate::units::resource::content::detail::FsContentFs),
        ),
    );
    let source = Arc::new(
        crate::units::business::catalog::modules::detail::FsModules::new(
            modules_dir,
            crate::units::pure::tool_names::api::names(),
            crate::units::business::catalog::modules::api::reserved_names(),
            content,
        ),
    );
    let home: Arc<dyn crate::units::resource::home::api::Home> =
        Arc::new(crate::units::resource::home::service::HomeService::new(
            Box::new(crate::units::resource::home::detail::FsHome::new(home_dir)),
        ));
    let fail_state = Arc::new(AtomicBool::new(false));
    let fail_trust = Arc::new(AtomicBool::new(false));
    let state: Arc<
        dyn crate::units::business::catalog::modules::ports::ModuleStateStore + Send + Sync,
    > = Arc::new(ToggleFailState {
        inner: Arc::new(
            crate::units::business::catalog::modules::detail::YamlModuleState::new(Arc::clone(
                &home,
            )),
        ),
        fail_save: Arc::clone(&fail_state),
    });
    let trust: Arc<
        dyn crate::units::business::catalog::modules::ports::ModuleTrustStore + Send + Sync,
    > = Arc::new(ToggleFailTrust {
        inner: Arc::new(
            crate::units::business::catalog::modules::detail::YamlModuleTrust::new(Arc::clone(
                &home,
            )),
        ),
        fail_save: Arc::clone(&fail_trust),
    });
    let service = crate::units::business::catalog::modules::service::ModulesService::with_timing(
        source,
        state,
        trust,
        Arc::new(crate::units::business::catalog::modules::detail::FsConfigStore),
        test_modules_timing_fast(),
    )
    .expect("装配模块服务");
    ModulesModelFailFixture {
        root,
        fail_state,
        fail_trust,
        service: Arc::new(service),
    }
}

fn registry_model_timing(
    fast: bool,
) -> crate::units::business::catalog::registry::service::registry_model::RegistryTiming {
    use crate::units::business::catalog::registry::service::registry_model::RegistryTiming;
    if fast {
        RegistryTiming {
            stable_window: std::time::Duration::from_millis(60),
            debounce: std::time::Duration::from_millis(10),
            max_debounce: std::time::Duration::from_millis(40),
            healthy_interval: std::time::Duration::from_millis(40),
            degraded_interval: std::time::Duration::from_millis(10),
            retry_interval: std::time::Duration::from_millis(20),
        }
    } else {
        RegistryTiming {
            stable_window: std::time::Duration::from_secs(60),
            debounce: std::time::Duration::from_secs(60),
            max_debounce: std::time::Duration::from_secs(60),
            healthy_interval: std::time::Duration::from_secs(60),
            degraded_interval: std::time::Duration::from_secs(60),
            retry_interval: std::time::Duration::from_secs(60),
        }
    }
}

fn registry_model_presets() -> crate::units::pure::registry_model::api::AgentPresets {
    use crate::units::pure::registry_model::api::{AgentPreset, AgentPresets};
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

/// 目的：登记处读模型测试夹具（真实四份 yaml 落盘 + watcher + 缩短 / 放慢节拍）。
pub(crate) struct RegistryModelFixture {
    pub home: PathBuf,
    pub store:
        Arc<dyn crate::units::business::catalog::registry::ports::SettingsStore + Send + Sync>,
    pub service: Box<dyn crate::units::business::catalog::registry::api::Registry>,
}

/// 目的：在孤立 home 上装配真实 yaml 设置存储（测试外部修改与注入写失败用）。
pub(crate) fn registry_model_store(
    home: &std::path::Path,
) -> Arc<dyn crate::units::business::catalog::registry::ports::SettingsStore + Send + Sync> {
    let home_port: Arc<dyn crate::units::resource::home::api::Home> = Arc::new(
        crate::units::resource::home::service::HomeService::new(Box::new(
            crate::units::resource::home::detail::FsHome::new(home.to_path_buf()),
        )),
    );
    Arc::new(
        crate::units::business::catalog::registry::detail::yaml_settings::YamlSettingsStore::new(
            home_port,
        ),
    )
}

/// 目的：用给定存储装配登记处服务并启动 watcher。
pub(crate) fn registry_model_service(
    home: PathBuf,
    store: Arc<dyn crate::units::business::catalog::registry::ports::SettingsStore + Send + Sync>,
    fast: bool,
) -> Box<dyn crate::units::business::catalog::registry::api::Registry> {
    let mut service =
        crate::units::business::catalog::registry::service::RegistryService::with_timing(
            store,
            test_llm_demo(),
            Arc::new(crate::kernel::ports::NoopLog),
            registry_model_presets(),
            registry_model_timing(fast),
        )
        .expect("装配登记处");
    service.watch_home(home);
    Box::new(service)
}

/// 目的：装配带“探测返回支持”通道的登记处夹具（D4：清错态升版本后二次 preflight 不应误报冲突）。
pub(crate) fn registry_model_probe_fixture(tag: &str) -> RegistryModelFixture {
    let root = crate::tests::scratch(&format!("registry-model-{tag}"));
    let home = root.join("data/.home");
    let _ = std::fs::create_dir_all(&home);
    let store = registry_model_store(&home);
    let timing =
        crate::units::business::catalog::registry::service::registry_model::RegistryTiming {
            stable_window: std::time::Duration::from_millis(60),
            debounce: std::time::Duration::from_millis(500),
            max_debounce: std::time::Duration::from_secs(1),
            healthy_interval: std::time::Duration::from_millis(500),
            degraded_interval: std::time::Duration::from_millis(100),
            retry_interval: std::time::Duration::from_millis(100),
        };
    let mut service =
        crate::units::business::catalog::registry::service::RegistryService::with_timing(
            Arc::clone(&store),
            crate::tests::doubles::test_llm_probe_supported(),
            Arc::new(crate::kernel::ports::NoopLog),
            registry_model_presets(),
            timing,
        )
        .expect("装配探测登记处");
    service.watch_home(home.clone());
    RegistryModelFixture {
        home,
        store,
        service: Box::new(service),
    }
}
/// 目的：装配登记处读模型夹具。
pub(crate) fn registry_model_fixture(tag: &str, fast: bool) -> RegistryModelFixture {
    let root = crate::tests::scratch(&format!("registry-model-{tag}"));
    let home = root.join("data/.home");
    let _ = std::fs::create_dir_all(&home);
    let store = registry_model_store(&home);
    let service = registry_model_service(home.clone(), Arc::clone(&store), fast);
    RegistryModelFixture {
        home,
        store,
        service,
    }
}

fn workspace_model_timing(
    fast: bool,
) -> crate::units::business::workspace::detail::workspace_model::WorkspaceTiming {
    use crate::units::business::workspace::detail::workspace_model::WorkspaceTiming;
    if fast {
        WorkspaceTiming {
            debounce: std::time::Duration::from_millis(10),
            max_debounce: std::time::Duration::from_millis(40),
            healthy_interval: std::time::Duration::from_millis(30),
            degraded_interval: std::time::Duration::from_millis(10),
            retry_interval: std::time::Duration::from_millis(20),
        }
    } else {
        WorkspaceTiming {
            debounce: std::time::Duration::from_secs(60),
            max_debounce: std::time::Duration::from_secs(60),
            healthy_interval: std::time::Duration::from_secs(60),
            degraded_interval: std::time::Duration::from_secs(60),
            retry_interval: std::time::Duration::from_secs(60),
        }
    }
}

/// 目的：装配工作区读模型夹具（真实 FsWorkspace + WorkspaceService）。
pub(crate) fn workspace_model_service(
    tag: &str,
    fast: bool,
) -> (
    PathBuf,
    Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
) {
    let root = crate::tests::scratch(&format!("ws-model-{tag}"));
    std::fs::create_dir_all(&root).expect("建工作区根");
    let store = crate::units::business::workspace::detail::FsWorkspace::with_timing(
        root.clone(),
        workspace_model_timing(fast),
    );
    (
        root,
        Arc::new(
            crate::units::business::workspace::service::WorkspaceService::new(Arc::new(store)),
        ),
    )
}
