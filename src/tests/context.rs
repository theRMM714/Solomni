//! 目的：上下文单元的约定文档判定与写入门禁（与版本库无关，只看当前工作树内容）。
//! 管：文档 diff 与截断 / 文件消失 / 门禁过滤与审计。
//! 不管：工具落盘与版本提交（另有专门用例）。
//! 联动：`context::api` 与 `context::ports`。

use crate::tests::prelude::*;
use crate::units::business::context::api::{ContextRoots, DocState};
use crate::units::business::context::ports::{ContentReader, FileContent};
use crate::units::business::workbench::api::{Need, VersionRef};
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
    }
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
