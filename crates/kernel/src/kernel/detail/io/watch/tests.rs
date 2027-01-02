//! 目的：文件变更提示机制的契约用例：事件防抖、取消回收、不可用/溢出降级、重试恢复与真实原生订阅。
//! 管：只用内存事件源注入不可用、溢出与错误；另有一条真实临时目录写入用例。
//! 不管：消费方怎么读盘对账（在会话域）；业务缓存。
//! 联动：与 `crates/kernel/src/kernel/detail/io/watch.rs` 同模块，`#[cfg(test)] mod tests;` 指到这里。

use super::*;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

fn wait_until<F: Fn() -> bool>(timeout: Duration, cond: F) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

type SharedSink = Arc<Mutex<Option<Sink>>>;

struct FakeBackend {
    sink: SharedSink,
    attempts: Arc<AtomicUsize>,
    fail_first: usize,
}

impl FakeBackend {
    fn new(fail_first: usize) -> (FakeBackend, SharedSink, Arc<AtomicUsize>) {
        let sink: SharedSink = Arc::new(Mutex::new(None));
        let attempts = Arc::new(AtomicUsize::new(0));
        (
            FakeBackend {
                sink: Arc::clone(&sink),
                attempts: Arc::clone(&attempts),
                fail_first,
            },
            sink,
            attempts,
        )
    }
}

impl Backend for FakeBackend {
    fn arm(
        &mut self,
        _root: &Path,
        _options: &WatchOptions,
        sink: Sink,
    ) -> Result<Box<dyn Send>, String> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        if attempt < self.fail_first {
            return Err("订阅不可用".to_string());
        }
        *self.sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
        Ok(Box::new(()))
    }
}

fn sink_ready(sink: &SharedSink) -> bool {
    sink.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

fn send(sink: &SharedSink, signal: Signal) {
    if let Some(tap) = sink.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        tap(signal);
    }
}

fn hints_counter() -> Arc<AtomicUsize> {
    Arc::new(AtomicUsize::new(0))
}

fn counter_hint(counter: &Arc<AtomicUsize>) -> Arc<dyn Fn(&WatchHint) + Send + Sync> {
    let inner = Arc::clone(counter);
    Arc::new(move |_hint| {
        inner.fetch_add(1, Ordering::SeqCst);
    })
}

fn recording_hint(records: &Arc<Mutex<Vec<WatchHint>>>) -> Arc<dyn Fn(&WatchHint) + Send + Sync> {
    let inner = Arc::clone(records);
    Arc::new(move |hint| {
        inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(hint.clone());
    })
}

fn wait_hint<F: Fn(&WatchHint) -> bool>(records: &Arc<Mutex<Vec<WatchHint>>>, cond: F) -> bool {
    wait_until(Duration::from_secs(2), || {
        records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(&cond)
    })
}

#[test]
fn debounces_event_bursts_and_cancels_cleanly() {
    let options = WatchOptions {
        recursive: true,
        debounce: Duration::from_millis(25),
        max_debounce: Duration::from_millis(70),
        healthy_interval: Duration::from_secs(5),
        degraded_interval: Duration::from_millis(20),
        retry_interval: Duration::from_millis(25),
    };
    let (backend, sink, _attempts) = FakeBackend::new(0);
    let hints = hints_counter();
    let watch = spawn_watch(
        PathBuf::from("unused"),
        options,
        counter_hint(&hints),
        backend,
    );
    assert!(
        wait_until(Duration::from_secs(2), || sink_ready(&sink)),
        "订阅应建立"
    );
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 1),
        "建立订阅后提示一次对账"
    );
    assert!(!watch.is_degraded());
    hints.store(0, Ordering::SeqCst);
    for _ in 0..5 {
        send(&sink, Signal::Event(Event::new(notify::EventKind::Any)));
    }
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 1),
        "事件静默后提示"
    );
    thread::sleep(Duration::from_millis(90));
    assert_eq!(
        hints.load(Ordering::SeqCst),
        1,
        "连发事件在静默窗口内合并成一条提示"
    );
    watch.cancel();
    let after = hints.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        hints.load(Ordering::SeqCst),
        after,
        "取消后监听线程停止，不再提示"
    );
}

#[test]
fn degrades_when_unavailable_or_overflowing_and_recovers_by_rearm() {
    let options = WatchOptions {
        recursive: true,
        debounce: Duration::from_millis(15),
        max_debounce: Duration::from_millis(40),
        healthy_interval: Duration::from_secs(5),
        degraded_interval: Duration::from_millis(20),
        retry_interval: Duration::from_millis(150),
    };
    let (backend, sink, attempts) = FakeBackend::new(1);
    let hints = hints_counter();
    let watch = spawn_watch(
        PathBuf::from("unused"),
        options,
        counter_hint(&hints),
        backend,
    );
    assert!(
        wait_until(Duration::from_secs(2), || watch.is_degraded()),
        "首次订阅失败后进入降级"
    );
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 2),
        "降级期间按降级间隔持续发对账提示"
    );
    assert!(
        wait_until(Duration::from_secs(2), || sink_ready(&sink)
            && !watch.is_degraded()),
        "重试成功后恢复健康"
    );
    assert!(attempts.load(Ordering::SeqCst) >= 2, "应发生过重试");
    hints.store(0, Ordering::SeqCst);
    send(
        &sink,
        Signal::Event(Event::new(notify::EventKind::Any).set_flag(notify::event::Flag::Rescan)),
    );
    assert!(
        wait_until(Duration::from_secs(2), || watch.is_degraded()),
        "溢出/可能丢事件要立即降级"
    );
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 1),
        "溢出要立即提示"
    );
    assert!(
        wait_until(Duration::from_secs(2), || !watch.is_degraded()
            && sink_ready(&sink)),
        "溢出后重建订阅恢复健康"
    );
    hints.store(0, Ordering::SeqCst);
    send(&sink, Signal::Error);
    assert!(
        wait_until(Duration::from_secs(2), || watch.is_degraded()),
        "后端报错要降级"
    );
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 1),
        "后端报错要立即提示"
    );
    assert!(
        wait_until(Duration::from_secs(2), || !watch.is_degraded()
            && sink_ready(&sink)),
        "后端报错后重试恢复"
    );
    watch.cancel();
}

#[test]
fn filtered_watch_ignores_unrelated_paths_and_keeps_rescan_hints() {
    let options = WatchOptions {
        recursive: true,
        debounce: Duration::from_millis(15),
        max_debounce: Duration::from_millis(40),
        healthy_interval: Duration::from_secs(5),
        degraded_interval: Duration::from_millis(20),
        retry_interval: Duration::from_millis(30),
    };
    let (backend, sink, _attempts) = FakeBackend::new(0);
    let hints = hints_counter();
    let root = PathBuf::from("/tmp/solomni-filtered-watch");
    let watch = spawn_watch_filtered(
        root,
        options,
        Some(Arc::new(|p: &Path| p.ends_with("workspace.yaml"))),
        counter_hint(&hints),
        backend,
    );
    assert!(
        wait_until(Duration::from_secs(2), || sink_ready(&sink)
            && hints.load(Ordering::SeqCst) >= 1),
        "订阅建立并提示一次"
    );
    hints.store(0, Ordering::SeqCst);
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Any)
                .add_path(PathBuf::from("/tmp/solomni-filtered-watch/ws/work/a.txt")),
        ),
    );
    thread::sleep(Duration::from_millis(70));
    assert_eq!(
        hints.load(Ordering::SeqCst),
        0,
        "工作树内普通文件事件被路径过滤，不触发对账"
    );
    send(
        &sink,
        Signal::Event(Event::new(notify::EventKind::Any).add_path(PathBuf::from(
            "/tmp/solomni-filtered-watch/ws/workspace.yaml",
        ))),
    );
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 1),
        "命中过滤路径的事件仍触发提示"
    );
    hints.store(0, Ordering::SeqCst);
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Any)
                .set_flag(notify::event::Flag::Rescan)
                .add_path(PathBuf::from("/tmp/solomni-filtered-watch/ws/work/a.txt")),
        ),
    );
    assert!(
        wait_until(Duration::from_secs(2), || hints.load(Ordering::SeqCst) >= 1
            && watch.is_degraded()),
        "rescan 不因路径过滤被吞掉"
    );
    watch.cancel();
}

#[test]
fn native_watch_emits_hint_after_a_real_write() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("solomni-watch-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&root).expect("建临时监听目录");
    let hints = hints_counter();
    let watch = Watch::start(
        root.clone(),
        WatchOptions {
            recursive: true,
            debounce: Duration::from_millis(20),
            max_debounce: Duration::from_millis(100),
            healthy_interval: Duration::from_secs(30),
            degraded_interval: Duration::from_millis(200),
            retry_interval: Duration::from_millis(200),
        },
        {
            let counter = Arc::clone(&hints);
            move |_hint| {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        },
    );
    assert!(
        wait_until(Duration::from_secs(5), || !watch.is_degraded()),
        "原生订阅应建立"
    );
    let base = hints.load(Ordering::SeqCst);
    std::fs::write(root.join("a.txt"), "hi").expect("写临时文件");
    assert!(
        wait_until(Duration::from_secs(5), || hints.load(Ordering::SeqCst)
            > base),
        "真实写入应触发提示"
    );
    watch.cancel();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn coalesces_accepted_paths_and_keeps_structural_markers() {
    let options = WatchOptions {
        recursive: true,
        debounce: Duration::from_millis(20),
        max_debounce: Duration::from_millis(80),
        healthy_interval: Duration::from_secs(5),
        degraded_interval: Duration::from_millis(20),
        retry_interval: Duration::from_millis(30),
    };
    let (backend, sink, _attempts) = FakeBackend::new(0);
    let records: Arc<Mutex<Vec<WatchHint>>> = Arc::new(Mutex::new(Vec::new()));
    let root = PathBuf::from("/tmp/solomni-path-watch");
    let watch = spawn_watch_filtered(
        root.clone(),
        options.clone(),
        Some(Arc::new(|p: &Path| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n != "unrelated.txt")
        })),
        recording_hint(&records),
        backend,
    );
    assert!(
        wait_hint(&records, |h| h.full) && wait_until(Duration::from_secs(2), || sink_ready(&sink)),
        "订阅建立后先发全量提示"
    );
    records.lock().expect("锁").clear();
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Data(
                notify::event::DataChange::Any,
            )))
            .add_path(root.join("a").join("meta.yaml")),
        ),
    );
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Data(
                notify::event::DataChange::Any,
            )))
            .add_path(root.join("a").join("transcript.jsonl")),
        ),
    );
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Data(
                notify::event::DataChange::Any,
            )))
            .add_path(root.join("a").join("meta.yaml")),
        ),
    );
    assert!(
        wait_hint(&records, |h| {
            !h.full
                && !h.structural
                && h.structural_paths.is_empty()
                && h.paths
                    == vec![
                        root.join("a").join("meta.yaml"),
                        root.join("a").join("transcript.jsonl"),
                    ]
        }),
        "路径提示防抖合并、去重并稳定排序"
    );
    records.lock().expect("锁").clear();
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Create(notify::event::CreateKind::Folder))
                .add_path(root.join("new-session")),
        ),
    );
    assert!(
        wait_hint(&records, |h| {
            !h.full
                && h.structural
                && h.paths == vec![root.join("new-session")]
                && h.structural_paths == vec![root.join("new-session")]
        }),
        "结构事件保留标志与路径，由消费方判定是否可局部化"
    );
    records.lock().expect("锁").clear();
    send(
        &sink,
        Signal::Event(Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Data(notify::event::DataChange::Any),
        ))),
    );
    assert!(wait_hint(&records, |h| h.full), "无路径事件必须发全量信号");
    records.lock().expect("锁").clear();
    send(
        &sink,
        Signal::Event(
            Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Data(
                notify::event::DataChange::Any,
            )))
            .add_path(root.join("unrelated.txt")),
        ),
    );
    thread::sleep(Duration::from_millis(70));
    assert!(
        records.lock().expect("锁").is_empty(),
        "被过滤路径不进入合并提示"
    );
    records.lock().expect("锁").clear();
    send(
        &sink,
        Signal::Event(Event::new(notify::EventKind::Any).set_flag(notify::event::Flag::Rescan)),
    );
    assert!(
        wait_hint(&records, |h| h.full)
            && wait_until(Duration::from_secs(2), || watch.is_degraded()),
        "溢出 / rescan 立即发全量信号并降级"
    );
    records.lock().expect("锁").clear();
    send(&sink, Signal::Error);
    assert!(
        wait_hint(&records, |h| h.full)
            && wait_until(Duration::from_secs(2), || watch.is_degraded()),
        "后端错误立即发全量信号并降级"
    );
    watch.cancel();
    let count = records.lock().expect("锁").len();
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        records.lock().expect("锁").len(),
        count,
        "取消后不再发出提示"
    );
}

#[test]
fn periodic_ticks_emit_full_hints() {
    let options = WatchOptions {
        recursive: false,
        debounce: Duration::from_millis(5),
        max_debounce: Duration::from_millis(20),
        healthy_interval: Duration::from_millis(25),
        degraded_interval: Duration::from_millis(10),
        retry_interval: Duration::from_millis(20),
    };
    let (backend, sink, _attempts) = FakeBackend::new(0);
    let records: Arc<Mutex<Vec<WatchHint>>> = Arc::new(Mutex::new(Vec::new()));
    let watch = spawn_watch(
        PathBuf::from("/tmp/solomni-periodic-watch"),
        options,
        recording_hint(&records),
        backend,
    );
    assert!(
        wait_hint(&records, |h| h.full) && wait_until(Duration::from_secs(2), || sink_ready(&sink)),
        "建立订阅后全量提示"
    );
    records.lock().expect("锁").clear();
    assert!(
        wait_hint(&records, |h| h.full),
        "健康周期节拍也必须发全量提示"
    );
    watch.cancel();
}

#[test]
fn path_batch_overflow_falls_back_to_full_hint() {
    let options = WatchOptions {
        recursive: true,
        debounce: Duration::from_millis(40),
        max_debounce: Duration::from_millis(80),
        healthy_interval: Duration::from_secs(5),
        degraded_interval: Duration::from_millis(20),
        retry_interval: Duration::from_millis(30),
    };
    let (backend, sink, _attempts) = FakeBackend::new(0);
    let records: Arc<Mutex<Vec<WatchHint>>> = Arc::new(Mutex::new(Vec::new()));
    let root = PathBuf::from("/tmp/solomni-overflow-watch");
    let watch = spawn_watch(root.clone(), options, recording_hint(&records), backend);
    assert!(
        wait_hint(&records, |h| h.full) && wait_until(Duration::from_secs(2), || sink_ready(&sink)),
        "订阅建立后全量提示"
    );
    records.lock().expect("锁").clear();
    for i in 0..300 {
        send(
            &sink,
            Signal::Event(
                Event::new(notify::EventKind::Modify(notify::event::ModifyKind::Data(
                    notify::event::DataChange::Any,
                )))
                .add_path(root.join(format!("session-{i}")).join("meta.yaml")),
            ),
        );
    }
    assert!(
        wait_hint(&records, |h| h.full && h.paths.is_empty()),
        "待合并路径超过上限必须清空路径并升级为全量提示"
    );
    watch.cancel();
}
