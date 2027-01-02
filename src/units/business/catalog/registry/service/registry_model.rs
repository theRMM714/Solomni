//! 目的：登记处读模型——版本化不可变共享快照 + 单飞刷新 + watcher 窄过滤 / 周期对账 + 稳定窗口错误态 + 写前权威校验与版本冲突。
//! 管：`RegistrySnapshot` / `RegistryModel` / `RegistryTiming`；四份 yaml 的合法 / 非法外部变更与 last-good 错误状态。
//! 不管：校验规则与 yaml 落盘（domain / detail 端口）；视图投影（service.rs）。
//! 联动：`RegistryService` 持有本模型；watcher 来自 `kernel::api::watch` 的 `Watch::start_filtered`。

use crate::kernel::api::watch::{Watch, WatchOptions};
use crate::kernel::ports::Log;
use crate::units::business::catalog::registry::domain::providers::Settings;
use crate::units::business::catalog::registry::ports::SettingsStore;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 目的：登记处快照——同一版本绑定一份已解析设置、错误状态；读侧一次取齐版本和全部视图。
#[derive(Debug)]
pub(super) struct RegistrySnapshot {
    pub version: u64,
    pub settings: Arc<Settings>,
    pub error: Option<String>,
}

/// 目的：登记处对账节拍与非法内容稳定窗口（生产默认；测试可缩短）。
#[derive(Debug, Clone)]
pub(crate) struct RegistryTiming {
    pub stable_window: Duration,
    pub debounce: Duration,
    pub max_debounce: Duration,
    pub healthy_interval: Duration,
    pub degraded_interval: Duration,
    pub retry_interval: Duration,
}

impl Default for RegistryTiming {
    fn default() -> Self {
        RegistryTiming {
            stable_window: Duration::from_secs(1),
            debounce: Duration::from_millis(200),
            max_debounce: Duration::from_millis(2000),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_secs(1),
            retry_interval: Duration::from_secs(2),
        }
    }
}

/// 目的：登记处快照校验器（写前 / 读盘预检共用同一份校验）。
pub(super) type SettingsValidator = Arc<dyn Fn(&Settings) -> Result<(), String> + Send + Sync>;

pub(super) struct RegistryModel {
    store: Arc<dyn SettingsStore + Send + Sync>,
    log: Arc<dyn Log + Send + Sync>,
    validate: SettingsValidator,
    timing: RegistryTiming,
    state: Mutex<ModelState>,
    wake: Condvar,
    hint_epoch: Arc<AtomicU64>,
    watch: Mutex<Option<Watch>>,
}

struct ModelState {
    snapshot: Option<Arc<RegistrySnapshot>>,
    loading: bool,
    reconciled_epoch: u64,
    last_reconcile: Instant,
    pending_invalid: Option<(String, Instant)>,
}

impl RegistryModel {
    pub(super) fn new(
        store: Arc<dyn SettingsStore + Send + Sync>,
        log: Arc<dyn Log + Send + Sync>,
        timing: RegistryTiming,
        validate: SettingsValidator,
        initial: Settings,
    ) -> RegistryModel {
        RegistryModel {
            store,
            log,
            validate,
            timing,
            state: Mutex::new(ModelState {
                snapshot: Some(Arc::new(RegistrySnapshot {
                    version: 1,
                    settings: Arc::new(initial),
                    error: None,
                })),
                loading: false,
                reconciled_epoch: 0,
                last_reconcile: Instant::now(),
                pending_invalid: None,
            }),
            wake: Condvar::new(),
            hint_epoch: Arc::new(AtomicU64::new(0)),
            watch: Mutex::new(None),
        }
    }

    /// 目的：订阅 `.home` 只关心登记处四份 yaml；其他文件事件经路径过滤不入对账。
    pub(super) fn start_watch(&mut self, home: PathBuf) {
        let epoch = Arc::clone(&self.hint_epoch);
        let watch = Watch::start_filtered(
            home,
            WatchOptions {
                recursive: false,
                debounce: self.timing.debounce,
                max_debounce: self.timing.max_debounce,
                healthy_interval: self.timing.healthy_interval,
                degraded_interval: self.timing.degraded_interval,
                retry_interval: self.timing.retry_interval,
            },
            |path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| {
                        matches!(
                            name,
                            "providers.yaml" | "models.yaml" | "settings.yaml" | "agents.yaml"
                        )
                    })
            },
            move |_hint| {
                epoch.fetch_add(1, Ordering::AcqRel);
            },
        );
        let mut slot = self.watch.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = slot.take() {
            old.cancel();
        }
        *slot = Some(watch);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ModelState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn interval(&self) -> Duration {
        let base = if self
            .watch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|w| w.is_degraded())
        {
            self.timing.degraded_interval
        } else {
            self.timing.healthy_interval
        };
        base.max(Duration::from_millis(1))
    }

    fn load_valid(&self) -> Result<Settings, String> {
        let settings = self.store.load()?;
        (self.validate)(&settings)?;
        Ok(settings)
    }

    /// 目的：取当前共享快照；变更提示 / 周期 / 稳定窗口到期时单飞刷新；非法内容稳定后发布 last-good+error。
    pub(super) fn snapshot(&self) -> Result<Arc<RegistrySnapshot>, String> {
        loop {
            let now = Instant::now();
            let epoch = self.hint_epoch.load(Ordering::Acquire);
            let interval = self.interval();
            let mut state = self.lock();
            let error = state.snapshot.as_ref().and_then(|s| s.error.clone());
            let pending_due = state.pending_invalid.as_ref().is_some_and(|(msg, first)| {
                now.duration_since(*first) >= self.timing.stable_window
                    && error.as_deref() != Some(msg.as_str())
            });
            let error_retry = error.is_some()
                && now.duration_since(state.last_reconcile)
                    >= self
                        .timing
                        .stable_window
                        .min(interval)
                        .max(Duration::from_millis(1));
            let due = match &state.snapshot {
                None => true,
                Some(_) => {
                    epoch != state.reconciled_epoch
                        || now.duration_since(state.last_reconcile) >= interval
                        || pending_due
                        || error_retry
                }
            };
            if !due {
                return Ok(Arc::clone(state.snapshot.as_ref().expect("已判有快照")));
            }
            if state.loading {
                let waited = self
                    .wake
                    .wait_timeout(state, Duration::from_millis(20))
                    .unwrap_or_else(|e| e.into_inner());
                state = waited.0;
                continue;
            }
            state.loading = true;
            let base = state.snapshot.clone();
            let captured_epoch = epoch;
            drop(state);
            let loaded = self.load_valid();
            let mut st = self.lock();
            st.loading = false;
            st.reconciled_epoch = captured_epoch;
            st.last_reconcile = Instant::now();
            let mut published_error: Option<String> = None;
            let result = match loaded {
                Ok(mut settings) => {
                    preserve_provider_keys(&mut settings, base.as_deref());
                    st.pending_invalid = None;
                    match base.as_ref() {
                        Some(b) if *b.settings == settings && b.error.is_none() => {
                            st.snapshot = Some(Arc::clone(b));
                        }
                        Some(b) => {
                            st.snapshot = Some(Arc::new(RegistrySnapshot {
                                version: b.version + 1,
                                settings: Arc::new(settings),
                                error: None,
                            }));
                        }
                        None => {
                            st.snapshot = Some(Arc::new(RegistrySnapshot {
                                version: 1,
                                settings: Arc::new(settings),
                                error: None,
                            }));
                        }
                    }
                    Ok(Arc::clone(st.snapshot.as_ref().expect("已装载快照")))
                }
                Err(e) => {
                    let Some(base) = base else {
                        self.wake.notify_all();
                        return Err(e);
                    };
                    let now = Instant::now();
                    let stable = match st.pending_invalid.as_ref() {
                        Some((msg, first)) if *msg == e => {
                            now.duration_since(*first) >= self.timing.stable_window
                        }
                        _ => {
                            st.pending_invalid = Some((e.clone(), now));
                            false
                        }
                    };
                    if stable && base.error.as_deref() != Some(e.as_str()) {
                        st.snapshot = Some(Arc::new(RegistrySnapshot {
                            version: base.version + 1,
                            settings: Arc::clone(&base.settings),
                            error: Some(e.clone()),
                        }));
                        published_error = Some(e);
                    } else {
                        st.snapshot = Some(base);
                    }
                    Ok(Arc::clone(st.snapshot.as_ref().expect("已保留快照")))
                }
            };
            self.wake.notify_all();
            drop(st);
            if let Some(e) = published_error {
                self.log.error(
                    "registry::reload",
                    &format!("登记处配置非法（已保留最后可用配置）：{}", e),
                );
            }
            return result;
        }
    }

    pub(super) fn version(&self) -> Result<u64, String> {
        Ok(self.snapshot()?.version)
    }

    pub(super) fn error(&self) -> Option<String> {
        self.snapshot().ok().and_then(|s| s.error.clone())
    }

    pub(super) fn state(&self) -> Result<(u64, Arc<RegistrySnapshot>), String> {
        let snapshot = self.snapshot()?;
        Ok((snapshot.version, snapshot))
    }

    /// 目的：写动作的权威前提——直接读盘校验；非法立即拒绝；外部合法修改先发布新快照再报冲突；
    ///   调用方 expected_version 必须与当前快照版本一致（watcher 已吸收的外部修改也不能静默覆盖）。
    pub(super) fn preflight_write(
        &mut self,
        expected_version: u64,
    ) -> Result<(Settings, u64), String> {
        let mut disk = match self.load_valid() {
            Ok(settings) => settings,
            Err(e) => {
                self.log.error(
                    "registry::write_rejected",
                    &format!("登记处写前校验失败，已拒绝写入：{}", e),
                );
                let _ = self.snapshot();
                return Err(format!(
                    "登记处配置文件非法，已拒绝写入（当前配置未被覆盖）：{}",
                    e
                ));
            }
        };
        let mut state = self.lock();
        let base = state.snapshot.as_ref().expect("登记处快照在构造时已装载");
        preserve_provider_keys(&mut disk, Some(base));
        if *base.settings != disk {
            let version = base.version + 1;
            state.snapshot = Some(Arc::new(RegistrySnapshot {
                version,
                settings: Arc::new(disk),
                error: None,
            }));
            state.pending_invalid = None;
            state.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
            state.last_reconcile = Instant::now();
            return Err(
                crate::units::business::catalog::modules::api::version_conflict(format!(
                    "登记处已在外部修改：已刷新到版本 {}，请刷新后重试",
                    version
                )),
            );
        }
        if base.version != expected_version {
            return Err(
                crate::units::business::catalog::modules::api::version_conflict(format!(
                    "登记处版本已变化（当前 {}，调用方 {}）：请刷新后重试",
                    base.version, expected_version
                )),
            );
        }
        let had_error = base.error.is_some();
        let settings = disk;
        if had_error {
            let version = base.version + 1;
            let next_version = version;
            state.snapshot = Some(Arc::new(RegistrySnapshot {
                version: next_version,
                settings: Arc::new(settings.clone()),
                error: None,
            }));
        }
        state.pending_invalid = None;
        state.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
        state.last_reconcile = Instant::now();
        let current_version = {
            let v = state
                .snapshot
                .as_ref()
                .expect("登记处快照在构造时已装载")
                .version;
            drop(state);
            v
        };
        Ok((settings, current_version))
    }

    /// 目的：落盘成功才发布新快照并提升版本；失败保留旧快照并记日志（下一次读据磁盘对账）。
    pub(super) fn commit(&mut self, next: Settings, at: &str) -> Result<(), String> {
        if let Err(e) = self.store.save(&next) {
            self.log.error(at, &format!("登记处持久化失败：{}", e));
            self.hint_epoch.fetch_add(1, Ordering::AcqRel);
            return Err(e);
        }
        let mut state = self.lock();
        let base = state.snapshot.as_ref().expect("登记处快照在构造时已装载");
        let version = base.version + 1;
        state.snapshot = Some(Arc::new(RegistrySnapshot {
            version,
            settings: Arc::new(next),
            error: None,
        }));
        state.pending_invalid = None;
        state.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
        state.last_reconcile = Instant::now();
        Ok(())
    }
}

/// 目的：providers.yaml 不落密钥——重载 / 写前读盘时按供应商 id 保留进程内已装密钥（生产加密 vault 另有权威）。
fn preserve_provider_keys(loaded: &mut Settings, previous: Option<&RegistrySnapshot>) {
    let Some(previous) = previous else {
        return;
    };
    for (id, provider) in loaded.providers.iter_mut() {
        if provider.api_key.is_empty()
            && let Some(old) = previous.settings.providers.get(id)
        {
            provider.api_key = old.api_key.clone();
        }
    }
}
