//! 目的：上下文单元的过期读取与约定文档判定（与版本库无关，只看当前工作树内容）。
//! 管：同版本 / 行移位 / 内容改动 / 文件消失 / 共享与私有工作树分离 / 文档 diff 与截断。
//! 不管：工具门禁与提交（另有专门用例）。
//! 联动：`context::api` 与 `context::ports`。

use crate::tests::prelude::*;
use crate::units::business::context::api::{ContextRoots, DocState, ReadVerdict, window_digest};
use crate::units::business::context::ports::{ContentReader, FileContent};
use crate::units::business::workbench::api::{Need, ReadFact, VersionRef};
use std::path::Path;

struct MapReader {
    files: Mutex<BTreeMap<String, String>>,
}

impl MapReader {
    fn put(&self, root: &str, rel: &str, text: &str) {
        self.files
            .lock()
            .expect("锁")
            .insert(format!("{root}/{rel}"), text.to_string());
    }

    fn remove(&self, root: &str, rel: &str) {
        self.files
            .lock()
            .expect("锁")
            .remove(&format!("{root}/{rel}"));
    }
}

impl ContentReader for MapReader {
    fn read(&self, root: &Path, rel: &str, cap: u64) -> Result<Option<FileContent>, String> {
        let key = format!("{}/{rel}", root.to_string_lossy());
        let Some(text) = self.files.lock().expect("锁").get(&key).cloned() else {
            return Ok(None);
        };
        let want = usize::try_from(cap).unwrap_or(usize::MAX);
        let truncated = text.len() > want;
        let body = if truncated {
            let mut end = want;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text[..end].to_string()
        } else {
            text.clone()
        };
        Ok(Some(FileContent {
            hash: crate::kernel::api::hash::content_hash(text.as_bytes()),
            size: text.len() as u64,
            text: Some(body),
            truncated,
        }))
    }
}

fn roots() -> ContextRoots {
    ContextRoots {
        shared: PathBuf::from("shared"),
        private: PathBuf::from("private"),
        private_id: "a".to_string(),
    }
}

fn read(worktree: &str, from: u64, to: u64, text: &str, digest: &str) -> ReadFact {
    ReadFact {
        worktree: worktree.to_string(),
        path: "note.md".to_string(),
        from,
        to,
        blob: crate::kernel::api::hash::content_hash(text.as_bytes()),
        window_digest: digest.to_string(),
    }
}

fn window(lines: &[&str]) -> String {
    window_digest(lines)
}

/// 目的：同一版本、仅行号移位、读过内容被改、文件消失四态。
#[test]
pub(crate) fn stale_reads_separate_same_shifted_changed_and_missing() {
    let reader = Arc::new(MapReader {
        files: Mutex::new(BTreeMap::new()),
    });
    let old = "a\nb\nc\n";
    reader.put("shared", "note.md", old);
    let service = test_context_with_reader(Arc::clone(&reader) as Arc<dyn ContentReader>);
    let view = service.view(roots());
    let facts = vec![
        read("", 1, 2, old, &window(&["a", "b"])),
        read("", 3, 3, old, &window(&["c"])),
    ];
    assert_eq!(
        view.stale_reads(&facts),
        vec![ReadVerdict::SameVersion, ReadVerdict::SameVersion]
    );

    // 行号移位但读过的内容还在：Shifted；改掉的窗口：Changed。
    reader.put("shared", "note.md", "zero\na\nb\nC\n");
    assert_eq!(
        view.stale_reads(&facts),
        vec![ReadVerdict::Shifted, ReadVerdict::Changed]
    );

    // 文件不在：读过的东西不在了。
    reader.remove("shared", "note.md");
    assert_eq!(
        view.stale_reads(&facts),
        vec![ReadVerdict::Changed, ReadVerdict::Changed]
    );
}

/// 目的：共享工作树的读与私有工作树的读各看自己的根，互不影响。
#[test]
pub(crate) fn stale_reads_use_the_readers_own_worktree() {
    let reader = Arc::new(MapReader {
        files: Mutex::new(BTreeMap::new()),
    });
    reader.put("shared", "note.md", "a\nb\n");
    reader.put("private", "note.md", "a\nb\n");
    let service = test_context_with_reader(Arc::clone(&reader) as Arc<dyn ContentReader>);
    let view = service.view(roots());
    let shared = read("", 1, 2, "a\nb\n", &window(&["a", "b"]));
    let private = read("a", 1, 2, "a\nb\n", &window(&["a", "b"]));
    reader.put("private", "note.md", "a\nB\n");
    assert_eq!(
        view.stale_reads(&[shared, private]),
        vec![ReadVerdict::SameVersion, ReadVerdict::Changed],
        "私有工作树变了不影响共享工作树上的读"
    );
}

/// 目的：约定文档判定给指纹与正文；完整时给 diff，截断时不给 diff；文件消失 = Gone。
#[test]
pub(crate) fn doc_state_reports_change_diff_truncation_and_gone() {
    let reader = Arc::new(MapReader {
        files: Mutex::new(BTreeMap::new()),
    });
    let old = "规矩一\n规矩三\n";
    reader.put("shared", "CLAUDE.md", old);
    let service = test_context_with_reader(Arc::clone(&reader) as Arc<dyn ContentReader>);
    let view = service.view(roots());
    let known = crate::kernel::api::hash::content_hash(old.as_bytes());
    assert_eq!(
        view.doc_state("CLAUDE.md", &known, Some(old), 64),
        Some(DocState::Same)
    );
    let now = "规矩一\n规矩二\n规矩三\n";
    reader.put("shared", "CLAUDE.md", now);
    let Some(DocState::Changed {
        text,
        complete,
        diff,
        ..
    }) = view.doc_state("CLAUDE.md", &known, Some(old), 64)
    else {
        panic!("应判为变化");
    };
    assert!(complete);
    assert_eq!(text.as_deref(), Some(now));
    assert!(diff.as_deref().is_some_and(|d| d.contains("规矩二")));

    let Some(DocState::Changed { complete, diff, .. }) =
        view.doc_state("CLAUDE.md", &known, Some(old), 8)
    else {
        panic!("应判为变化");
    };
    assert!(!complete, "超上限时正文只是开头");
    assert!(diff.is_none(), "长度不齐时不给 diff");

    reader.remove("shared", "CLAUDE.md");
    assert_eq!(
        view.doc_state("CLAUDE.md", &known, Some(old), 64),
        Some(DocState::Gone)
    );
}

/// 目的：门禁拒绝留一条不含正文的 warn 审计；错误码与路径可见。
#[test]
pub(crate) fn gate_refusal_is_audited_without_file_content() {
    let log = Arc::new(crate::tests::doubles::RecordingLog::new());
    let gate = test_gate_with_log(
        &[],
        Arc::clone(&log) as Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    );
    let current = VersionRef {
        hash: "当前版本".to_string(),
        size: None,
    };
    let fault = gate
        .check("secret.txt", "", Need::Observed, Some(&current))
        .expect_err("没观察过应拒绝");
    assert_eq!(fault.code(), "FS_NOT_OBSERVED");
    assert!(log.has("写入门禁拒绝"));
    assert!(log.has("secret.txt"));
    assert!(log.has("FS_NOT_OBSERVED"));
    assert!(
        !log.has("当前版本"),
        "审计只记错误码与路径，不记文件内容或版本正文"
    );
}

/// 目的：line-window 的边界（同一行、整份长度、from=0、倒置）各走对；私有树同版本读也要判 SameVersion。
#[test]
pub(crate) fn stale_reads_cover_window_boundaries_and_private_same_version() {
    let reader = Arc::new(MapReader {
        files: Mutex::new(BTreeMap::new()),
    });
    reader.put("shared", "note.md", "a\nb\nc\n");
    reader.put("private", "note.md", "a\nb\nc\n");
    let service = test_context_with_reader(Arc::clone(&reader) as Arc<dyn ContentReader>);
    let view = service.view(roots());

    let private = read("a", 1, 2, "a\nb\nc\n", &window(&["a", "b"]));
    assert_eq!(
        view.stale_reads(&[private]),
        vec![ReadVerdict::SameVersion],
        "私有树的读事实要对照 private 根，不是被当作未知 tree 判 Changed"
    );

    assert_eq!(
        view.stale_reads(&[read("", 2, 2, "old", &window(&["b"]))]),
        vec![ReadVerdict::Shifted],
        "单行窗口也参与移位判定"
    );
    assert_eq!(
        view.stale_reads(&[read("", 1, 3, "old", &window(&["a", "b", "c"]))]),
        vec![ReadVerdict::Shifted],
        "窗口长度等于文件行数时也要找得到"
    );
    assert_eq!(
        view.stale_reads(&[read("", 0, 1, "old", &window(&["a", "b"]))]),
        vec![ReadVerdict::Changed],
        "from=0 不是合法行号，即使指纹对得上也不能判 Shifted"
    );
    assert_eq!(
        view.stale_reads(&[read("", 3, 1, "old", &window(&["b"]))]),
        vec![ReadVerdict::Changed],
        "from>to 不能算窗口"
    );
}

/// 目的：截断的正文即使窗口指纹对得上也不能算移位（只看到前半）。
#[test]
pub(crate) fn stale_reads_reject_a_truncated_match() {
    struct TruncatedReader;
    impl ContentReader for TruncatedReader {
        fn read(&self, _root: &Path, _rel: &str, _cap: u64) -> Result<Option<FileContent>, String> {
            Ok(Some(FileContent {
                hash: "now-other".to_string(),
                size: 99,
                text: Some("a\nb\nc\n".to_string()),
                truncated: true,
            }))
        }
    }
    let service = test_context_with_reader(Arc::new(TruncatedReader));
    let view = service.view(roots());
    let r = read("", 1, 2, "old", &window(&["a", "b"]));
    assert_eq!(view.stale_reads(&[r]), vec![ReadVerdict::Changed]);
}

/// 目的：过期判定读当前文件的上限固定在 64 MiB（过大的文件按过期处理）。
#[test]
pub(crate) fn stale_reads_pass_the_declared_freshness_cap() {
    use std::sync::atomic::{AtomicU64, Ordering};
    struct CapReader(Arc<AtomicU64>);
    impl ContentReader for CapReader {
        fn read(&self, _root: &Path, _rel: &str, cap: u64) -> Result<Option<FileContent>, String> {
            self.0.store(cap, Ordering::SeqCst);
            Ok(None)
        }
    }
    let seen = Arc::new(AtomicU64::new(0));
    let service = test_context_with_reader(Arc::new(CapReader(Arc::clone(&seen))));
    let view = service.view(roots());
    let _ = view.stale_reads(&[read("", 1, 1, "old", &window(&["a"]))]);
    assert_eq!(
        seen.load(Ordering::SeqCst),
        64 * 1024 * 1024,
        "过期判定读文件的 cap 是 64 MiB"
    );
}

/// 目的：写入门禁的过滤条件钉住 schema/path/worktree 三项，全文要求按行的并集判。
#[test]
pub(crate) fn write_gate_filters_observations_by_all_three_keys_and_requires_full_coverage() {
    use crate::units::business::workbench::api::{
        Coverage, GateFault, LineRange, OBSERVATION_FORMAT, ObservationFact, ObservationSource,
    };

    let current = VersionRef {
        hash: "v".to_string(),
        size: None,
    };
    let fact =
        |schema: u32, path: &str, worktree: &str, coverage: Coverage, total: u32| ObservationFact {
            schema,
            reply: 1,
            path: path.to_string(),
            worktree: worktree.to_string(),
            version: "v".to_string(),
            coverage,
            total_lines: total,
            source: ObservationSource::Read,
            read_window: None,
        };
    let gate = test_gate(&[fact(0, "note.md", "a", Coverage::Full, 1)]);
    assert_eq!(
        gate.check("note.md", "a", Need::Observed, Some(&current)),
        Err(GateFault::NotObserved),
        "schema 不符的观察不能算看过"
    );
    let gate = test_gate(&[fact(OBSERVATION_FORMAT, "other.md", "a", Coverage::Full, 1)]);
    assert_eq!(
        gate.check("note.md", "a", Need::Observed, Some(&current)),
        Err(GateFault::NotObserved),
        "别的路径的观察不能算看过"
    );
    let gate = test_gate(&[fact(OBSERVATION_FORMAT, "note.md", "b", Coverage::Full, 1)]);
    assert_eq!(
        gate.check("note.md", "a", Need::Observed, Some(&current)),
        Err(GateFault::NotObserved),
        "别的 worktree 的观察不能算看过"
    );

    let partial = fact(
        OBSERVATION_FORMAT,
        "note.md",
        "a",
        Coverage::Ranges(vec![LineRange::new(1, 1)]),
        2,
    );
    let gate = test_gate(&[partial]);
    assert_eq!(
        gate.check("note.md", "a", Need::Full, Some(&current)),
        Err(GateFault::NotFull { total: 2 }),
        "只读过第 1 行不能放行 Need::Full"
    );
}
