//! 目的：上下文单元的用例实现——写入门禁、约定文档变化判定。
//! 管：`ContextService` / 视图与 `SessionWriteGate`。
//! 不管：文件读取（端口；实现在 `detail`）、版本库（本单元不依赖它）。
//! 联动：组合根把 `ContextService` 注入 `Turn`，装配时按会话工作树造视图；引擎与工具只经 `api` 问。

use crate::kernel::ports::Log;
use crate::units::business::context::api::{Context, ContextHooks, ContextRoots, DocState};
use crate::units::business::context::ports::ContentReader;
use crate::units::business::workbench::api::{
    Coverage, GateFault, GateItem, Need, OBSERVATION_FORMAT, ObservationFact, VersionRef,
    WriteGate, diff_text, render_hunks,
};
use std::sync::Arc;

/// 目的：上下文单元的实现：持有一个只读内容读取端口。
pub struct ContextService {
    reader: Arc<dyn ContentReader>,
    log: Arc<dyn Log + Send + Sync>,
}

impl ContextService {
    /// 目的：按内容读取端口造服务。
    pub fn new(reader: Arc<dyn ContentReader>, log: Arc<dyn Log + Send + Sync>) -> ContextService {
        ContextService { reader, log }
    }
}

impl Context for ContextService {
    fn view(&self, roots: ContextRoots) -> Arc<dyn ContextHooks> {
        Arc::new(ContextView {
            reader: Arc::clone(&self.reader),
            roots,
            log: Arc::clone(&self.log),
        })
    }
}

/// 目的：一席的上下文视图：当前工作树根 + 内容读取端口。
struct ContextView {
    reader: Arc<dyn ContentReader>,
    roots: ContextRoots,
    log: Arc<dyn Log + Send + Sync>,
}

impl ContextHooks for ContextView {
    fn gate(&self, facts: &[ObservationFact]) -> Arc<dyn WriteGate> {
        Arc::new(SessionWriteGate::new(facts, Arc::clone(&self.log)))
    }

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

/// 目的：写入门禁实现——只按观察事实判；当前文件不存在（新建）不拦。
pub struct SessionWriteGate {
    facts: Vec<ObservationFact>,
    log: Arc<dyn Log + Send + Sync>,
}

impl SessionWriteGate {
    /// 目的：按一份批前观察快照造门禁。
    pub fn new(facts: &[ObservationFact], log: Arc<dyn Log + Send + Sync>) -> SessionWriteGate {
        SessionWriteGate {
            facts: facts.to_vec(),
            log,
        }
    }

    /// 目的：门禁拒绝时按路径与错误码留一条 warn 审计（不含文件正文）。
    fn audit(&self, path: &str, tree: &str, fault: &GateFault) {
        self.log.warn(
            "tools::write_gate",
            &format!(
                "写入门禁拒绝：path={path} tree={tree} code={}",
                fault.code()
            ),
        );
    }

    /// 目的：按快照判一条写入（不做 IO）。
    fn judge(
        &self,
        path: &str,
        tree: &str,
        need: Need,
        current: Option<&VersionRef>,
    ) -> Result<(), GateFault> {
        let result = self.judge_inner(path, tree, need, current);
        if let Err(fault) = &result {
            self.audit(path, tree, fault);
        }
        result
    }

    fn judge_inner(
        &self,
        path: &str,
        tree: &str,
        need: Need,
        current: Option<&VersionRef>,
    ) -> Result<(), GateFault> {
        let Some(current) = current else {
            return Ok(());
        };
        let mine: Vec<&ObservationFact> = self
            .facts
            .iter()
            .filter(|f| f.schema == OBSERVATION_FORMAT && f.path == path && f.worktree == tree)
            .collect();
        let same: Vec<&&ObservationFact> =
            mine.iter().filter(|f| f.version == current.hash).collect();
        if same.is_empty() {
            return match mine.first() {
                Some(old) => Err(GateFault::Stale {
                    observed: old.version.clone(),
                    current: current.hash.clone(),
                }),
                None => Err(GateFault::NotObserved),
            };
        }
        let total = same.iter().map(|f| f.total_lines).min().unwrap_or(0);
        let coverage = same.iter().fold(Coverage::Ranges(Vec::new()), |acc, f| {
            acc.union(&f.coverage)
        });
        match need {
            Need::Observed => Ok(()),
            Need::Full if coverage.covers_all(total) => Ok(()),
            Need::Full => Err(GateFault::NotFull { total }),
        }
    }
}

impl WriteGate for SessionWriteGate {
    fn check(
        &self,
        path: &str,
        tree: &str,
        need: Need,
        current: Option<&VersionRef>,
    ) -> Result<(), GateFault> {
        self.judge(path, tree, need, current)
    }

    fn check_many(&self, items: &[GateItem<'_>]) -> Result<(), (usize, GateFault)> {
        for (i, item) in items.iter().enumerate() {
            if let Err(fault) = self.judge(item.path, item.tree, item.need, item.current) {
                return Err((i, fault));
            }
        }
        Ok(())
    }
}
