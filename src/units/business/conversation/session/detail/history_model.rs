//! 目的：会话域的不可变读模型——全量按目录扫描一次同时产出有效记录与损坏条目，或按路径明确的单会话 meta / transcript 局部重载，供 list / damaged / snapshot 共享。
//! 管：`HistoryModel` 的版本化快照、并发未命中合并（singleflight）、路径感知变更提示（局部重载与全量兜底）与周期对账、坏 meta 稳定窗口、写后增量更新/失效、构建期间 hint 保留与写发布 generation 复核、可注入的只读 IO 面。
//! 不管：文件写入与路径定位（在 `fs_history.rs` 与 `HistoryStore`）；权威动作读取（`meta()` / `load()` 直接读盘）；会话领域派生（在 `session_model`）。
//! 联动：`fs_history.rs` 持有它；对外经 `HistoryStore::snapshot` / `list`（损坏条目在快照里）；变更提示来自 `kernel::api::watch`。

use crate::kernel::api::hash::content_hash;
use crate::kernel::api::watch::{Watch, WatchHint, WatchOptions};
use crate::units::business::session_model::api::{
    DamagedHistoryView, HistorySnapshot, HistoryView, SessionMeta, SessionRecord,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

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

/// 目的：历史目录读模型的最小只读 IO 面；生产接真实文件，测试可注入可计数加载。
pub(crate) trait HistoryIo: Send + Sync {
    /// 目的：读取单个会话目录的 meta.yaml 原始字节。
    fn read_meta(&self, dir: &Path) -> std::io::Result<Vec<u8>>;
    /// 目的：读取单个会话 transcript.jsonl 的有界尾部状态（done、尾指纹、长度）。
    fn transcript_status(&self, dir: &Path) -> (bool, String, u64);
}

struct FsHistoryIo;

impl HistoryIo for FsHistoryIo {
    fn read_meta(&self, dir: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(dir.join("meta.yaml"))
    }
    fn transcript_status(&self, dir: &Path) -> (bool, String, u64) {
        transcript_status(dir)
    }
}

#[cfg(test)]
pub(crate) fn fs_history_io() -> Arc<dyn HistoryIo> {
    Arc::new(FsHistoryIo)
}

const MAX_HINT_PATHS: usize = 256;

#[derive(Default)]
struct HintQueue {
    epoch: u64,
    full: bool,
    paths: BTreeSet<PathBuf>,
    structural_paths: BTreeSet<PathBuf>,
}

pub(crate) struct HistoryModel {
    dir: PathBuf,
    timing: HistoryTiming,
    io: Arc<dyn HistoryIo>,
    state: Mutex<ModelState>,
    wake: Condvar,
    hints: Arc<Mutex<HintQueue>>,
    watch: Watch,
}

struct ModelState {
    snapshot: Option<Arc<InternalSnapshot>>,
    generation: u64,
    catalog_generation: u64,
    loading: bool,
    reconciled_epoch: u64,
    /// 目的：最近一次真实全量构建成功的时间；局部构建不推进它，保证持续局部 hint 不会饿死周期全量对账。
    last_full_reconcile: Instant,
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
        Self::with_io(dir, timing, Arc::new(FsHistoryIo))
    }

    /// 目的：指定只读 IO 面构造读模型（测试注入可计数加载；生产走真实文件）。
    pub(crate) fn with_io(
        dir: PathBuf,
        timing: HistoryTiming,
        io: Arc<dyn HistoryIo>,
    ) -> HistoryModel {
        let hints = Arc::new(Mutex::new(HintQueue::default()));
        let queue = Arc::clone(&hints);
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
            move |hint: &WatchHint| {
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                q.epoch = q.epoch.wrapping_add(1);
                if hint.full || hint.paths.is_empty() {
                    q.full = true;
                    q.paths.clear();
                    q.structural_paths.clear();
                } else {
                    for path in &hint.paths {
                        q.paths.insert(path.clone());
                    }
                    for path in &hint.structural_paths {
                        q.structural_paths.insert(path.clone());
                    }
                    if q.paths.len() > MAX_HINT_PATHS {
                        q.full = true;
                        q.paths.clear();
                        q.structural_paths.clear();
                    }
                }
            },
        );
        HistoryModel {
            dir,
            timing,
            io,
            state: Mutex::new(ModelState {
                snapshot: None,
                generation: 0,
                catalog_generation: 0,
                loading: false,
                reconciled_epoch: 0,
                last_full_reconcile: Instant::now(),
            }),
            wake: Condvar::new(),
            hints,
            watch,
        }
    }

    /// 目的：测试观察提示队列当前 epoch（等待原生订阅启动/新 hint 到达）。
    #[cfg(test)]
    pub(crate) fn hint_epoch(&self) -> u64 {
        self.hints.lock().unwrap_or_else(|e| e.into_inner()).epoch
    }

    /// 目的：测试判断当前 hint epoch 是否已完成对账且没有构建在途。
    #[cfg(test)]
    pub(crate) fn hints_settled(&self) -> bool {
        let state = self.lock();
        let epoch = self.hints.lock().unwrap_or_else(|e| e.into_inner()).epoch;
        !state.loading && state.reconciled_epoch == epoch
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

    /// 目的：取当前版本的共享不可变快照；必要时合并并发未命中，只让一个线程构建。
    /// 约束：路径明确的单会话 meta/transcript 文件事件做局部重载；周期、全量信号、结构/未知路径与错误走全量构建。
    pub(crate) fn snapshot(&self) -> Result<Arc<HistorySnapshot>, String> {
        loop {
            let now = Instant::now();
            let mut state = self.lock();
            let hint_epoch = self.hints.lock().unwrap_or_else(|e| e.into_inner()).epoch;
            let snapshot_present = state.snapshot.is_some();
            let pending_due = state.snapshot.as_ref().is_some_and(|snap| {
                snap.pending
                    .values()
                    .any(|p| now.duration_since(p.first_seen) >= self.timing.stable_window)
            });
            let periodic = snapshot_present
                && now.duration_since(state.last_full_reconcile) >= self.interval();
            let dirty = hint_epoch != state.reconciled_epoch;
            let due = !snapshot_present || dirty || periodic || pending_due;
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
            let (captured_epoch, captured_full, captured_paths, captured_structural_paths) = {
                let mut q = self.hints.lock().unwrap_or_else(|e| e.into_inner());
                let epoch = q.epoch;
                let full = q.full;
                let paths = std::mem::take(&mut q.paths);
                let structural_paths = std::mem::take(&mut q.structural_paths);
                q.full = false;
                (epoch, full, paths, structural_paths)
            };
            let local = snapshot_present
                && !periodic
                && !captured_full
                && (!captured_paths.is_empty() || pending_due);
            state.loading = true;
            let mut base = state.snapshot.clone();
            let mut generation = state.generation;
            drop(state);
            loop {
                let build_now = Instant::now();
                let mut used_local = false;
                let built_result = if local {
                    match self.build_incremental(
                        base.as_deref(),
                        &captured_paths,
                        &captured_structural_paths,
                        pending_due,
                        build_now,
                    ) {
                        Some(built) => {
                            used_local = true;
                            Ok(built)
                        }
                        None => self.build(base.as_deref(), build_now),
                    }
                } else {
                    self.build(base.as_deref(), build_now)
                };
                let built = match built_result {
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
                if !used_local {
                    st.last_full_reconcile = Instant::now();
                }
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
                Some(self.io.transcript_status(dir))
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
            match parse_meta_bytes(self.io.read_meta(&dir)) {
                Ok((meta, meta_hash)) => {
                    let status = self.io.transcript_status(&dir);
                    insert_valid_record(&mut out, base, dir, meta, meta_hash, status);
                }
                Err((error, content_hash)) => apply_invalid_meta(
                    &mut out,
                    base,
                    dir,
                    error,
                    content_hash,
                    &MetaRules {
                        root: &self.dir,
                        now,
                        stable_window: self.timing.stable_window,
                    },
                ),
            }
        }
        Ok(out)
    }

    /// 目的：按明确文件路径只重载目标会话的 meta / transcript；无法安全局部化时返回 None 由调用方全量兜底。
    fn build_incremental(
        &self,
        base: Option<&InternalSnapshot>,
        paths: &BTreeSet<PathBuf>,
        structural_paths: &BTreeSet<PathBuf>,
        pending_due: bool,
        now: Instant,
    ) -> Option<Built> {
        let base = base?;
        let mut known_dirs = BTreeSet::new();
        for rec in base.records.values() {
            known_dirs.insert(rec.dir.clone());
        }
        for dir in base.damaged.keys().chain(base.pending.keys()) {
            known_dirs.insert(dir.clone());
        }
        let mut changes: BTreeMap<PathBuf, LocalChanges> = BTreeMap::new();
        for path in paths {
            let Some((dir, kind)) = classify_local_path(&self.dir, path, &known_dirs) else {
                // Windows 在会话目录内创建/改名临时文件时可能只更新目录元数据；已知目录的普通提示忽略，
                // 结构事件里的目录路径（增删/重命名）仍必须全量兜底。
                if !structural_paths.contains(path) && known_dirs.contains(path) {
                    continue;
                }
                return None;
            };
            let change = changes.entry(dir).or_default();
            match kind {
                LocalKind::Meta => change.meta = true,
                LocalKind::Transcript => change.transcript = true,
            }
        }
        if pending_due {
            for dir in base.pending.keys() {
                changes.entry(dir.clone()).or_default().meta = true;
            }
        }
        if changes.is_empty() {
            return None;
        }
        let mut out = Built {
            records: base.records.clone(),
            damaged: base.damaged.clone(),
            pending: base.pending.clone(),
            log_damaged: Vec::new(),
        };
        for (dir, change) in changes {
            if change.meta {
                match parse_meta_bytes(self.io.read_meta(&dir)) {
                    Ok((meta, meta_hash)) => {
                        let key = dir_name(&dir);
                        let prev = base.records.get(&key).filter(|r| r.dir == dir);
                        let same_meta = prev.is_some_and(|p| p.meta_hash == meta_hash);
                        if same_meta && !change.transcript {
                            let prev = prev.expect("已判存在");
                            out.records.insert(key, prev.clone());
                            out.damaged.remove(&dir);
                            out.pending.remove(&dir);
                        } else {
                            let status = if change.transcript {
                                self.io.transcript_status(&dir)
                            } else if let Some(p) = prev {
                                (p.view.done, p.tail_hash.clone(), p.tail_len)
                            } else {
                                self.io.transcript_status(&dir)
                            };
                            insert_valid_record(&mut out, Some(base), dir, meta, meta_hash, status);
                        }
                    }
                    Err((error, content_hash)) => apply_invalid_meta(
                        &mut out,
                        Some(base),
                        dir,
                        error,
                        content_hash,
                        &MetaRules {
                            root: &self.dir,
                            now,
                            stable_window: self.timing.stable_window,
                        },
                    ),
                }
            } else if change.transcript {
                let key = dir_name(&dir);
                let prev = base.records.get(&key).filter(|r| r.dir == dir)?;
                if base.pending.contains_key(&dir) || base.damaged.contains_key(&dir) {
                    out.records.insert(key, prev.clone());
                    continue;
                }
                let status = self.io.transcript_status(&dir);
                let done = resolve_done(Some(prev), &status);
                let mut rec = prev.clone();
                rec.view.done = done;
                rec.tail_hash = status.1;
                rec.tail_len = status.2;
                out.records.insert(key, rec);
            }
        }
        Some(out)
    }
}

enum LocalKind {
    Meta,
    Transcript,
}

#[derive(Default)]
struct LocalChanges {
    meta: bool,
    transcript: bool,
}

fn parse_meta_bytes(
    bytes: std::io::Result<Vec<u8>>,
) -> Result<(SessionMeta, String), (String, String)> {
    match bytes {
        Ok(bytes) => {
            let hash = content_hash(&bytes);
            match std::str::from_utf8(&bytes) {
                Ok(text) => match yaml_serde::from_str::<SessionMeta>(text) {
                    Ok(meta) => Ok((meta, hash)),
                    Err(e) => Err((e.to_string(), hash)),
                },
                Err(e) => Err((e.to_string(), hash)),
            }
        }
        Err(e) => Err((e.to_string(), String::new())),
    }
}

fn resolve_done(prev: Option<&InternalRecord>, status: &(bool, String, u64)) -> bool {
    match prev {
        Some(prev) => {
            if status.1 == prev.tail_hash {
                prev.view.done
            } else if status.0 {
                true
            } else {
                status.2 > prev.tail_len && prev.view.done
            }
        }
        None => status.0,
    }
}

fn insert_valid_record(
    out: &mut Built,
    base: Option<&InternalSnapshot>,
    dir: PathBuf,
    meta: SessionMeta,
    meta_hash: String,
    status: (bool, String, u64),
) {
    let key = dir_name(&dir);
    let prev = base
        .and_then(|b| b.records.get(&key))
        .filter(|r| r.dir == dir);
    let done = resolve_done(prev, &status);
    let (meta_arc, view) = match prev {
        Some(prev) if prev.meta_hash == meta_hash => {
            let mut view = prev.view.clone();
            view.done = done;
            (Arc::clone(&prev.meta), view)
        }
        _ => {
            let view = view_of(&meta, done);
            (Arc::new(meta), view)
        }
    };
    out.records.insert(
        key,
        InternalRecord {
            dir: dir.clone(),
            meta_hash,
            tail_hash: status.1,
            tail_len: status.2,
            meta: meta_arc,
            view,
        },
    );
    out.damaged.remove(&dir);
    out.pending.remove(&dir);
}

struct MetaRules<'a> {
    root: &'a Path,
    now: Instant,
    stable_window: Duration,
}

fn apply_invalid_meta(
    out: &mut Built,
    base: Option<&InternalSnapshot>,
    dir: PathBuf,
    error: String,
    content_hash: String,
    rules: &MetaRules,
) {
    let root = rules.root;
    let now = rules.now;
    let stable_window = rules.stable_window;
    let key = dir_name(&dir);
    if let Some(prev) = base.and_then(|b| b.damaged.get(&dir))
        && prev.view.error == error
        && prev.content_hash == content_hash
    {
        out.damaged.insert(dir.clone(), prev.clone());
        out.records.remove(&key);
        out.pending.remove(&dir);
        return;
    }
    let first_seen = match base.and_then(|b| b.pending.get(&dir)) {
        Some(p) if p.error == error && p.content_hash == content_hash => p.first_seen,
        _ => now,
    };
    if now.duration_since(first_seen) >= stable_window {
        let view = damaged_entry(root, &dir, error);
        let changed = base
            .and_then(|b| b.damaged.get(&dir))
            .map(|d| {
                d.view.error != view.error || d.view.path != view.path || d.view.name != view.name
            })
            .unwrap_or(true);
        if changed {
            out.log_damaged.push(view.clone());
        }
        out.records.remove(&key);
        out.damaged
            .insert(dir.clone(), DamagedState { view, content_hash });
        out.pending.remove(&dir);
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

/// 目的：把会话文件或其内部原子写临时文件名归到目标种类；未知命名返回 None 让调用方全量兜底。
/// 约束：`crates/fs` 的原子写临时名是 `.<目标>.solomni-<pid>-<n>.tmp`；本函数按同一形状严格识别，
///   但仍只是路径提示，随后必须重读目标内容。若外部进程也使用同形状临时名，路径上无法区分，
///   这是已记录的性能边界：仍按局部候选重读目标，不会绕过内容事实；其它未知临时名全量。
fn classify_session_file(name: &str) -> Option<LocalKind> {
    match name {
        "meta.yaml" => Some(LocalKind::Meta),
        "transcript.jsonl" => Some(LocalKind::Transcript),
        _ => {
            let rest = name.strip_prefix('.')?;
            let (target, tail) = rest.split_once(".solomni-")?;
            let kind = match target {
                "meta.yaml" => LocalKind::Meta,
                "transcript.jsonl" => LocalKind::Transcript,
                _ => return None,
            };
            let tail = tail.strip_suffix(".tmp")?;
            let (pid, seq) = tail.split_once('-')?;
            if pid.is_empty()
                || seq.is_empty()
                || !pid.bytes().all(|b| b.is_ascii_digit())
                || !seq.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            Some(kind)
        }
    }
}

fn classify_local_path(
    root: &Path,
    path: &Path,
    known_dirs: &BTreeSet<PathBuf>,
) -> Option<(PathBuf, LocalKind)> {
    let kind = classify_session_file(path.file_name()?.to_str()?)?;
    let rel = path.strip_prefix(root).ok()?;
    let mut normal = 0usize;
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => {
                if part == ".trash" {
                    return None;
                }
                normal += 1;
            }
            _ => return None,
        }
    }
    if normal < 2 {
        return None;
    }
    let dir = path.parent()?.to_path_buf();
    if !known_dirs.contains(&dir) {
        return None;
    }
    Some((dir, kind))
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
