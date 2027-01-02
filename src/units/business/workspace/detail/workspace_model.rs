//! 目的：工作区台账的版本化共享不可变快照——一次目录扫描产出 id→记录、树名目录索引、根失联与损坏记录；
//!   变更提示标脏 + 周期对账 + 读取校验，并发未命中合并；写路径成功后增量更新并提升版本。
//! 管：`WorkspaceModel` 与 `WorkspaceTiming`、记录解析、目录扫描与路径过滤。
//! 不管：树内文件清单 / 用量（按需 IO，不在快照里）；工作区用例（service）。
//! 联动：由 `FsWorkspace` 持有；变更提示来自 `kernel::api::watch`。

use crate::kernel::api::watch::{Watch, WatchOptions};
use crate::units::business::workspace::domain::entity::{WorkspaceSnapshot, WorkspaceTop};
use crate::units::business::workspace::domain::topology;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 目的：工作区读模型的对账节拍（生产默认值；测试可缩短）。
#[derive(Debug, Clone)]
pub(crate) struct WorkspaceTiming {
    pub debounce: Duration,
    pub max_debounce: Duration,
    pub healthy_interval: Duration,
    pub degraded_interval: Duration,
    pub retry_interval: Duration,
}

impl Default for WorkspaceTiming {
    fn default() -> Self {
        WorkspaceTiming {
            debounce: Duration::from_millis(200),
            max_debounce: Duration::from_millis(2000),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_secs(1),
            retry_interval: Duration::from_secs(2),
        }
    }
}

pub(crate) struct WorkspaceModel {
    roots: PathBuf,
    timing: WorkspaceTiming,
    state: Mutex<ModelState>,
    wake: Condvar,
    hint_epoch: Arc<AtomicU64>,
    watch: Watch,
}

struct ModelState {
    snapshot: Option<Arc<WorkspaceSnapshot>>,
    loading: bool,
    reconciled_epoch: u64,
    last_reconcile: Instant,
    generation: u64,
}

impl WorkspaceModel {
    pub(crate) fn new(roots: PathBuf, timing: WorkspaceTiming) -> WorkspaceModel {
        let hint_epoch = Arc::new(AtomicU64::new(0));
        let epoch = Arc::clone(&hint_epoch);
        let filter_root = roots.clone();
        let watch = Watch::start_filtered(
            roots.clone(),
            WatchOptions {
                recursive: true,
                debounce: timing.debounce,
                max_debounce: timing.max_debounce,
                healthy_interval: timing.healthy_interval,
                degraded_interval: timing.degraded_interval,
                retry_interval: timing.retry_interval,
            },
            move |path| relevant_event(&filter_root, path),
            move |_hint| {
                epoch.fetch_add(1, Ordering::AcqRel);
            },
        );
        WorkspaceModel {
            roots,
            timing,
            state: Mutex::new(ModelState {
                snapshot: None,
                loading: false,
                reconciled_epoch: 0,
                last_reconcile: Instant::now(),
                generation: 0,
            }),
            wake: Condvar::new(),
            hint_epoch,
            watch,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ModelState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn interval(&self) -> Duration {
        let base = if self.watch.is_degraded() {
            self.timing.degraded_interval
        } else {
            self.timing.healthy_interval
        };
        base.max(Duration::from_millis(1))
    }

    /// 目的：取当前版本的共享快照；必要时只让一个线程扫描磁盘，其余等待同一版本。
    pub(crate) fn snapshot(&self) -> Result<Arc<WorkspaceSnapshot>, String> {
        loop {
            let now = Instant::now();
            let epoch = self.hint_epoch.load(Ordering::Acquire);
            let mut state = self.lock();
            let roots_changed = state.snapshot.as_deref().is_some_and(|snapshot| {
                snapshot.records.values().any(|top| {
                    snapshot.root_missing.get(&top.id).copied().unwrap_or(false)
                        != root_missing(top)
                })
            });
            let due = match &state.snapshot {
                None => true,
                Some(_) => {
                    roots_changed
                        || epoch != state.reconciled_epoch
                        || now.duration_since(state.last_reconcile) >= self.interval()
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
            let built = build_snapshot(&self.roots);
            let mut st = self.lock();
            // 构建期间内部写（apply_upsert/remove/tree）已推进版本：丢弃这次旧底稿并重试，绝不回退版本。
            if st.generation != captured_generation {
                st.loading = false;
                self.wake.notify_all();
                continue;
            }
            st.loading = false;
            st.reconciled_epoch = captured_epoch;
            st.last_reconcile = Instant::now();
            let result = match built {
                Ok(next) => {
                    let mut next = next;
                    // 先前有效的记录损坏时保留 last-good 展示，error 同时如实报告；从未有效的损坏记录不冒充有效。
                    if let Some(previous) = base.as_deref() {
                        for id in next.damaged.keys() {
                            if let Some(top) = previous.records.get(id) {
                                next.records.insert(id.clone(), top.clone());
                                if let Some(trees) = previous.trees.get(id) {
                                    next.trees.insert(id.clone(), trees.clone());
                                }
                                if let Some(missing) = previous.root_missing.get(id) {
                                    next.root_missing.insert(id.clone(), *missing);
                                }
                            }
                        }
                    }
                    let changed = match base.as_deref() {
                        Some(previous) => {
                            next.version = previous.version;
                            next != *previous
                        }
                        None => true,
                    };
                    if changed {
                        let version = base.as_ref().map(|b| b.version + 1).unwrap_or(1);
                        next.version = version;
                        st.snapshot = Some(Arc::new(next));
                    }
                    Ok(Arc::clone(st.snapshot.as_ref().expect("已装载快照")))
                }
                Err(e) => {
                    let Some(base) = base else {
                        self.wake.notify_all();
                        return Err(e);
                    };
                    if base.error.as_deref() != Some(e.as_str()) {
                        let mut next = (*base).clone();
                        next.version = base.version + 1;
                        next.error = Some(e);
                        st.snapshot = Some(Arc::new(next));
                    } else {
                        st.snapshot = Some(base);
                    }
                    Ok(Arc::clone(st.snapshot.as_ref().expect("已保留快照")))
                }
            };
            self.wake.notify_all();
            return result;
        }
    }

    /// 目的：写路径提交成功后增量更新 / 失效快照并提升版本；失败路径不会调用这里。
    pub(crate) fn apply_upsert(&self, top: &WorkspaceTop) {
        self.mutate(|snapshot| {
            snapshot.damaged.remove(&top.id);
            snapshot.records.insert(top.id.clone(), top.clone());
            let missing = root_missing(top);
            snapshot.root_missing.insert(top.id.clone(), missing);
            snapshot.trees.entry(top.id.clone()).or_default();
        });
    }

    pub(crate) fn apply_remove(&self, id: &str) {
        self.mutate(|snapshot| {
            snapshot.records.remove(id);
            snapshot.trees.remove(id);
            snapshot.root_missing.remove(id);
            snapshot.damaged.remove(id);
        });
    }

    pub(crate) fn apply_tree(&self, id: &str, tree: &str, present: bool) {
        self.mutate(|snapshot| {
            let list = snapshot.trees.entry(id.to_string()).or_default();
            if present {
                if !list.iter().any(|t| t == tree) {
                    list.push(tree.to_string());
                    list.sort();
                }
            } else {
                list.retain(|t| t != tree);
            }
        });
    }

    fn mutate(&self, change: impl FnOnce(&mut WorkspaceSnapshot)) {
        let mut state = self.lock();
        let Some(base) = state.snapshot.clone() else {
            return;
        };
        let mut next = (*base).clone();
        change(&mut next);
        if next != *base {
            next.version = base.version + 1;
            state.snapshot = Some(Arc::new(next));
            state.generation = state.generation.wrapping_add(1);
        }
    }
}

/// 目的：事件路径是否落在工作区记录 / 树名目录索引：深于树的普通文件事件一律忽略。
fn relevant_event(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let parts: Vec<&std::ffi::OsStr> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [id] => !id.to_string_lossy().starts_with('.'),
        [id, second] => {
            !id.to_string_lossy().starts_with('.')
                && (*second == std::ffi::OsStr::new("workspace.yaml")
                    || *second == std::ffi::OsStr::new("trees"))
        }
        [id, second, _] => {
            !id.to_string_lossy().starts_with('.') && *second == std::ffi::OsStr::new("trees")
        }
        _ => false,
    }
}

fn root_missing(top: &WorkspaceTop) -> bool {
    let Some(root) = top.root.as_ref() else {
        return false;
    };
    let native = crate::kernel::api::path::native(root);
    !std::fs::metadata(&native)
        .map(|m| m.is_dir())
        .unwrap_or(false)
}

/// 目的：按既有落盘规则读并校验一条工作区记录（read 与快照共用同一解析判据）。
pub(crate) fn read_record(dir: &Path, workspace: &str) -> Result<WorkspaceTop, String> {
    let path = topology::meta_file(dir);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("没有这个工作区：{}", workspace)
        } else {
            format!("读工作区记录失败（{}）：{}", path.display(), e)
        }
    })?;
    let top: WorkspaceTop = yaml_serde::from_str(&text)
        .map_err(|e| format!("工作区记录格式不对（{}）：{}", path.display(), e))?;
    if let Some(root) = &top.root
        && !root.is_absolute()
    {
        return Err(format!("工作区根不是绝对路径：{}", root.display()));
    }
    if top.id != workspace {
        return Err(format!(
            "工作区记录与目录名不一致（{} 里写的是 {}）",
            workspace, top.id
        ));
    }
    Ok(top)
}

fn tree_names(dir: &Path) -> Vec<String> {
    let trees = topology::trees(dir);
    let Ok(entries) = std::fs::read_dir(&trees) else {
        return Vec::new();
    };
    let mut list: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    list.sort();
    list
}

fn build_snapshot(roots: &Path) -> Result<WorkspaceSnapshot, String> {
    let entries = match std::fs::read_dir(roots) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(WorkspaceSnapshot::default());
        }
        Err(e) => {
            return Err(format!("清点工作区失败（{}）：{}", roots.display(), e));
        }
    };
    let mut snapshot = WorkspaceSnapshot::default();
    let mut ids: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !topology::meta_file(&entry.path()).is_file() {
            continue;
        }
        ids.push(id);
    }
    ids.sort();
    for id in ids {
        let dir = roots.join(&id);
        match read_record(&dir, &id) {
            Ok(top) => {
                snapshot.root_missing.insert(id.clone(), root_missing(&top));
                snapshot.trees.insert(id.clone(), tree_names(&dir));
                snapshot.records.insert(id, top);
            }
            Err(error) => {
                snapshot.damaged.insert(id, error);
            }
        }
    }
    Ok(snapshot)
}
