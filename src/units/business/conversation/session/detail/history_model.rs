//! 目的：会话域的不可变读模型——按目录扫描一次同时产出有效记录与损坏条目，供 list / damaged / snapshot 共享。
//! 管：`HistoryModel` 的版本化快照、并发未命中合并（singleflight）、变更提示标脏与周期对账、坏 meta 稳定窗口、写后增量更新/失效。
//! 不管：文件写入与路径定位（在 `fs_history.rs` 与 `HistoryStore`）；权威动作读取（`meta()` / `load()` 直接读盘）；会话领域派生（在 `session_model`）。
//! 联动：`fs_history.rs` 持有它；对外经 `HistoryStore::snapshot` / `list`（损坏条目在快照里）；变更提示来自 `kernel::api::watch`。

use crate::kernel::api::hash::content_hash;
use crate::kernel::api::watch::{Watch, WatchOptions};
use crate::units::business::session_model::api::{
    DamagedHistoryView, HistorySnapshot, HistoryView, SessionMeta, SessionRecord,
};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 目的：恢复 done 时最多读取的转录尾部字节数（有界恢复边界）。
const TRANSCRIPT_TAIL_BYTES: u64 = 16 * 1024;

/// 目的：会话读模型的防抖、稳定窗口与周期对账配置。
#[derive(Debug, Clone)]
pub struct HistoryTiming {
    /// 目的：事件静默多久后向读模型发变更提示。
    pub debounce: Duration,
    /// 目的：事件持续不断时最长多久发一次变更提示。
    pub max_debounce: Duration,
    /// 目的：原生订阅健康时的周期对账间隔。
    pub healthy_interval: Duration,
    /// 目的：原生订阅降级时的周期对账间隔。
    pub degraded_interval: Duration,
    /// 目的：原生订阅失败后的重试间隔。
    pub retry_interval: Duration,
    /// 目的：坏 meta 连续失败多久才确认为损坏（避免半写文件瞬时误报）。
    pub stable_window: Duration,
}

impl Default for HistoryTiming {
    fn default() -> Self {
        HistoryTiming {
            debounce: Duration::from_millis(200),
            max_debounce: Duration::from_millis(2000),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_secs(1),
            retry_interval: Duration::from_secs(2),
            stable_window: Duration::from_secs(1),
        }
    }
}

/// 目的：写路径提交磁盘成功后对读模型施加的增量效果。
pub(crate) enum WriteEffect {
    /// 目的：新建或写回 meta（按目录落点更新记录，转录与 done 保持/恢复）。
    Upsert {
        dir: PathBuf,
        meta: Box<SessionMeta>,
        meta_hash: String,
    },
    /// 目的：追加转录（`ended` 发生则 done 置真）。
    Append { dir: PathBuf, ended: bool },
    /// 目的：整体替换转录（done 由完整内容决定）。
    Replace { dir: PathBuf, done: bool },
    /// 目的：删除/墓碑一个目录及其整棵子树。
    RemoveSubtree { dir: PathBuf },
}

pub(crate) struct HistoryModel {
    dir: PathBuf,
    timing: HistoryTiming,
    state: Mutex<ModelState>,
    wake: Condvar,
    hint_epoch: Arc<AtomicU64>,
    watch: Watch,
}

struct ModelState {
    snapshot: Option<Arc<InternalSnapshot>>,
    generation: u64,
    catalog_generation: u64,
    loading: bool,
    reconciled_epoch: u64,
    last_reconcile: Instant,
}

struct InternalSnapshot {
    public: Arc<HistorySnapshot>,
    records: BTreeMap<String, InternalRecord>,
    damaged: BTreeMap<PathBuf, DamagedState>,
    pending: BTreeMap<PathBuf, PendingState>,
}

#[derive(Clone)]
struct InternalRecord {
    dir: PathBuf,
    meta_hash: String,
    tail_hash: String,
    tail_len: u64,
    meta: Arc<SessionMeta>,
    view: HistoryView,
}

#[derive(Clone)]
struct DamagedState {
    view: DamagedHistoryView,
    content_hash: String,
}

#[derive(Clone)]
struct PendingState {
    error: String,
    content_hash: String,
    first_seen: Instant,
}

struct Built {
    records: BTreeMap<String, InternalRecord>,
    damaged: BTreeMap<PathBuf, DamagedState>,
    pending: BTreeMap<PathBuf, PendingState>,
    log_damaged: Vec<DamagedHistoryView>,
}

impl HistoryModel {
    /// 目的：为 `dir` 建读模型并启动变更提示订阅。
    pub(crate) fn new(dir: PathBuf, timing: HistoryTiming) -> HistoryModel {
        let hint_epoch = Arc::new(AtomicU64::new(0));
        let epoch = Arc::clone(&hint_epoch);
        let watch = Watch::start(
            dir.clone(),
            WatchOptions {
                recursive: true,
                debounce: timing.debounce,
                max_debounce: timing.max_debounce,
                healthy_interval: timing.healthy_interval,
                degraded_interval: timing.degraded_interval,
                retry_interval: timing.retry_interval,
            },
            move || {
                epoch.fetch_add(1, Ordering::AcqRel);
            },
        );
        HistoryModel {
            dir,
            timing,
            state: Mutex::new(ModelState {
                snapshot: None,
                generation: 0,
                catalog_generation: 0,
                loading: false,
                reconciled_epoch: 0,
                last_reconcile: Instant::now(),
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

    /// 目的：取当前版本的共享不可变快照；必要时合并并发未命中，只让一个线程扫描目录。
    pub(crate) fn snapshot(&self) -> Result<Arc<HistorySnapshot>, String> {
        loop {
            let now = Instant::now();
            let epoch = self.hint_epoch.load(Ordering::Acquire);
            let mut state = self.lock();
            let due = match &state.snapshot {
                None => true,
                Some(snap) => {
                    let dirty = epoch != state.reconciled_epoch;
                    let periodic = now.duration_since(state.last_reconcile) >= self.interval();
                    let pending_due = snap
                        .pending
                        .values()
                        .any(|p| now.duration_since(p.first_seen) >= self.timing.stable_window);
                    dirty || periodic || pending_due
                }
            };
            if !due {
                let public = Arc::clone(&state.snapshot.as_ref().expect("已判有快照").public);
                return Ok(public);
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
            let mut base = state.snapshot.clone();
            let mut generation = state.generation;
            let captured_epoch = epoch;
            drop(state);
            loop {
                let built = match self.build(base.as_deref(), Instant::now()) {
                    Ok(built) => built,
                    Err(e) => {
                        let mut st = self.lock();
                        st.loading = false;
                        self.wake.notify_all();
                        return Err(e);
                    }
                };
                let Built {
                    records,
                    damaged,
                    pending,
                    log_damaged,
                } = built;
                let changed = observable_changed(base.as_deref(), &records, &damaged);
                let catalog_changed = catalog_changed(base.as_deref(), &records, &damaged);
                let mut st = self.lock();
                if st.generation != generation {
                    base = st.snapshot.clone();
                    generation = st.generation;
                    drop(st);
                    continue;
                }
                if changed {
                    st.generation += 1;
                }
                if catalog_changed {
                    st.catalog_generation += 1;
                }
                let version = st.generation;
                let catalog_version = st.catalog_generation;
                let reuse_public = if changed {
                    None
                } else {
                    base.as_ref().map(|b| Arc::clone(&b.public))
                };
                let internal = InternalSnapshot::assemble(
                    records,
                    damaged,
                    pending,
                    version,
                    catalog_version,
                    reuse_public,
                );
                let public = Arc::clone(&internal.public);
                st.snapshot = Some(Arc::new(internal));
                st.last_reconcile = Instant::now();
                st.reconciled_epoch = captured_epoch;
                st.loading = false;
                self.wake.notify_all();
                drop(st);
                for entry in log_damaged {
                    eprintln!(
                        "[历史] 会话记录损坏，已跳过：{}（{}）",
                        entry.path, entry.error
                    );
                }
                return Ok(public);
            }
        }
    }

    /// 目的：在写路径磁盘提交成功后更新或失效读模型并提升版本；失败路径不得调用。
    pub(crate) fn apply(&self, effect: WriteEffect) {
        let status = match &effect {
            WriteEffect::Upsert { dir, .. } | WriteEffect::Replace { dir, .. } => {
                Some(transcript_status(dir))
            }
            _ => None,
        };
        let mut state = self.lock();
        let Some(base) = state.snapshot.clone() else {
            state.generation += 1;
            return;
        };
        let mut records = base.records.clone();
        let mut damaged = base.damaged.clone();
        let mut pending = base.pending.clone();
        let mut invalidate = false;
        match effect {
            WriteEffect::Upsert {
                dir,
                meta,
                meta_hash,
            } => {
                let status = status.as_ref().expect("Upsert 预读转录状态");
                let key = dir_name(&dir);
                let old_key = records
                    .iter()
                    .find(|(_, r)| r.dir == dir)
                    .map(|(k, _)| k.clone());
                let old = old_key.as_ref().and_then(|k| records.get(k)).cloned();
                if let Some(previous) = old_key
                    && previous != key
                {
                    records.remove(&previous);
                }
                damaged.remove(&dir);
                pending.remove(&dir);
                let (done, tail_hash, tail_len) = match old {
                    Some(prev) => {
                        let done = if status.1 == prev.tail_hash {
                            prev.view.done
                        } else if status.0 {
                            true
                        } else {
                            status.2 > prev.tail_len && prev.view.done
                        };
                        (done, status.1.clone(), status.2)
                    }
                    None => (status.0, status.1.clone(), status.2),
                };
                let view = view_of(meta.as_ref(), done);
                records.insert(
                    key,
                    InternalRecord {
                        dir,
                        meta_hash,
                        tail_hash,
                        tail_len,
                        meta: Arc::new(*meta),
                        view,
                    },
                );
            }
            WriteEffect::Append { dir, ended } => {
                match records.iter_mut().find(|(_, r)| r.dir == dir) {
                    Some((_, rec)) => {
                        if ended {
                            rec.view.done = true;
                        }
                    }
                    None => invalidate = true,
                }
            }
            WriteEffect::Replace { dir, done } => {
                let status = status.as_ref().expect("Replace 预读转录状态");
                match records.iter_mut().find(|(_, r)| r.dir == dir) {
                    Some((_, rec)) => {
                        rec.view.done = done;
                        rec.tail_hash = status.1.clone();
                        rec.tail_len = status.2;
                    }
                    None => invalidate = true,
                }
            }
            WriteEffect::RemoveSubtree { dir } => {
                records.retain(|_, r| !(r.dir == dir || r.dir.starts_with(&dir)));
                damaged.retain(|p, _| !(p == &dir || p.starts_with(&dir)));
                pending.retain(|p, _| !(p == &dir || p.starts_with(&dir)));
            }
        }
        state.generation += 1;
        if invalidate {
            state.snapshot = None;
            return;
        }
        if catalog_changed(Some(&base), &records, &damaged) {
            state.catalog_generation += 1;
        }
        let version = state.generation;
        let catalog_version = state.catalog_generation;
        let internal =
            InternalSnapshot::assemble(records, damaged, pending, version, catalog_version, None);
        state.snapshot = Some(Arc::new(internal));
    }

    fn build(&self, base: Option<&InternalSnapshot>, now: Instant) -> Result<Built, String> {
        let mut dirs = Vec::new();
        match std::fs::read_dir(&self.dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    if entry.file_name().to_str() == Some(".trash") {
                        continue;
                    }
                    let path = entry.path();
                    if path.is_dir() {
                        collect_session_dirs(&path, &mut dirs);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        let mut out = Built {
            records: BTreeMap::new(),
            damaged: BTreeMap::new(),
            pending: BTreeMap::new(),
            log_damaged: Vec::new(),
        };
        for dir in dirs {
            let key = dir_name(&dir);
            let meta_read = std::fs::read(dir.join("meta.yaml"));
            let parsed = match &meta_read {
                Ok(bytes) => {
                    let hash = content_hash(bytes);
                    match std::str::from_utf8(bytes) {
                        Ok(text) => match yaml_serde::from_str::<SessionMeta>(text) {
                            Ok(meta) => Ok((meta, hash)),
                            Err(e) => Err((e.to_string(), hash)),
                        },
                        Err(e) => Err((e.to_string(), hash)),
                    }
                }
                Err(e) => Err((e.to_string(), String::new())),
            };
            match parsed {
                Ok((meta, meta_hash)) => {
                    let status = transcript_status(&dir);
                    let prev = base
                        .and_then(|b| b.records.get(&key))
                        .filter(|r| r.dir == dir);
                    let (meta_arc, mut view, done) = match prev {
                        Some(prev) => {
                            let done = if status.1 == prev.tail_hash {
                                prev.view.done
                            } else if status.0 {
                                true
                            } else {
                                status.2 > prev.tail_len && prev.view.done
                            };
                            if prev.meta_hash == meta_hash {
                                (Arc::clone(&prev.meta), prev.view.clone(), done)
                            } else {
                                let view = view_of(&meta, done);
                                (Arc::new(meta), view, done)
                            }
                        }
                        None => {
                            let view = view_of(&meta, status.0);
                            (Arc::new(meta), view, status.0)
                        }
                    };
                    view.done = done;
                    out.records.insert(
                        key,
                        InternalRecord {
                            dir,
                            meta_hash,
                            tail_hash: status.1,
                            tail_len: status.2,
                            meta: meta_arc,
                            view,
                        },
                    );
                }
                Err((error, content_hash)) => {
                    if let Some(prev) = base.and_then(|b| b.damaged.get(&dir))
                        && prev.view.error == error
                        && prev.content_hash == content_hash
                    {
                        out.damaged.insert(dir, prev.clone());
                        continue;
                    }
                    let first_seen = match base.and_then(|b| b.pending.get(&dir)) {
                        Some(p) if p.error == error && p.content_hash == content_hash => {
                            p.first_seen
                        }
                        _ => now,
                    };
                    if now.duration_since(first_seen) >= self.timing.stable_window {
                        let view = damaged_entry(&self.dir, &dir, error);
                        let changed = base
                            .and_then(|b| b.damaged.get(&dir))
                            .map(|d| {
                                d.view.error != view.error
                                    || d.view.path != view.path
                                    || d.view.name != view.name
                            })
                            .unwrap_or(true);
                        if changed {
                            out.log_damaged.push(view.clone());
                        }
                        out.damaged.insert(dir, DamagedState { view, content_hash });
                    } else {
                        out.pending.insert(
                            dir.clone(),
                            PendingState {
                                error,
                                content_hash,
                                first_seen,
                            },
                        );
                        if let Some(prev) = base.and_then(|b| b.records.get(&key)) {
                            out.records.insert(key, prev.clone());
                        }
                        if let Some(prev) = base.and_then(|b| b.damaged.get(&dir)) {
                            out.damaged.insert(dir, prev.clone());
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

impl InternalSnapshot {
    fn assemble(
        records: BTreeMap<String, InternalRecord>,
        damaged: BTreeMap<PathBuf, DamagedState>,
        pending: BTreeMap<PathBuf, PendingState>,
        version: u64,
        catalog_version: u64,
        reuse_public: Option<Arc<HistorySnapshot>>,
    ) -> InternalSnapshot {
        let public = match reuse_public {
            Some(public) => public,
            None => {
                let mut public_records: BTreeMap<String, SessionRecord> = BTreeMap::new();
                let mut list: Vec<HistoryView> = Vec::new();
                for rec in records.values() {
                    list.push(rec.view.clone());
                    public_records.insert(
                        rec.view.name.clone(),
                        SessionRecord {
                            meta: Arc::clone(&rec.meta),
                            view: rec.view.clone(),
                        },
                    );
                }
                list.sort_by_key(|a| std::cmp::Reverse(a.ts));
                let mut damaged_list: Vec<DamagedHistoryView> =
                    damaged.values().map(|d| d.view.clone()).collect();
                damaged_list.sort_by(|a, b| a.name.cmp(&b.name));
                Arc::new(HistorySnapshot {
                    version,
                    catalog_version,
                    list,
                    damaged: damaged_list,
                    records: public_records,
                })
            }
        };
        InternalSnapshot {
            public,
            records,
            damaged,
            pending,
        }
    }
}

fn catalog_changed(
    base: Option<&InternalSnapshot>,
    records: &BTreeMap<String, InternalRecord>,
    damaged: &BTreeMap<PathBuf, DamagedState>,
) -> bool {
    let Some(base) = base else {
        return true;
    };
    if base.public.list.len() != records.len() || base.public.damaged.len() != damaged.len() {
        return true;
    }
    let mut list: Vec<&HistoryView> = records.values().map(|r| &r.view).collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.ts));
    if list
        .iter()
        .zip(&base.public.list)
        .any(|(next, old)| *next != old)
    {
        return true;
    }
    let mut broken: Vec<&DamagedHistoryView> = damaged.values().map(|d| &d.view).collect();
    broken.sort_by(|a, b| a.name.cmp(&b.name));
    broken
        .iter()
        .zip(&base.public.damaged)
        .any(|(next, old)| *next != old)
}

fn observable_changed(
    base: Option<&InternalSnapshot>,
    records: &BTreeMap<String, InternalRecord>,
    damaged: &BTreeMap<PathBuf, DamagedState>,
) -> bool {
    let Some(base) = base else {
        return false;
    };
    if base.records.len() != records.len() || base.damaged.len() != damaged.len() {
        return true;
    }
    for (key, rec) in records {
        match base.records.get(key) {
            Some(old)
                if old.dir == rec.dir
                    && old.view.done == rec.view.done
                    && Arc::ptr_eq(&old.meta, &rec.meta) => {}
            _ => return true,
        }
    }
    for (dir, state) in damaged {
        match base.damaged.get(dir) {
            Some(old)
                if old.view.name == state.view.name
                    && old.view.path == state.view.path
                    && old.view.error == state.view.error => {}
            _ => return true,
        }
    }
    false
}

fn collect_session_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    out.push(dir.to_path_buf());
    if let Ok(kids) = std::fs::read_dir(dir.join("children")) {
        for kid in kids.flatten() {
            let path = kid.path();
            if path.is_dir() {
                collect_session_dirs(&path, out);
            }
        }
    }
}

fn dir_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn view_of(meta: &SessionMeta, done: bool) -> HistoryView {
    HistoryView {
        name: meta.name.clone(),
        agent: meta
            .agents
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_default(),
        ts: meta.ts,
        done,
        sandbox: meta.sandbox.clone(),
        facts: meta.facts.clone(),
        access: meta.access.clone(),
        parent: meta.parent.clone(),
        workspace: Some(meta.workspace.id.clone()),
        workspace_missing: false,
        run: meta.run,
    }
}

fn damaged_entry(root: &Path, dir: &Path, error: String) -> DamagedHistoryView {
    let rel = dir.strip_prefix(root).unwrap_or_else(|_| Path::new(""));
    DamagedHistoryView {
        name: dir_name(dir),
        path: crate::kernel::api::path::slash(&rel.join("meta.yaml")),
        error,
    }
}

/// 目的：读取转录尾部（有界）得到 done 与尾指纹；读不到按未结束处理。
pub(crate) fn transcript_status(dir: &Path) -> (bool, String, u64) {
    let path = dir.join("transcript.jsonl");
    let Ok(mut file) = std::fs::File::open(&path) else {
        return (false, String::new(), 0);
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(TRANSCRIPT_TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return (false, String::new(), len);
    }
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return (false, String::new(), len);
    }
    let done = std::str::from_utf8(&buf)
        .map(|s| s.contains("\"type\":\"ended\""))
        .unwrap_or(false);
    (done, content_hash(&buf), len)
}

/// 目的：写路径把落盘后的内容是否含 ended 事件换算成 done。
pub(crate) fn content_ended(events: &[serde_json::Value]) -> bool {
    events
        .iter()
        .any(|e| e.get("type").and_then(|t| t.as_str()) == Some("ended"))
}
