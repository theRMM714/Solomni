//! 目的：版本工具的回合边界驱动——独立工作树写后存档、批末采纳；共享工作树写后直接自动提交 main。
//! 管：`VersionedDriver` 与 `SharedDriver`（`BenchDriver` 的两个实现）。
//! 不管：上下文的过期判定、写入门禁、约定文档（在 `context` 单元）；工具面与调度（`agentloop`）。
//! 联动：`agentloop` 每回合只在 after_write / after_batch 两处碰它；上下文另走自己的端口。

use crate::units::business::versions::api::{
    AdoptReport, CommitRequest, DiffRequest, DiffSign, Versions,
};
use crate::units::business::workbench::api::{
    BatchDone, Bench, BenchDriver, ObservationFact, WriteDone,
};
use std::path::Path;
use std::sync::Arc;

/// 目的：版本化工作台的回合钩子——持有版本库用例面；引擎只经 `BenchDriver` 的写后动作碰它。
pub struct VersionedDriver {
    versions: Arc<dyn Versions + Send + Sync>,
}

/// 目的：按版本库用例面造一个驱动（`workspace` 的 versioned 策略在 `plan` 里调它）。
pub fn versioned_driver(versions: Arc<dyn Versions + Send + Sync>) -> Arc<dyn BenchDriver> {
    Arc::new(VersionedDriver { versions })
}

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

impl VersionedDriver {
    /// 目的：把一次调用真正写过的绝对路径翻成工作树内的相对路径（工作副本之外的一律不管）。
    fn rel(&self, bench: &Bench, abs: &Path) -> Option<String> {
        abs.strip_prefix(&bench.private)
            .ok()
            .map(crate::kernel::api::path::slash)
    }

    /// 目的：沙箱采纳的回执（给模型看）；没有改动也没有没采纳的路径时为空串。
    /// 约束：逐路径标出"当前版本看过没有"，并附**有界** diff 摘要——回执只是提醒，不代替 read。
    fn adopt_note(&self, report: &AdoptReport, bench: &Bench, facts: &[ObservationFact]) -> String {
        const MAX_PATHS: usize = 8;
        const MAX_LINES: usize = 40;
        const MAX_BYTES: usize = 8 * 1024;
        let mut out = String::new();
        if let Some(id) = report.commit {
            out.push_str(&format!(
                "\n\n[沙箱改动已存档 {}] 这些文件不是 write / edit 改的（shell 或模块工具），已记进你的存档线。",
                id
            ));
        }
        let infos = self
            .versions
            .work_gate_info(&bench.work_name, &bench.agent, &report.changed)
            .unwrap_or_default();
        let mut unread: Vec<String> = Vec::new();
        if !report.changed.is_empty() {
            out.push_str("\n改动路径（当前版本）：");
            for path in report.changed.iter().take(MAX_PATHS) {
                let version = infos
                    .iter()
                    .find(|i| &i.path == path)
                    .and_then(|i| i.current.as_ref().or(i.base.as_ref()))
                    .map(|f| f.hash.as_str());
                let seen = version.is_some_and(|v| {
                    facts
                        .iter()
                        .any(|f| f.path == *path && f.worktree == bench.agent && f.version == v)
                });
                out.push_str(&format!(
                    "\n  - {}：{}",
                    path,
                    if seen { "已读" } else { "未读" }
                ));
                if !seen {
                    unread.push(path.clone());
                }
            }
            if report.changed.len() > MAX_PATHS {
                out.push_str(&format!(
                    "\n  ……还有 {} 个路径未列出（先 read 再改）",
                    report.changed.len() - MAX_PATHS
                ));
            }
            if !unread.is_empty() {
                out.push_str(
                    "\n这些路径的当前内容尚未被你看过；直接 edit / write 会被门禁拒绝，先 read。",
                );
            }
        }
        for h in &report.held {
            out.push_str(&format!("\n[未采纳] {}：{}", h.path, h.why));
        }
        let paths: Vec<String> = report.changed.iter().take(MAX_PATHS).cloned().collect();
        if paths.is_empty() {
            return out;
        }
        let Ok(diff) = self.versions.work_diff(
            &bench.work_name,
            &bench.agent,
            &DiffRequest {
                from: None,
                to: None,
                paths,
            },
        ) else {
            return out;
        };
        let mut shown = 0usize;
        let mut added = 0usize;
        let mut removed = 0usize;
        let mut body = String::new();
        for e in &diff.entries {
            let mut lines: Vec<String> = Vec::new();
            if e.binary {
                lines.push("（二进制文件，不展开行差异）".to_string());
            } else if e.too_large {
                lines.push("（超过单文件上限，不展开行差异；用 read 看当前内容）".to_string());
            } else {
                for h in &e.hunks {
                    for line in &h.lines {
                        match line.sign {
                            DiffSign::Add => added += 1,
                            DiffSign::Remove => removed += 1,
                            DiffSign::Context => {}
                        }
                        if shown < MAX_LINES && body.len() < MAX_BYTES {
                            let sign = match line.sign {
                                DiffSign::Add => '+',
                                DiffSign::Remove => '-',
                                DiffSign::Context => ' ',
                            };
                            lines.push(format!("{}{}", sign, line.text));
                            shown += 1;
                        }
                    }
                }
            }
            if lines.is_empty() {
                continue;
            }
            body.push_str(&format!("\n--- a/{}\n+++ b/{}", e.path, e.path));
            for line in lines {
                body.push('\n');
                body.push_str(&line);
            }
        }
        if added + removed == 0 {
            return out;
        }
        out.push_str("\n[沙箱改动摘要，已截断]");
        out.push_str(&body);
        let total = added + removed;
        if total > shown || shown >= MAX_LINES || body.len() >= MAX_BYTES {
            out.push_str(&format!(
                "\n……还有约 {} 行未显示（+{} / -{}）",
                total.saturating_sub(shown),
                added,
                removed
            ));
        }
        out
    }
}

impl BenchDriver for VersionedDriver {
    fn after_write(&self, req: &WriteDone<'_>) -> Option<String> {
        let mut paths: Vec<String> = req
            .written
            .iter()
            .filter_map(|p| self.rel(req.bench, p))
            .collect();
        let mut deletes: Vec<String> = req
            .removed
            .iter()
            .filter_map(|p| self.rel(req.bench, p))
            .collect();
        paths.sort();
        paths.dedup();
        deletes.sort();
        deletes.dedup();
        if paths.is_empty() && deletes.is_empty() {
            return None;
        }
        let message = if paths.is_empty() {
            "工具删除"
        } else {
            "工具写入"
        };
        let commit = CommitRequest {
            paths,
            deletes,
            message: message.to_string(),
            time: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            line: req.line,
        };
        match self.versions.work_commit_auto(
            &req.bench.work_name,
            &req.bench.agent,
            &req.bench.session,
            &commit,
        ) {
            Ok(_) => None,
            Err(e) => Some(format!(
                "\n\n[存档未完成] 这次改动没有记进存档：{}。文件已在你的沙箱里，但回档/删除时可能对不上",
                e
            )),
        }
    }

    fn after_batch(&self, req: &BatchDone<'_>) -> Option<String> {
        let bench = req.bench;
        if bench.work_name.is_empty() {
            return None;
        }
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let note = match self.versions.work_adopt_sandbox(
            &bench.work_name,
            &bench.agent,
            &bench.session,
            time,
            req.line,
        ) {
            Ok(report) => self.adopt_note(&report, bench, req.facts),
            Err(e) => format!("\n\n[沙箱改动未存档] 这些文件没有记进存档：{}", e),
        };
        Some(note)
    }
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
