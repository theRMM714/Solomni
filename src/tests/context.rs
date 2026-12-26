//! 目的：上下文单元的约定文档判定（与版本库无关，只看当前工作树内容）。
//! 管：文档 diff 与截断 / 文件消失。
//! 不管：工具落盘与版本提交（另有专门用例）。
//! 联动：`context::api` 与 `context::ports`。

use crate::tests::prelude::*;
use crate::units::business::context::api::{ContextRoots, DocState};
use crate::units::business::context::ports::{ContentReader, FileContent};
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

