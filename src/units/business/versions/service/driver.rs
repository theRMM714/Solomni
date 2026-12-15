//! 目的：共享工作树会话的回合边界驱动——工具写入/工具批次之后把共享区改动记成主线提交。
//! 管：`SharedDriver`（`BenchDriver` 的唯一实现）。
//! 不管：上下文过期判定、写入门禁与约定文档（在 `context` 单元）；工具面与调度（`agentloop`）。
//! 联动：`agentloop` 每回合只在 after_write / after_batch 两处碰它；独立工作树没有回合钩子，提交由 agent 显式做。

use crate::units::business::versions::api::{CommitRequest, Versions};
use crate::units::business::workbench::api::{BatchDone, Bench, BenchDriver, WriteDone};
use std::path::Path;
use std::sync::Arc;

/// 目的：共享工作树会话的回合钩子——每次工具写入或工具批次之后把共享区改动记成主线提交。
pub struct SharedDriver {
    versions: Arc<dyn Versions + Send + Sync>,
}

/// 目的：按版本库用例面造共享工作树驱动（共享工作树策略在 `plan` 里调它）。
pub fn shared_driver(versions: Arc<dyn Versions + Send + Sync>) -> Arc<dyn BenchDriver> {
    Arc::new(SharedDriver { versions })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl SharedDriver {
    /// 目的：把共享工作树里的绝对路径翻成仓库相对路径（共享区之外的一律不管）。
    fn rel(&self, bench: &Bench, abs: &Path) -> Option<String> {
        abs.strip_prefix(&bench.shared)
            .ok()
            .map(crate::kernel::api::path::slash)
    }

    fn commit(&self, bench: &Bench, req: &CommitRequest) -> Option<String> {
        match self
            .versions
            .work_auto_commit(&bench.work_name, &bench.agent, &bench.session, req)
        {
            Ok(_) => None,
            Err(e) => Some(format!(
                "\n\n[自动提交失败] 改动已经写到共享区，但没有记进 main：{}",
                e
            )),
        }
    }
}

impl BenchDriver for SharedDriver {
    fn after_write(&self, req: &WriteDone<'_>) -> Option<String> {
        let paths: Vec<String> = req
            .written
            .iter()
            .filter_map(|p| self.rel(req.bench, p))
            .collect();
        let deletes: Vec<String> = req
            .removed
            .iter()
            .filter_map(|p| self.rel(req.bench, p))
            .collect();
        if paths.is_empty() && deletes.is_empty() {
            return None;
        }
        let request = CommitRequest {
            paths,
            deletes,
            message: "自动提交（工具写入）".to_string(),
            time: now(),
            line: req.line,
        };
        self.commit(req.bench, &request)
    }

    fn after_batch(&self, req: &BatchDone<'_>) -> Option<String> {
        if req.bench.work_name.is_empty() {
            return None;
        }
        let request = CommitRequest {
            paths: Vec::new(),
            deletes: Vec::new(),
            message: "自动提交（工具批次）".to_string(),
            time: now(),
            line: req.line,
        };
        self.commit(req.bench, &request)
    }
}
