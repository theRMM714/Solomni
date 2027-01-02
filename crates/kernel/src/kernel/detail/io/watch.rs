//! 目的：文件与目录变更提示的唯一实现：跨平台原生订阅 + 静默防抖 + 周期对账节拍 + 失败/溢出降级。
//! 管：`WatchOptions` / `Watch` / `WatchHint`；原生订阅（`notify`）把事件合并成路径感知的“可能变了”提示；事件静默后才发一条提示；
//!   订阅不可用、报错或溢出（rescan）时标降级并按降级间隔持续发提示，周期重试重建订阅；取消与 Drop 停机回收。
//! 不管：变更事实的判定、读盘对账与稳定窗口（由消费它的领域所有者做）；业务缓存；文件写入（`kernel::api::fs`）。
//! 联动：对外经 `crates/kernel/src/kernel/api/watch.rs`；会话域的 `FsHistory` 读模型消费它；见 docs/architecture/io.md。

use notify::event::EventKindMask;
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 目的：变更提示的防抖、周期对账与重试配置。
#[derive(Debug, Clone)]
pub struct WatchOptions {
    /// 目的：是否递归订阅目录树。
    pub recursive: bool,
    /// 目的：事件静默多久后发出一条“可能变了”的提示。
    pub debounce: Duration,
    /// 目的：事件持续不断时最长多久也要发出一条提示。
    pub max_debounce: Duration,
    /// 目的：原生订阅健康时的周期对账提示间隔。
    pub healthy_interval: Duration,
    /// 目的：原生订阅不可用或降级时的周期对账提示间隔。
    pub degraded_interval: Duration,
    /// 目的：原生订阅失败或降级后多久重试一次订阅。
    pub retry_interval: Duration,
}

impl Default for WatchOptions {
    fn default() -> Self {
        WatchOptions {
            recursive: true,
            debounce: Duration::from_millis(200),
            max_debounce: Duration::from_millis(2000),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_secs(1),
            retry_interval: Duration::from_secs(2),
        }
    }
}

/// 目的：一次防抖合并后的变更提示；只表示“可能变了”，不是内容事实。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchHint {
    /// 目的：消费方必须全量对账（周期、后端错误、溢出/rescan、无路径事件、路径批次超限等）；为真时 paths 可忽略。
    pub full: bool,
    /// 目的：本批次包含结构事件（Create / Remove / Rename / 未知 Any·Other）；此时 paths 仍保留，消费方自行判定结构变化是否可局部化（目录/未知路径仍须全量兜底）。
    pub structural: bool,
    /// 目的：本次窗口内通过过滤并去重排序的原生事件路径，可用于局部刷新；路径缺失或无法识别时消费方仍须全量对账。
    pub paths: Vec<PathBuf>,
    /// 目的：paths 中由结构事件产生的子集；消费方据此区分目录结构变化与普通元数据/文件变化。
    pub structural_paths: Vec<PathBuf>,
}

impl WatchHint {
    /// 目的：构造要求全量对账的提示。
    pub fn full() -> WatchHint {
        WatchHint {
            full: true,
            structural: false,
            paths: Vec::new(),
            structural_paths: Vec::new(),
        }
    }
    /// 目的：构造局部路径提示；paths 为空时升级为全量信号，避免产生无信息的提示。
    pub fn paths(paths: Vec<PathBuf>) -> WatchHint {
        WatchHint::changes(paths, false)
    }
    /// 目的：构造路径提示并标记本批次是否含结构事件；paths 为空时升级为全量信号。
    pub fn changes(paths: Vec<PathBuf>, structural: bool) -> WatchHint {
        let structural_paths = if structural {
            paths.clone()
        } else {
            Vec::new()
        };
        WatchHint::changes_with_paths(paths, structural_paths)
    }
    /// 目的：构造带逐路径结构子集的提示；structural_paths 是 paths 的子集且保持排序去重。
    pub fn changes_with_paths(
        mut paths: Vec<PathBuf>,
        mut structural_paths: Vec<PathBuf>,
    ) -> WatchHint {
        paths.sort();
        paths.dedup();
        structural_paths.sort();
        structural_paths.dedup();
        structural_paths.retain(|p| paths.binary_search(p).is_ok());
        if paths.is_empty() {
            WatchHint::full()
        } else {
            WatchHint {
                full: false,
                structural: !structural_paths.is_empty(),
                paths,
                structural_paths,
            }
        }
    }
}

/// 目的：原生订阅回调交回线程的中性信号（事件或后端错误文案）。
#[derive(Debug)]
enum Signal {
    Event(Event),
    Error,
}

type Sink = Arc<dyn Fn(Signal) + Send + Sync>;

type WatchFilter = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

type WatchCallback = Arc<dyn Fn(&WatchHint) + Send + Sync>;

/// 目的：可替换的订阅后端：生产用 `notify`，用例注入内存事件源。
trait Backend: Send + 'static {
    fn arm(
        &mut self,
        root: &Path,
        options: &WatchOptions,
        sink: Sink,
    ) -> Result<Box<dyn Send>, String>;
}

struct NotifyBackend;

impl Backend for NotifyBackend {
    fn arm(
        &mut self,
        root: &Path,
        options: &WatchOptions,
        sink: Sink,
    ) -> Result<Box<dyn Send>, String> {
        let handler = move |result: notify::Result<Event>| match result {
            Ok(event) => sink(Signal::Event(event)),
            Err(_) => sink(Signal::Error),
        };
        let config = Config::default()
            .with_poll_interval(options.healthy_interval.max(Duration::from_millis(50)))
            .with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(handler, config).map_err(|e| e.to_string())?;
        let mode = if options.recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        watcher.watch(root, mode).map_err(|e| e.to_string())?;
        Ok(Box::new(watcher))
    }
}

/// 目的：一次变更订阅的句柄：记录原生订阅健康状态；`cancel` 或 Drop 停止监听线程并回收订阅。
pub struct Watch {
    stop: Arc<AtomicBool>,
    degraded: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Watch {
    /// 目的：对 `root` 启动路径感知变更提示；提示（含路径）只表示“可能变了”，不是事实。
    /// 参数：`on_hint` 收到 `WatchHint`：周期 / 错误 / 溢出 / 无路径 / 路径批次超限为 `full: true`；
    ///   其余为防抖合并去重后的候选路径，结构事件另带 `structural: true` 且仍保留路径；
    ///   回调只从监听线程调用，必须快速返回且不得阻塞或反向丢弃本句柄。
    /// 约束：即使原生订阅不可用，也会按 `degraded_interval` 持续发提示；`cancel` 或 Drop 会等待监听线程退出。
    pub fn start<F>(root: PathBuf, options: WatchOptions, on_hint: F) -> Watch
    where
        F: Fn(&WatchHint) + Send + Sync + 'static,
    {
        spawn_watch_filtered(root, options, None, Arc::new(on_hint), NotifyBackend)
    }

    /// 目的：只对 `filter` 认可的路径事件发提示（目录 / 文件精确过滤，避免工作树内普通文件变更触发全量对账）。
    /// 参数：`filter` 接收事件路径；全部路径被拒的事件不入防抖；无路径事件、周期、rescan/后端错误与路径批次超限发 `full: true`；
    ///   通过过滤的结构/普通修改路径合并去重后作为候选并带 `structural` 标志；提示仍不是事实，消费方无法明确局部化时必须全量兜底。
    pub fn start_filtered<F, P>(
        root: PathBuf,
        options: WatchOptions,
        filter: P,
        on_hint: F,
    ) -> Watch
    where
        F: Fn(&WatchHint) + Send + Sync + 'static,
        P: Fn(&Path) -> bool + Send + Sync + 'static,
    {
        spawn_watch_filtered(
            root,
            options,
            Some(Arc::new(filter)),
            Arc::new(on_hint),
            NotifyBackend,
        )
    }

    /// 目的：原生事件订阅当前是否处于降级或不可用状态（消费方据此缩短对账间隔）。
    pub fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::Acquire)
    }

    /// 目的：显式取消并等待监听线程与原生订阅回收；重复调用与随后 Drop 都安全。
    pub fn cancel(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(join) = self.join.take() {
            self.stop.store(true, Ordering::Release);
            let _ = join.join();
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn at_least_one_ms(d: Duration) -> Duration {
    d.max(Duration::from_millis(1))
}

#[cfg(test)]
fn spawn_watch<B: Backend>(
    root: PathBuf,
    options: WatchOptions,
    on_hint: WatchCallback,
    backend: B,
) -> Watch {
    spawn_watch_filtered(root, options, None, on_hint, backend)
}

const MAX_PENDING_PATHS: usize = 256;

fn is_structural(kind: &notify::EventKind) -> bool {
    matches!(
        kind,
        notify::EventKind::Create(_)
            | notify::EventKind::Remove(_)
            | notify::EventKind::Any
            | notify::EventKind::Other
            | notify::EventKind::Modify(notify::event::ModifyKind::Name(_))
    )
}

fn spawn_watch_filtered<B: Backend>(
    root: PathBuf,
    options: WatchOptions,
    filter: Option<WatchFilter>,
    on_hint: WatchCallback,
    mut backend: B,
) -> Watch {
    let debounce = at_least_one_ms(options.debounce);
    let max_debounce = at_least_one_ms(options.max_debounce).max(debounce);
    let healthy_interval = at_least_one_ms(options.healthy_interval);
    let degraded_interval = at_least_one_ms(options.degraded_interval);
    let retry_interval = at_least_one_ms(options.retry_interval);
    let stop = Arc::new(AtomicBool::new(false));
    let degraded = Arc::new(AtomicBool::new(true));
    let thread_stop = Arc::clone(&stop);
    let thread_degraded = Arc::clone(&degraded);
    let (tx, rx) = mpsc::channel::<Signal>();
    let join = thread::Builder::new()
        .name("solomni-watch".to_string())
        .spawn(move || {
            let sink: Sink = Arc::new(move |signal| {
                let _ = tx.send(signal);
            });
            let mut watcher: Option<Box<dyn Send>> = None;
            let mut degraded_now = true;
            let now = Instant::now();
            let mut next_arm = now;
            let mut next_periodic = now + degraded_interval;
            let mut debounce_deadline: Option<Instant> = None;
            let mut first_event_at: Option<Instant> = None;
            let mut pending_full = false;
            let mut pending_paths: BTreeSet<PathBuf> = BTreeSet::new();
            let mut pending_structural_paths: BTreeSet<PathBuf> = BTreeSet::new();
            loop {
                if thread_stop.load(Ordering::Acquire) {
                    break;
                }
                let now = Instant::now();
                if watcher.is_none() && now >= next_arm {
                    match backend.arm(&root, &options, Arc::clone(&sink)) {
                        Ok(handle) => {
                            watcher = Some(handle);
                            degraded_now = false;
                            thread_degraded.store(false, Ordering::Release);
                            pending_full = false;
                            pending_paths.clear();
                            pending_structural_paths.clear();
                            debounce_deadline = None;
                            first_event_at = None;
                            on_hint(&WatchHint::full());
                            next_periodic = now + healthy_interval;
                        }
                        Err(_) => {
                            watcher = None;
                            degraded_now = true;
                            thread_degraded.store(true, Ordering::Release);
                            next_arm = now + retry_interval;
                            next_periodic = now + degraded_interval;
                        }
                    }
                }
                if let Some(deadline) = debounce_deadline
                    && now >= deadline
                {
                    debounce_deadline = None;
                    first_event_at = None;
                    let full = pending_full || pending_paths.is_empty();
                    let batch: Vec<PathBuf> = pending_paths.iter().cloned().collect();
                    let structural_batch: Vec<PathBuf> =
                        pending_structural_paths.iter().cloned().collect();
                    pending_full = false;
                    pending_paths.clear();
                    pending_structural_paths.clear();
                    if full {
                        on_hint(&WatchHint::full());
                    } else {
                        on_hint(&WatchHint::changes_with_paths(batch, structural_batch));
                    }
                    let interval = if degraded_now {
                        degraded_interval
                    } else {
                        healthy_interval
                    };
                    next_periodic = now + interval;
                }
                if now >= next_periodic {
                    pending_full = false;
                    pending_paths.clear();
                    pending_structural_paths.clear();
                    debounce_deadline = None;
                    first_event_at = None;
                    on_hint(&WatchHint::full());
                    let interval = if degraded_now {
                        degraded_interval
                    } else {
                        healthy_interval
                    };
                    next_periodic = now + interval;
                }
                let mut wake = next_periodic;
                if watcher.is_none() {
                    wake = wake.min(next_arm);
                }
                if let Some(deadline) = debounce_deadline {
                    wake = wake.min(deadline);
                }
                let timeout = wake
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(100));
                match rx.recv_timeout(timeout) {
                    Ok(Signal::Event(event)) => {
                        if event.need_rescan() {
                            debounce_deadline = None;
                            first_event_at = None;
                            pending_full = false;
                            pending_paths.clear();
                            pending_structural_paths.clear();
                            watcher = None;
                            degraded_now = true;
                            thread_degraded.store(true, Ordering::Release);
                            let t = Instant::now();
                            next_arm = t + retry_interval;
                            next_periodic = t + degraded_interval;
                            on_hint(&WatchHint::full());
                            continue;
                        }
                        let accepted: Vec<PathBuf> = if event.paths.is_empty() {
                            Vec::new()
                        } else if let Some(f) = &filter {
                            event.paths.iter().filter(|p| f(p)).cloned().collect()
                        } else {
                            event.paths.clone()
                        };
                        if !event.paths.is_empty() && accepted.is_empty() {
                            continue;
                        }
                        if event.paths.is_empty() {
                            pending_full = true;
                            pending_paths.clear();
                            pending_structural_paths.clear();
                        } else if !pending_full {
                            let structural_kind = is_structural(&event.kind);
                            for path in accepted {
                                if structural_kind {
                                    pending_structural_paths.insert(path.clone());
                                }
                                pending_paths.insert(path);
                            }
                            if pending_paths.len() > MAX_PENDING_PATHS {
                                pending_paths.clear();
                                pending_structural_paths.clear();
                                pending_full = true;
                            }
                        }
                        let t = Instant::now();
                        let start = *first_event_at.get_or_insert(t);
                        let deadline = (t + debounce).min(start + max_debounce);
                        debounce_deadline = Some(deadline);
                    }
                    Ok(Signal::Error) => {
                        debounce_deadline = None;
                        first_event_at = None;
                        pending_full = false;
                        pending_paths.clear();
                        pending_structural_paths.clear();
                        watcher = None;
                        degraded_now = true;
                        thread_degraded.store(true, Ordering::Release);
                        let t = Instant::now();
                        next_arm = t + retry_interval;
                        next_periodic = t + degraded_interval;
                        on_hint(&WatchHint::full());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            drop(watcher);
        })
        .ok();
    Watch {
        stop,
        degraded,
        join,
    }
}

#[cfg(test)]
mod tests;
