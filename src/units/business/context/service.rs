//! 目的：上下文单元的用例实现——约定文档变化判定。
//! 管：`ContextService` 与 `ContextHooks` 的视图实现。
//! 不管：文件读取（端口；实现在 `detail`）、版本库（本单元不依赖它）。
//! 联动：组合根把 `ContextService` 注入 `Turn`，装配时按会话工作树造视图；`agentloop` 只经 `api` 问。

use crate::units::business::context::api::{Context, ContextHooks, ContextRoots, DocState};
use crate::units::business::context::ports::ContentReader;
use crate::units::business::workbench::api::{diff_text, render_hunks};
use std::sync::Arc;

/// 目的：上下文单元的实现：持有一个只读内容读取端口。
pub struct ContextService {
    reader: Arc<dyn ContentReader>,
}

impl ContextService {
    /// 目的：按内容读取端口造服务。
    pub fn new(reader: Arc<dyn ContentReader>) -> ContextService {
        ContextService { reader }
    }
}

impl Context for ContextService {
    fn view(&self, roots: ContextRoots) -> Arc<dyn ContextHooks> {
        Arc::new(ContextView {
            reader: Arc::clone(&self.reader),
            roots,
        })
    }
}

/// 目的：一席的上下文视图：当前工作树根 + 内容读取端口。
struct ContextView {
    reader: Arc<dyn ContentReader>,
    roots: ContextRoots,
}

impl ContextHooks for ContextView {
    fn doc_state(&self, rel: &str, known: &str, old: Option<&str>, cap: u64) -> Option<DocState> {
        let now = match self.reader.read(&self.roots.shared, rel, cap) {
            Ok(Some(now)) => now,
            Ok(None) => return Some(DocState::Gone),
            Err(_) => return None,
        };
        if now.hash == known {
            return Some(DocState::Same);
        }
        let complete = !now.truncated;
        let diff = match (old, now.text.as_deref()) {
            (Some(old), Some(new)) if complete => {
                let hunks = diff_text(old, new);
                if hunks.is_empty() {
                    None
                } else {
                    Some(render_hunks(rel, &hunks))
                }
            }
            _ => None,
        };
        Some(DocState::Changed {
            sha256: now.hash,
            size: now.size,
            text: now.text,
            complete,
            diff,
        })
    }
}
