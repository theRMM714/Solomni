//! 目的：常驻服务信任与 MCP 连接登记的版本化定义快照模型（对账节拍、监听、写前 preflight）。
//! 管：ResidentsTiming / ResidentsSnapshot、窄 watch + 周期对账 + 稳定窗口错误态、权威盘面 preflight 与写发布。
//! 不管：具体连接 / 信任业务写入口（在 service.rs / connection.rs）；YAML 编解码与落盘（在 detail/ 与 home）。
//! 联动：service.rs 装配与转发；connection.rs 调用 snapshot / preflight / publish；测试经 doubles 缩短节拍。

use super::*;
use crate::kernel::api::watch::{Watch, WatchOptions};

/// 目的：常驻服务定义快照的对账节拍与非法内容稳定窗口（生产默认；测试可缩短）。
#[derive(Debug, Clone)]
pub(crate) struct ResidentsTiming {
    pub stable_window: Duration,
    pub debounce: Duration,
    pub max_debounce: Duration,
    pub healthy_interval: Duration,
    pub degraded_interval: Duration,
    pub retry_interval: Duration,
}

impl Default for ResidentsTiming {
    fn default() -> Self {
        ResidentsTiming {
            stable_window: Duration::from_secs(1),
            debounce: Duration::from_millis(200),
            max_debounce: Duration::from_millis(2000),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_secs(1),
            retry_interval: Duration::from_secs(2),
        }
    }
}

/// 目的：同一版本绑定的常驻服务信任与 MCP 连接登记定义（数据 / 版本 / 错误态同快照）。
#[derive(Debug, Clone)]
pub(crate) struct ResidentsSnapshot {
    pub version: u64,
    pub trust: ServiceTrust,
    pub book: ConnectionBook,
    pub error: Option<String>,
    pub module_version: u64,
}

pub(super) struct ResidentsModelState {
    pub(super) snapshot: Option<Arc<ResidentsSnapshot>>,
    pub(super) loading: bool,
    pub(super) reconciled_epoch: u64,
    pub(super) last_reconcile: Instant,
    pub(super) pending_invalid: Option<(String, Instant)>,
}

impl ResidentsService {
    pub(super) fn lock_model(&self) -> std::sync::MutexGuard<'_, ResidentsModelState> {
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

    pub(super) fn register_watches(&self, roots: Vec<PathBuf>) {
        let mut watched = self.watched.lock().unwrap_or_else(|e| e.into_inner());
        let mut watches = self.watches.lock().unwrap_or_else(|e| e.into_inner());
        for root in roots {
            if root.as_os_str().is_empty() || watched.iter().any(|p| p == &root) {
                continue;
            }
            let epoch = Arc::clone(&self.hint_epoch);
            let root_for_filter = root.clone();
            let watch = Watch::start_filtered(
                root.clone(),
                WatchOptions {
                    recursive: false,
                    debounce: self.timing.debounce,
                    max_debounce: self.timing.max_debounce,
                    healthy_interval: self.timing.healthy_interval,
                    degraded_interval: self.timing.degraded_interval,
                    retry_interval: self.timing.retry_interval,
                },
                move |path| {
                    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    name == "services-trust.yaml"
                        || name == "mcp-connections.yaml"
                        || path == root_for_filter
                },
                move || {
                    epoch.fetch_add(1, Ordering::AcqRel);
                },
            );
            watches.push(watch);
            watched.push(root);
        }
    }

    fn load_and_build(&self) -> Result<ResidentsSnapshot, String> {
        let trust = self.trust_store.load()?;
        let book = match &self.connection_store {
            Some(store) => store.load()?,
            None => ConnectionBook::new(),
        };
        let module_version = validate_connections(&self.modules, &book)?;
        Ok(make_snapshot(trust, book, module_version, 0))
    }

    /// 目的：单飞对账：信任 / 连接登记外部合法变化升版本并发布；非法内容稳定窗口后保留 last-good 并暴露错误态。
    pub(super) fn snapshot(&self) -> Result<Arc<ResidentsSnapshot>, String> {
        loop {
            let now = Instant::now();
            let epoch = self.hint_epoch.load(Ordering::Acquire);
            let interval = self.interval();
            let module_version = self.modules.state_view().version;
            let mut state = self.lock_model();
            let error = state.snapshot.as_ref().and_then(|s| s.error.clone());
            let module_changed = state
                .snapshot
                .as_ref()
                .is_some_and(|s| s.module_version != module_version);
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
                        || module_changed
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
            let built = self.load_and_build();
            let mut st = self.lock_model();
            st.loading = false;
            st.reconciled_epoch = captured_epoch;
            st.last_reconcile = Instant::now();
            let result = match built {
                Ok(next) => {
                    st.pending_invalid = None;
                    let changed = match base.as_ref() {
                        None => true,
                        Some(b) => {
                            b.trust != next.trust || b.book != next.book || b.error.is_some()
                        }
                    };
                    if changed {
                        let version = base.as_ref().map(|b| b.version + 1).unwrap_or(1);
                        let mut next = next;
                        next.version = version;
                        st.snapshot = Some(Arc::new(next));
                    } else if let Some(b) = base.as_ref() {
                        if b.module_version != next.module_version {
                            let mut updated = (**b).clone();
                            updated.module_version = next.module_version;
                            st.snapshot = Some(Arc::new(updated));
                        } else {
                            st.snapshot = Some(Arc::clone(b));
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
                        let mut next = (*base).clone();
                        next.version = base.version + 1;
                        next.error = Some(e);
                        st.snapshot = Some(Arc::new(next));
                    } else {
                        st.snapshot = Some(Arc::clone(&base));
                    }
                    Ok(Arc::clone(st.snapshot.as_ref().expect("已保留快照")))
                }
            };
            self.wake.notify_all();
            return result;
        }
    }

    /// 目的：写前直接从权威盘面读信任 / 连接登记并校验；外部变化先发布新快照再报冲突；错误态停写。
    pub(super) fn preflight_write(
        &self,
        expected_version: u64,
    ) -> Result<Arc<ResidentsSnapshot>, String> {
        let trust = match self.trust_store.load() {
            Ok(v) => v,
            Err(e) => {
                let _ = self.snapshot();
                return Err(format!(
                    "常驻服务信任文件非法，已拒绝写入（当前配置未被覆盖）：{e}"
                ));
            }
        };
        let book = match &self.connection_store {
            Some(store) => match store.load() {
                Ok(v) => v,
                Err(e) => {
                    let _ = self.snapshot();
                    return Err(format!(
                        "MCP 连接登记文件非法，已拒绝写入（当前配置未被覆盖）：{e}"
                    ));
                }
            },
            None => ConnectionBook::new(),
        };
        let module_version = validate_connections(&self.modules, &book)?;
        let base = self.snapshot()?;
        let disk = make_snapshot(trust, book, module_version, base.version);
        if base.error.is_some() || base.trust != disk.trust || base.book != disk.book {
            let mut next = disk;
            next.version = base.version + 1;
            let mut st = self.lock_model();
            st.pending_invalid = None;
            st.snapshot = Some(Arc::new(next));
            return Err(
                crate::units::business::catalog::modules::api::version_conflict(format!(
                    "常驻服务 / MCP 连接定义已变化（当前 {}，调用方 {}）：请刷新后重试",
                    base.version + 1,
                    expected_version
                )),
            );
        }
        if expected_version != base.version {
            return Err(
                crate::units::business::catalog::modules::api::version_conflict(format!(
                    "常驻服务 / MCP 连接定义版本已变化（当前 {}，调用方 {}）：请刷新后重试",
                    base.version, expected_version
                )),
            );
        }
        Ok(Arc::clone(&base))
    }

    pub(super) fn publish_write(
        &self,
        base: &ResidentsSnapshot,
        trust: ServiceTrust,
        book: ConnectionBook,
        module_version: u64,
    ) -> Arc<ResidentsSnapshot> {
        let mut next = make_snapshot(trust, book, module_version, base.version + 1);
        next.error = None;
        let mut st = self.lock_model();
        st.snapshot = Some(Arc::new(next));
        st.pending_invalid = None;
        st.reconciled_epoch = self.hint_epoch.load(Ordering::Acquire);
        st.last_reconcile = Instant::now();
        Arc::clone(st.snapshot.as_ref().expect("已发布新快照"))
    }

    pub(super) fn current_snapshot(&self) -> Arc<ResidentsSnapshot> {
        self.snapshot().expect("常驻服务初始快照已装载")
    }
}
