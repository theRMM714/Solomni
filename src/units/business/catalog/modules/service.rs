//! 目的：模块子业务的用例与端口持有者。
//! 管：共享不可变快照（清单 / 启停 / 信任 / 版本 / 错误态）、watcher 窄过滤与周期对账、启停 / 信任 / 配置写前版本校验与写后发布。
//! 不管：目录遍历与目录戳算法（detail/fs_modules.rs）；契约与校验（domain/）；信任判定（domain/trust.rs）；组合根装配。
//! 联动：端口只在这里（R12）；读侧共享同一快照版本，写失败不发布新快照。

use crate::kernel::api::watch::{Watch, WatchOptions};
use crate::units::business::catalog::modules::api::{
    ModuleSwitch, Modules, ModulesStateView, Roster, RosterView,
};
use crate::units::business::catalog::modules::domain::config::{
    ConfigDecl, declared_values, is_unset, merge_values, strip_defaults,
};
use crate::units::business::catalog::modules::domain::state::EnabledState;
use crate::units::business::catalog::modules::domain::trust::ModuleTrust;
use crate::units::business::catalog::modules::ports::{
    ConfigStore, ModuleSource, ModuleStateStore, ModuleTrustStore, SourceStamp,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 目的：模块读模型的对账节拍与状态 / 信任非法内容稳定窗口（生产默认；测试可缩短）。
#[derive(Debug, Clone)]
pub(crate) struct ModulesTiming {
    pub stable_window: Duration,
    pub debounce: Duration,
    pub max_debounce: Duration,
    pub healthy_interval: Duration,
    pub degraded_interval: Duration,
    pub retry_interval: Duration,
}

impl Default for ModulesTiming {
    fn default() -> Self {
        ModulesTiming {
            stable_window: Duration::from_secs(1),
            debounce: Duration::from_millis(200),
            max_debounce: Duration::from_millis(2000),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_secs(1),
            retry_interval: Duration::from_secs(2),
        }
    }
}

/// 目的：同一版本绑定的模块事实：原始清单、信任划分、启停、状态 / 信任与错误态；读侧一次取齐。
#[derive(Debug, Clone)]
pub(crate) struct ModulesSnapshot {
    pub version: u64,
    pub raw_roster: Roster,
    pub roster: Roster,
    pub switches: BTreeMap<String, ModuleSwitch>,
    pub state: EnabledState,
    pub trust: ModuleTrust,
    /// 目的：各声明配置模块的原始 config.json 覆盖值（同版本快照）；外部修改会推进版本并进入写前校验。
    pub configs: BTreeMap<String, BTreeMap<String, Value>>,
    pub stamp: SourceStamp,
    pub error: Option<String>,
}

struct ModelState {
    snapshot: Option<Arc<ModulesSnapshot>>,
    /// 目的：每次写发布 / 外部变化发布 / 错误态发布递增；读构建完成后据此丢弃被并发发布覆盖的旧结果。
    generation: u64,
    loading: bool,
    reconciled_epoch: u64,
    last_reconcile: Instant,
    pending_invalid: Option<(String, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WatchRole {
    Source,
    Home,
    Config,
}

/// 目的：模块子业务——持清单来源、启停落盘、信任落盘与配置落盘，按用例答话。
pub struct ModulesService {
    source: Arc<dyn ModuleSource + Send + Sync>,
    store: Arc<dyn ModuleStateStore + Send + Sync>,
    trust_store: Arc<dyn ModuleTrustStore + Send + Sync>,
    config_store: Arc<dyn ConfigStore + Send + Sync>,
    timing: ModulesTiming,
    inner: Mutex<ModelState>,
    wake: Condvar,
    hint_epoch: Arc<AtomicU64>,
    watches: Mutex<Vec<Watch>>,
    watched: Mutex<Vec<(WatchRole, PathBuf)>>,
}

impl ModulesService {
    /// 目的：组合根专用——注入四个端口、载入启停与信任并建立第一份共享快照。
    pub fn new(
        source: Arc<dyn ModuleSource + Send + Sync>,
        store: Arc<dyn ModuleStateStore + Send + Sync>,
        trust_store: Arc<dyn ModuleTrustStore + Send + Sync>,
        config_store: Arc<dyn ConfigStore + Send + Sync>,
    ) -> Result<ModulesService, String> {
        Self::build(
            source,
            store,
            trust_store,
            config_store,
            ModulesTiming::default(),
        )
    }

    /// 目的：测试可缩短稳定窗口 / 对账节拍的构造。
    #[allow(dead_code)]
    pub(crate) fn with_timing(
        source: Arc<dyn ModuleSource + Send + Sync>,
        store: Arc<dyn ModuleStateStore + Send + Sync>,
        trust_store: Arc<dyn ModuleTrustStore + Send + Sync>,
        config_store: Arc<dyn ConfigStore + Send + Sync>,
        timing: ModulesTiming,
    ) -> Result<ModulesService, String> {
        Self::build(source, store, trust_store, config_store, timing)
    }

    fn build(
        source: Arc<dyn ModuleSource + Send + Sync>,
        store: Arc<dyn ModuleStateStore + Send + Sync>,
        trust_store: Arc<dyn ModuleTrustStore + Send + Sync>,
        config_store: Arc<dyn ConfigStore + Send + Sync>,
        timing: ModulesTiming,
    ) -> Result<ModulesService, String> {
        let state = store.load()?;
        let trust = trust_store.load()?;
        let stamp = source.stamp();
        let raw_roster = source.scan();
        let configs = load_configs(&*config_store, &raw_roster)?;
        let config_roots = config_roots_of(&raw_roster);
        let snapshot = make_snapshot(raw_roster, stamp, state, trust, configs, 1);
        let service = ModulesService {
            source,
            store,
            trust_store,
            config_store,
            timing,
            inner: Mutex::new(ModelState {
                snapshot: Some(Arc::new(snapshot)),
                generation: 0,
                loading: false,
                reconciled_epoch: 0,
                last_reconcile: Instant::now(),
                pending_invalid: None,
            }),
            wake: Condvar::new(),
            hint_epoch: Arc::new(AtomicU64::new(0)),
            watches: Mutex::new(Vec::new()),
            watched: Mutex::new(Vec::new()),
        };
        let source_roots = service.source.watch_roots();
        let state_roots = service.store.watch_roots();
        let trust_roots = service.trust_store.watch_roots();
        service.register_watches(WatchRole::Source, source_roots);
        service.register_watches(WatchRole::Home, state_roots);
        service.register_watches(WatchRole::Home, trust_roots);
        service.register_watches(WatchRole::Config, config_roots);
        Ok(service)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ModelState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn interval(&self) -> Duration {
        let degraded = self
            .watches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|w| w.is_degraded());
        let base = if degraded {
            self.timing.degraded_interval
        } else {
            self.timing.healthy_interval
        };
        base.max(Duration::from_millis(1))
    }

    fn register_watches(&self, role: WatchRole, roots: Vec<PathBuf>) {
        let mut watched = self.watched.lock().unwrap_or_else(|e| e.into_inner());
        let mut watches = self.watches.lock().unwrap_or_else(|e| e.into_inner());
        for root in roots {
            if root.as_os_str().is_empty() || watched.iter().any(|(r, p)| *r == role && *p == root)
            {
                continue;
            }
            let epoch = Arc::clone(&self.hint_epoch);
            let root_for_filter = root.clone();
            let watch = Watch::start_filtered(
                root.clone(),
                WatchOptions {
                    recursive: role != WatchRole::Home,
                    debounce: self.timing.debounce,
                    max_debounce: self.timing.max_debounce,
                    healthy_interval: self.timing.healthy_interval,
                    degraded_interval: self.timing.degraded_interval,
                    retry_interval: self.timing.retry_interval,
                },
                move |path| relevant_path(role, &root_for_filter, path),
                move |_hint| {
                    epoch.fetch_add(1, Ordering::AcqRel);
                },
            );
            watches.push(watch);
            watched.push((role, root));
        }
    }

    /// 目的：单飞对账：来源目录戳 / 状态 / 信任 / 错误态变化时才发布新快照并提升版本。
    fn snapshot(&self) -> Result<Arc<ModulesSnapshot>, String> {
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
            let captured_generation = state.generation;
            drop(state);
            let built = self.load_and_build(base.as_deref());
            let mut st = self.lock();
            st.loading = false;
            if st.generation != captured_generation {
                // 构建期间写线程 / 外部变化发布已推进快照：丢弃旧构建，重试读取最新快照。
                self.wake.notify_all();
                continue;
            }
            st.reconciled_epoch = captured_epoch;
            st.last_reconcile = Instant::now();
            let mut published = false;
            let result = match built {
                Ok(next) => {
                    st.pending_invalid = None;
                    let changed = match base.as_ref() {
                        None => true,
                        Some(b) => {
                            b.stamp != next.stamp
                                || b.state != next.state
                                || b.trust != next.trust
                                || b.configs != next.configs
                                || b.error.is_some()
                        }
                    };
                    if changed {
                        let version = base.as_ref().map(|b| b.version + 1).unwrap_or(1);
                        let mut next = next;
                        next.version = version;
                        st.snapshot = Some(Arc::new(next));
                        st.generation = st.generation.wrapping_add(1);
                        published = true;
                    } else {
                        st.snapshot = Some(Arc::clone(base.as_ref().expect("已有快照")));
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
                        let mut next = (*base).clone();
                        next.version = base.version + 1;
                        next.error = Some(e);
                        st.snapshot = Some(Arc::new(next));
                        st.generation = st.generation.wrapping_add(1);
                        published = true;
                    } else {
                        st.snapshot = Some(Arc::clone(&base));
                    }
                    Ok(Arc::clone(st.snapshot.as_ref().expect("已保留快照")))
                }
            };
            let config_roots = st
                .snapshot
                .as_ref()
                .map(|s| config_roots_of(&s.raw_roster))
                .unwrap_or_default();
            self.wake.notify_all();
            drop(st);
            if published {
                // 模块新增可能带来新的私有区目录：保留旧 watch 并补挂配置目录。
                self.register_watches(WatchRole::Config, config_roots);
            }
            return result;
        }
    }

    fn load_and_build(&self, base: Option<&ModulesSnapshot>) -> Result<ModulesSnapshot, String> {
        let state = self.store.load()?;
        let trust = self.trust_store.load()?;
        let stamp = self.source.stamp();
        let raw = match base {
            Some(b) if b.stamp == stamp => b.raw_roster.clone(),
            _ => self.source.scan(),
        };
        let configs = load_configs(&*self.config_store, &raw)?;
        Ok(make_snapshot(raw, stamp, state, trust, configs, 0))
    }

    /// 目的：写动作前直接读盘并比对当前快照；非法直接拒绝，外部变化先发布新快照再报冲突；
    ///   调用方 expected_version 必须与当前快照版本一致。
    fn preflight_write(&self, expected_version: u64) -> Result<Arc<ModulesSnapshot>, String> {
        let state = match self.store.load() {
            Ok(state) => state,
            Err(e) => {
                let _ = self.snapshot();
                return Err(format!(
                    "模块启停文件非法，已拒绝写入（当前配置未被覆盖）：{e}"
                ));
            }
        };
        let trust = match self.trust_store.load() {
            Ok(trust) => trust,
            Err(e) => {
                let _ = self.snapshot();
                return Err(format!(
                    "模块信任文件非法，已拒绝写入（当前配置未被覆盖）：{e}"
                ));
            }
        };
        let stamp = self.source.stamp();
        let base = {
            let st = self.lock();
            Arc::clone(st.snapshot.as_ref().expect("模块初始快照已装载"))
        };
        let raw = if base.error.is_none() && base.stamp == stamp {
            base.raw_roster.clone()
        } else {
            self.source.scan()
        };
        let configs = match load_configs(&*self.config_store, &raw) {
            Ok(configs) => configs,
            Err(e) => {
                let _ = self.snapshot();
                return Err(format!("模块配置非法，已拒绝写入（当前配置未被覆盖）：{e}"));
            }
        };
        let changed = base.error.is_some()
            || base.stamp != stamp
            || base.state != state
            || base.trust != trust
            || base.configs != configs;
        if changed {
            let config_roots = config_roots_of(&raw);
            let next = make_snapshot(raw, stamp, state, trust, configs, 0);
            let mut st = self.lock();
            let cur = st.snapshot.as_ref().expect("模块初始快照已装载");
            let version = cur.version + 1;
            let mut next = next;
            next.version = version;
            st.snapshot = Some(Arc::new(next));
            st.generation = st.generation.wrapping_add(1);
            st.pending_invalid = None;
            st.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
            st.last_reconcile = Instant::now();
            drop(st);
            self.register_watches(WatchRole::Config, config_roots);
            return Err(
                crate::units::business::catalog::modules::api::version_conflict(format!(
                    "模块状态/清单/配置已在外部修改：已刷新到版本 {}，请刷新后重试",
                    version
                )),
            );
        }
        if base.version != expected_version {
            return Err(
                crate::units::business::catalog::modules::api::version_conflict(format!(
                    "模块版本已变化（当前 {}，调用方 {}）：请刷新后重试",
                    base.version, expected_version
                )),
            );
        }
        Ok(base)
    }

    fn commit_state(&self, next_state: EnabledState) -> Result<(), String> {
        self.store.save(&next_state)?;
        let mut st = self.lock();
        let cur = st.snapshot.as_ref().expect("模块初始快照已装载");
        let mut next = make_snapshot(
            cur.raw_roster.clone(),
            cur.stamp.clone(),
            next_state,
            cur.trust.clone(),
            cur.configs.clone(),
            0,
        );
        next.version = cur.version + 1;
        st.snapshot = Some(Arc::new(next));
        st.generation = st.generation.wrapping_add(1);
        st.pending_invalid = None;
        st.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
        st.last_reconcile = Instant::now();
        Ok(())
    }

    fn commit_trust(&self, next_trust: ModuleTrust) -> Result<(), String> {
        self.trust_store.save(&next_trust)?;
        let mut st = self.lock();
        let cur = st.snapshot.as_ref().expect("模块初始快照已装载");
        let mut next = make_snapshot(
            cur.raw_roster.clone(),
            cur.stamp.clone(),
            cur.state.clone(),
            next_trust,
            cur.configs.clone(),
            0,
        );
        next.version = cur.version + 1;
        st.snapshot = Some(Arc::new(next));
        st.generation = st.generation.wrapping_add(1);
        st.pending_invalid = None;
        st.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
        st.last_reconcile = Instant::now();
        Ok(())
    }

    fn commit_configs(&self, id: &str, values: Option<BTreeMap<String, Value>>) {
        let mut st = self.lock();
        let cur = st.snapshot.as_ref().expect("模块初始快照已装载");
        let mut configs = cur.configs.clone();
        match values {
            Some(values) => {
                configs.insert(id.to_string(), values);
            }
            None => {
                configs.remove(id);
            }
        }
        let mut next = make_snapshot(
            cur.raw_roster.clone(),
            cur.stamp.clone(),
            cur.state.clone(),
            cur.trust.clone(),
            configs,
            0,
        );
        next.version = cur.version + 1;
        st.snapshot = Some(Arc::new(next));
        st.generation = st.generation.wrapping_add(1);
        st.pending_invalid = None;
        st.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
        st.last_reconcile = Instant::now();
    }

    /// 目的：一个模块在给定启停覆盖下的有效启停：模块 = 覆盖 ?? 作者默认；各服务 = 模块停用 ⇒ false，否则覆盖 ?? 作者默认。
    fn switch_of(
        m: &crate::units::business::catalog::modules::api::Module,
        state: &EnabledState,
    ) -> ModuleSwitch {
        let toggle = state.modules.get(&m.manifest.id);
        let enabled = toggle.and_then(|t| t.enabled).unwrap_or(m.manifest.enabled);
        let services = m
            .manifest
            .services
            .iter()
            .map(|(name, decl)| {
                let on = enabled
                    && toggle
                        .and_then(|t| t.services.get(name))
                        .copied()
                        .unwrap_or(decl.enabled);
                (name.clone(), on)
            })
            .collect();
        ModuleSwitch {
            id: m.manifest.id.clone(),
            enabled,
            services,
        }
    }

    fn available<'a>(
        snapshot: &'a ModulesSnapshot,
        id: &str,
    ) -> Option<&'a crate::units::business::catalog::modules::api::Module> {
        snapshot.roster.modules.iter().find(|m| m.manifest.id == id)
    }

    /// 目的：定位模块的配置声明与私有区；没有声明/私有区不可用都如实报错。
    fn config_target_in(
        snapshot: &ModulesSnapshot,
        id: &str,
    ) -> Result<(ConfigDecl, PathBuf), String> {
        let m = Self::available(snapshot, id).ok_or_else(|| format!("清单里没有模块 {}", id))?;
        let decl = m
            .manifest
            .config
            .clone()
            .ok_or_else(|| format!("模块 {} 没有声明配置", id))?;
        let dir = m
            .private
            .clone()
            .ok_or_else(|| format!("模块 {} 的私有区不可用（data/modules/{}/userdata）", id, id))?;
        Ok((decl, dir))
    }

    fn effective_module(&self, id: &str) -> bool {
        let snapshot = self.snapshot().expect("模块初始快照已装载");
        snapshot
            .switches
            .get(id)
            .map(|s| s.enabled)
            .unwrap_or(false)
    }

    fn effective_service(&self, module: &str, name: &str) -> bool {
        let snapshot = self.snapshot().expect("模块初始快照已装载");
        snapshot
            .switches
            .get(module)
            .and_then(|s| s.services.get(name).copied())
            .unwrap_or(false)
    }
}

impl Modules for ModulesService {
    fn roster(&self) -> Roster {
        self.snapshot().expect("模块初始快照已装载").roster.clone()
    }

    fn roster_view(&self) -> RosterView {
        let snapshot = self.snapshot().expect("模块初始快照已装载");
        let switches = snapshot
            .roster
            .modules
            .iter()
            .map(|m| {
                snapshot
                    .switches
                    .get(&m.manifest.id)
                    .cloned()
                    .unwrap_or_else(|| Self::switch_of(m, &snapshot.state))
            })
            .collect();
        RosterView {
            roster: snapshot.roster.clone(),
            switches,
        }
    }

    fn module_enabled(&self, id: &str) -> bool {
        self.effective_module(id)
    }

    fn service_enabled(&self, module: &str, service: &str) -> bool {
        self.effective_service(module, service)
    }

    fn version(&self) -> u64 {
        self.snapshot().map(|s| s.version).unwrap_or(0)
    }

    fn load_error(&self) -> Option<String> {
        self.snapshot().ok().and_then(|s| s.error.clone())
    }

    fn state_view(&self) -> ModulesStateView {
        let snapshot = self.snapshot().expect("模块初始快照已装载");
        let switches = snapshot
            .roster
            .modules
            .iter()
            .map(|m| {
                snapshot
                    .switches
                    .get(&m.manifest.id)
                    .cloned()
                    .unwrap_or_else(|| Self::switch_of(m, &snapshot.state))
            })
            .collect();
        ModulesStateView {
            version: snapshot.version,
            roster: snapshot.roster.clone(),
            switches,
            error: snapshot.error.clone(),
            configs: snapshot.configs.clone(),
        }
    }

    fn config_values(&self, id: &str) -> Result<BTreeMap<String, Value>, String> {
        let snapshot = self.snapshot()?;
        if let Some(error) = &snapshot.error {
            return Err(error.clone());
        }
        let (decl, _dir) = Self::config_target_in(&snapshot, id)?;
        let raw = snapshot.configs.get(id).cloned().unwrap_or_default();
        let overrides = declared_values(&decl, &raw);
        merge_values(&decl, &overrides)
    }

    fn save_config(
        &self,
        expected_version: u64,
        id: &str,
        values: &BTreeMap<String, Value>,
    ) -> Result<(), String> {
        let snapshot = self.preflight_write(expected_version)?;
        let (decl, dir) = Self::config_target_in(&snapshot, id)?;
        let current = self.config_store.load(&dir)?.unwrap_or_default();
        let mut patch = declared_values(&decl, &current);
        for (key, value) in values {
            // 空值 = 清除这一项覆盖（不是把 "" 写进文件）：随后 merge 回落缺省 / 变成未设置。
            // 未知字段照旧留给 merge_values 报错，不能因为值为空就被静默吞掉。
            match decl.field(key) {
                Some(field) if is_unset(field, value) => {
                    patch.remove(key);
                }
                _ => {
                    patch.insert(key.clone(), value.clone());
                }
            }
        }
        let full = merge_values(&decl, &patch)?;
        let stored = strip_defaults(&decl, &full);
        self.config_store.save(&dir, &stored)?;
        self.commit_configs(id, Some(stored));
        Ok(())
    }

    fn reset_config(&self, expected_version: u64, id: &str) -> Result<(), String> {
        let snapshot = self.preflight_write(expected_version)?;
        let (_, dir) = Self::config_target_in(&snapshot, id)?;
        self.config_store.remove(&dir)?;
        self.commit_configs(id, None);
        Ok(())
    }

    fn set_module_enabled(&self, expected_version: u64, id: &str, on: bool) -> Result<(), String> {
        let snapshot = self.preflight_write(expected_version)?;
        if Self::available(&snapshot, id).is_none() {
            return Err(format!("清单里没有模块 {}", id));
        }
        let mut next = snapshot.state.clone();
        next.modules.entry(id.to_string()).or_default().enabled = Some(on);
        self.commit_state(next)
    }

    fn set_service_enabled(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
        on: bool,
    ) -> Result<(), String> {
        let snapshot = self.preflight_write(expected_version)?;
        let Some(m) = Self::available(&snapshot, module) else {
            return Err(format!("清单里没有模块 {}", module));
        };
        if !m.manifest.services.contains_key(name) {
            return Err(format!("模块 {} 没有声明服务 {}", module, name));
        }
        let mut next = snapshot.state.clone();
        next.modules
            .entry(module.to_string())
            .or_default()
            .services
            .insert(name.to_string(), on);
        self.commit_state(next)
    }

    fn trust_module(&self, expected_version: u64, id: &str) -> Result<(), String> {
        let snapshot = self.preflight_write(expected_version)?;
        if Self::available(&snapshot, id).is_some() {
            // 已可用：随包模块本来就不需要确认；已信任的第三方重复确认是幂等成功。
            return Ok(());
        }
        let Some(m) = snapshot.roster.pending.iter().find(|m| m.manifest.id == id) else {
            return Err(format!("清单里没有模块 {}", id));
        };
        let mut next = snapshot.trust.clone();
        next.trust(id, &m.manifest.version);
        self.commit_trust(next)
    }

    fn untrust_module(&self, expected_version: u64, id: &str) -> Result<(), String> {
        if crate::units::business::catalog::modules::domain::trust::is_bundled(id) {
            return Err(format!("{} 是随包模块，不能撤销信任", id));
        }
        let snapshot = self.preflight_write(expected_version)?;
        if Self::available(&snapshot, id).is_none() {
            return Err(format!("清单里没有可信的模块 {}", id));
        }
        let mut next = snapshot.trust.clone();
        next.untrust(id);
        self.commit_trust(next)
    }
}

fn make_snapshot(
    raw: Roster,
    stamp: SourceStamp,
    state: EnabledState,
    trust: ModuleTrust,
    configs: BTreeMap<String, BTreeMap<String, Value>>,
    version: u64,
) -> ModulesSnapshot {
    let raw_roster = raw.clone();
    let mut roster = raw;
    let (trusted, pending): (Vec<_>, Vec<_>) = roster
        .modules
        .drain(..)
        .partition(|m| m.bundled || trust.allows(&m.manifest.id, &m.manifest.version));
    roster.modules = trusted;
    roster.pending = pending;
    let switches = roster
        .modules
        .iter()
        .map(|m| {
            let switch = ModulesService::switch_of(m, &state);
            (switch.id.clone(), switch)
        })
        .collect();
    ModulesSnapshot {
        version,
        raw_roster,
        roster,
        switches,
        state,
        trust,
        configs,
        stamp,
        error: None,
    }
}

/// 目的：一次从各模块私有区加载声明配置的原始覆盖值；非法 JSON 直接报错（稳定窗口 / 写前校验使用）。
fn load_configs(
    store: &dyn ConfigStore,
    roster: &Roster,
) -> Result<BTreeMap<String, BTreeMap<String, Value>>, String> {
    let mut out = BTreeMap::new();
    for m in roster.modules.iter().chain(roster.pending.iter()) {
        if m.manifest.config.is_none() {
            continue;
        }
        let Some(dir) = m.private.as_ref() else {
            continue;
        };
        let values = store.load(dir)?.unwrap_or_default();
        out.insert(m.manifest.id.clone(), values);
    }
    Ok(out)
}

fn config_roots_of(roster: &Roster) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = roster
        .modules
        .iter()
        .chain(roster.pending.iter())
        .filter_map(|m| m.private.as_ref())
        .filter_map(|dir| dir.parent().and_then(|p| p.parent()))
        .map(Path::to_path_buf)
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

fn relevant_path(role: WatchRole, root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let parts: Vec<&OsStr> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    let hidden = |s: &OsStr| s.to_string_lossy().starts_with('.');
    match role {
        WatchRole::Source => match parts.as_slice() {
            [id] => !hidden(id),
            [id, file] => !hidden(id) && *file == OsStr::new("module.yaml"),
            _ => false,
        },
        WatchRole::Home => {
            parts.len() == 1
                && matches!(
                    parts[0].to_str(),
                    Some("modules.yaml" | "modules-trust.yaml")
                )
        }
        WatchRole::Config => match parts.as_slice() {
            [id, sub] => !hidden(id) && *sub == OsStr::new("userdata"),
            [id, sub, file] => {
                !hidden(id) && *sub == OsStr::new("userdata") && *file == OsStr::new("config.json")
            }
            _ => false,
        },
    }
}
