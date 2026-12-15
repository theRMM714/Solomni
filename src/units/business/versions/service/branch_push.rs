//! 目的：会话分支推送用例——逐提交 rebase 到 main 后快进，冲突暂停、暂存手解、再继续。
//! 管：`work_push_branch` 的分支判定、rebase 重放、冲突状态写入、最终主线快进与对话分支/暂存区更新。
//! 不管：旧工作线 `work_push` / `plan_push`（`commit.rs`）、暂存区写入（`stage.rs`）、对象落盘（`detail/`）。
//! 联动：会话工具 `work_push` 经 `work_tools.rs` 调到本文件；分支与树原语在 `commit.rs` 与 `service.rs`。

use super::*;
use crate::units::business::versions::api::{ChangeKind, PushReport, PushRequest};
use crate::units::business::versions::domain::workstore::{
    MergeReview, RebaseState, merge_attempt,
};
use crate::units::business::workbench::api::{DiffSign, diff_text, render_hunks};

/// 目的：冲突原始副本所在的沙箱目录（在 `.clone` 现成的忽略区下，不进入版本内容）。
const CONFLICT_ARTIFACT_DIR: &str = ".clone/.conflicts";
/// 目的：超过这个大小不生成文本冲突标记，避免把整份大文件塞进工作副本。
const MAX_CONFLICT_MARKER_BYTES: usize = 256 * 1024;
/// 目的：主线保留校验能安全做行级比较的文本上限。
const MAX_RETENTION_TEXT_BYTES: usize = 1024 * 1024;

fn conflict_session_dir(session: &str) -> String {
    format!("{}/{}", CONFLICT_ARTIFACT_DIR, session)
}

fn marker_side_text(bytes: Option<&[u8]>) -> Option<Option<&str>> {
    match bytes {
        None => Some(None),
        Some(bytes) => std::str::from_utf8(bytes).ok().map(Some),
    }
}

fn push_marker_content(out: &mut String, text: &str) {
    out.push_str(text);
    if !text.is_empty() && !text.ends_with('\n') {
        out.push('\n');
    }
}

/// 目的：生成整文件的 diff3 风格冲突标记（main / base / session）；非 UTF-8 或过大 = None。
fn conflict_marker_text(
    base: Option<&[u8]>,
    mine: Option<&[u8]>,
    main: Option<&[u8]>,
) -> Option<String> {
    let total = [base, mine, main]
        .iter()
        .filter_map(|b| b.map(|x| x.len()))
        .sum::<usize>();
    if total > MAX_CONFLICT_MARKER_BYTES {
        return None;
    }
    let main = marker_side_text(main)?;
    let mine = marker_side_text(mine)?;
    let base = marker_side_text(base)?;
    let mut out = String::from("<<<<<<< main\n");
    push_marker_content(&mut out, main.unwrap_or(""));
    if let Some(base) = base {
        out.push_str("||||||| base\n");
        push_marker_content(&mut out, base);
    }
    out.push_str("=======\n");
    push_marker_content(&mut out, mine.unwrap_or(""));
    out.push_str(">>>>>>> session\n");
    Some(out)
}

fn is_conflict_marker_line(line: &str) -> bool {
    line == "======="
        || line.starts_with("<<<<<<< ")
        || line.starts_with("||||||| ")
        || line.starts_with(">>>>>>> ")
}

pub(super) fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(is_conflict_marker_line)
}

struct RebaseDone {
    final_id: u64,
    checkout_base: Tree,
}

impl VersionService {
    /// 目的：把冲突现场铺进沙箱：写冲突标记与 base/main/mine 原始副本，返回给模型的说明。
    #[allow(clippy::too_many_arguments)]
    fn materialize_conflict_artifacts(
        &self,
        store: &Path,
        sandbox: &Path,
        session: &str,
        conflicts: &[ConflictAt],
        base: &Tree,
        mine: &Tree,
        theirs: &Tree,
    ) -> Result<String, String> {
        let dir = conflict_session_dir(session);
        let _ = self.store.remove_under(sandbox, &dir);
        let mut out = String::from("\n\n冲突现场：");
        for conflict in conflicts {
            let mut sides = Vec::new();
            for (label, tree) in [("base", base), ("main", theirs), ("mine", mine)] {
                if let Some(hash) = tree.get(&conflict.path) {
                    let rel = format!("{}/{}.{}", dir, conflict.path, label);
                    self.store
                        .copy_object_to_under(store, hash, sandbox, &rel)?;
                    sides.push(rel);
                }
            }
            let read = |tree: &Tree| -> Result<Option<Vec<u8>>, String> {
                match tree.get(&conflict.path) {
                    Some(hash) => Ok(Some(self.store.read_object(store, hash)?)),
                    None => Ok(None),
                }
            };
            let base_bytes = read(base)?;
            let mine_bytes = read(mine)?;
            let main_bytes = read(theirs)?;
            let marker = conflict_marker_text(
                base_bytes.as_deref(),
                mine_bytes.as_deref(),
                main_bytes.as_deref(),
            );
            let marker_note = if let Some(text) = marker {
                self.store
                    .write_text(&sandbox.join(&conflict.path), &text)?;
                "已写入冲突标记（main / base / session）"
            } else {
                "未写入冲突标记（二进制或超过 256 KiB）；请直接查看原始副本"
            };
            out.push_str(&format!(
                "\n- {}：{}；原始副本（相对你的沙箱）：{}",
                conflict.path,
                marker_note,
                if sides.is_empty() {
                    "（无）".to_string()
                } else {
                    sides.join("、")
                }
            ));
        }
        out.push_str("\n当前是冲突态：改工作副本 → work_add 冲突路径 → work_push 继续；不要在冲突态 work_commit。\n冲突解决推送完成后冲突态结束；之后的新修改才走 work_add → work_commit → work_push。");
        Ok(out)
    }

    /// 目的：校验一条已解决的文本冲突没有丢掉主线相对 base 新增/改写的内容。
    /// 约束：仍含冲突标记一律拒绝；二进制或过大无法校验时要求显式 accept_main_loss。
    #[allow(clippy::too_many_arguments)]
    fn validate_resolved_conflict(
        &self,
        store: &Path,
        path: &str,
        base: Option<&String>,
        main: Option<&String>,
        resolved: Option<&String>,
        accept_main_loss: &[String],
    ) -> Result<(), String> {
        let resolved_bytes = match resolved {
            Some(hash) => Some(self.store.read_object(store, hash)?),
            None => None,
        };
        if let Some(bytes) = resolved_bytes.as_deref()
            && let Ok(text) = std::str::from_utf8(bytes)
            && has_conflict_markers(text)
        {
            return Err(format!(
                "解决文件 {} 仍含冲突标记；请先合并并删除标记，再 work_add 暂存后重试",
                path
            ));
        }
        if accept_main_loss.iter().any(|p| p == path) {
            return Ok(());
        }
        if main == resolved {
            return Ok(());
        }
        let Some(main_hash) = main else {
            if resolved.is_some() {
                return Err(format!(
                    "主线删除了 {}，当前解决结果仍保留它；如确需保留，用 work_push accept_main_loss=[{}] 显式确认",
                    path, path
                ));
            }
            return Ok(());
        };
        let Some(resolved_hash) = resolved else {
            return Err(format!(
                "解决结果删除了 {}，但主线仍有该文件；如确需删除，用 work_push accept_main_loss=[{}] 显式确认",
                path, path
            ));
        };
        let main_bytes = self.store.read_object(store, main_hash)?;
        let resolved_bytes = self.store.read_object(store, resolved_hash)?;
        let base_bytes = match base {
            Some(hash) => Some(self.store.read_object(store, hash)?),
            None => None,
        };
        if main_bytes.len() > MAX_RETENTION_TEXT_BYTES
            || resolved_bytes.len() > MAX_RETENTION_TEXT_BYTES
            || base_bytes
                .as_ref()
                .is_some_and(|b| b.len() > MAX_RETENTION_TEXT_BYTES)
        {
            return Err(format!(
                "冲突路径 {} 太大，无法自动校验主线内容；如确认按当前结果推送请用 work_push accept_main_loss=[{}] 显式确认",
                path, path
            ));
        }
        let (Some(main_text), Some(resolved_text)) = (
            std::str::from_utf8(&main_bytes).ok(),
            std::str::from_utf8(&resolved_bytes).ok(),
        ) else {
            return Err(format!(
                "冲突路径 {} 是二进制或非 UTF-8，无法自动校验主线内容；确需按当前结果推送请用 work_push accept_main_loss=[{}] 显式确认",
                path, path
            ));
        };
        let base_text = match base_bytes.as_deref() {
            Some(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    return Err(format!(
                        "冲突路径 {} 的基线是二进制或非 UTF-8，无法自动校验主线内容；确需按当前结果推送请用 work_push accept_main_loss=[{}] 显式确认",
                        path, path
                    ));
                }
            },
            None => "",
        };
        let mut missing: Vec<String> = Vec::new();
        let mut restored: Vec<String> = Vec::new();
        for line in diff_text(base_text, main_text)
            .into_iter()
            .flat_map(|hunk| hunk.lines)
        {
            if line.text.is_empty() {
                continue;
            }
            match line.sign {
                DiffSign::Add if !resolved_text.lines().any(|r| r == line.text) => {
                    missing.push(line.text);
                }
                DiffSign::Remove if resolved_text.lines().any(|r| r == line.text) => {
                    restored.push(line.text);
                }
                _ => {}
            }
        }
        if !missing.is_empty() || !restored.is_empty() {
            let mut details = Vec::new();
            if !missing.is_empty() {
                let shown: Vec<String> = missing
                    .iter()
                    .take(10)
                    .map(|line| format!("\"{}\"", line))
                    .collect();
                details.push(format!("丢失主线新增/改写：{}", shown.join("、")));
            }
            if !restored.is_empty() {
                let shown: Vec<String> = restored
                    .iter()
                    .take(10)
                    .map(|line| format!("\"{}\"", line))
                    .collect();
                details.push(format!("恢复了主线已删除：{}", shown.join("、")));
            }
            return Err(format!(
                "解决结果没有保留主线在 {} 上的改动：{}；补齐后再 work_add 暂存并重推；如确需放弃这些主线内容，用 work_push accept_main_loss=[{}] 显式确认",
                path,
                details.join("；"),
                path
            ));
        }
        Ok(())
    }

    fn cleanup_conflict_artifacts(&self, sandbox: &Path, session: &str) {
        let _ = self
            .store
            .remove_under(sandbox, &conflict_session_dir(session));
    }

    /// 目的：把一条提交重放到新的主线头上；冲突时把会话切到暂停态并返回手解回执。
    #[allow(clippy::too_many_arguments)]
    fn replay_commits(
        &self,
        store: &Path,
        sandbox: &Path,
        session: &str,
        original_head: Option<u64>,
        branch_tree: &Tree,
        main_head: Option<u64>,
        mut new_head: Option<u64>,
        commits: &[Commit],
        first_stage: Option<&Stage>,
        _agent: &str,
        req: &PushRequest,
    ) -> Result<RebaseDone, String> {
        let checkout_base = first_stage
            .map(|stage| stage.tree.clone())
            .unwrap_or_else(|| branch_tree.clone());
        for (index, original) in commits.iter().enumerate() {
            let base = match original.parent {
                Some(id) => Self::tree_of(self.store.as_ref(), store, id)?,
                None => Tree::new(),
            };
            let mine = Self::tree_of(self.store.as_ref(), store, original.id)?;
            let theirs = match new_head {
                Some(id) => Self::tree_of(self.store.as_ref(), store, id)?,
                None => Tree::new(),
            };
            let stage = if index == 0 { first_stage } else { None };
            let plan = match plan_merge(&base, &mine, &theirs) {
                Ok(plan) => plan,
                Err(conflicts) => {
                    let mut base2 = base.clone();
                    let mut mine2 = mine.clone();
                    if let Some(stage) = stage {
                        for conflict in &conflicts {
                            if !stage.resolved.contains(&conflict.path) {
                                continue;
                            }
                            self.validate_resolved_conflict(
                                store,
                                &conflict.path,
                                base.get(&conflict.path),
                                theirs.get(&conflict.path),
                                stage.tree.get(&conflict.path),
                                &req.accept_main_loss,
                            )?;
                            match theirs.get(&conflict.path) {
                                Some(hash) => {
                                    base2.insert(conflict.path.clone(), hash.clone());
                                }
                                None => {
                                    base2.remove(&conflict.path);
                                }
                            }
                            match stage.tree.get(&conflict.path) {
                                Some(hash) => {
                                    mine2.insert(conflict.path.clone(), hash.clone());
                                }
                                None => {
                                    mine2.remove(&conflict.path);
                                }
                            }
                        }
                    }
                    match plan_merge(&base2, &mine2, &theirs) {
                        Ok(plan) => plan,
                        Err(remaining) => {
                            let partial = merge_attempt(&base2, &mine2, &theirs).0;
                            let state = RebaseState {
                                new_head,
                                original_head,
                                main: main_head,
                                remaining: commits[index..]
                                    .iter()
                                    .map(|commit| commit.id)
                                    .collect(),
                                conflicts: remaining.iter().map(|c| c.path.clone()).collect(),
                            };
                            let resolved = stage
                                .filter(|_| index == 0)
                                .map(|stage| stage.resolved.clone())
                                .unwrap_or_default();
                            self.store.write_stage(
                                store,
                                session,
                                &Stage {
                                    base: new_head,
                                    tree: partial.clone(),
                                    resolved,
                                    rebase: Some(state),
                                    review: None,
                                },
                            )?;
                            self.fast_forward_sandbox(store, sandbox, &checkout_base, &partial)?;
                            let notes = self.materialize_conflict_artifacts(
                                store, sandbox, session, &remaining, &base, &mine, &theirs,
                            )?;
                            let mut message = render_push_conflicts(&remaining);
                            message.push_str("\n工作副本已切到当前冲突提交的合并态。");
                            message.push_str(&notes);
                            return Err(message);
                        }
                    }
                }
            };
            let id = self.reserve_id(store)?;
            let commit = Commit {
                id,
                parent: new_head,
                base: new_head.unwrap_or(0),
                author: original.author.clone(),
                session: session.to_string(),
                time: if original.time == 0 {
                    req.time
                } else {
                    original.time
                },
                message: if original.message.trim().is_empty() {
                    req.message.clone()
                } else {
                    original.message.clone()
                },
                changes: plan.changes.clone(),
                tree: Some(plan.tree.clone()),
                depth: 0,
                source: original.source,
                line: CommitLine::Branch,
            };
            self.store.write_commit(store, &commit)?;
            new_head = Some(id);
        }
        Ok(RebaseDone {
            final_id: new_head.ok_or_else(|| "没有可重放的会话分支提交".to_string())?,
            checkout_base,
        })
    }

    /// 目的：主线快进到重放完成的分支提交，清理暂存区，并把工作副本快进到最终树。
    #[allow(clippy::too_many_arguments)]
    fn finish_branch_push(
        &self,
        work: &str,
        session: &str,
        shared: &Path,
        store: &Path,
        sandbox: &Path,
        done: RebaseDone,
        old_main_tree: &Tree,
    ) -> Result<PushReport, String> {
        let final_commit = self
            .store
            .read_commit(store, done.final_id)?
            .ok_or_else(|| format!("待快进的提交 {} 不存在", done.final_id))?;
        let final_tree = Self::tree_of(self.store.as_ref(), store, done.final_id)?;
        let total = plan_merge(old_main_tree, &final_tree, old_main_tree)
            .map_err(|_| "主线快进到分支提交时算出冲突（内部不一致）".to_string())?;
        let mut locals: BTreeMap<String, Option<String>> = BTreeMap::new();
        for change in &total.changes {
            let value = match change.kind {
                ChangeKind::Delete => None,
                ChangeKind::Add | ChangeKind::Modify => Some(change.hash.clone()),
            };
            locals.insert(change.path.clone(), value);
        }
        if self.places.is_external(&self.workspace_id(work)?) {
            self.reject_external_changes(shared, old_main_tree, &locals)?;
        }
        for change in &total.changes {
            if matches!(change.kind, ChangeKind::Add | ChangeKind::Modify) {
                self.store.stat_object(store, &change.hash).map_err(|e| {
                    format!("推送被拒：{} 的内容对象不在版本库里（{}）", change.path, e)
                })?;
            }
        }
        self.store.write_stage(
            store,
            session,
            &Stage {
                base: Some(done.final_id),
                tree: final_tree.clone(),
                resolved: BTreeSet::new(),
                rebase: None,
                review: None,
            },
        )?;
        let pending = Pending::FastForward {
            commit: Box::new(final_commit.clone()),
        };
        self.store.write_pending(store, &pending)?;
        let result = self.apply_fast_forward(shared, store, &final_commit);
        self.settle(work, shared, store, result)?;
        self.fast_forward_sandbox(store, sandbox, &done.checkout_base, &final_tree)?;
        self.cleanup_conflict_artifacts(sandbox, session);
        Ok(PushReport {
            commit: Some(done.final_id),
            changes: total.changes,
            unpushed: 0,
            review_pending: false,
        })
    }

    /// 目的：冲突解决完成后，把合并结果挂起为待复核状态；main 与会话分支都不动。
    #[allow(clippy::too_many_arguments)]
    fn prepare_merge_review(
        &self,
        session: &str,
        store: &Path,
        sandbox: &Path,
        branch_id: Option<u64>,
        main_head: Option<u64>,
        main_tree: &Tree,
        done: RebaseDone,
    ) -> Result<PushReport, String> {
        let final_tree = Self::tree_of(self.store.as_ref(), store, done.final_id)?;
        let total = plan_merge(main_tree, &final_tree, main_tree)
            .map_err(|_| "冲突合并结果与主线比较失败（内部不一致）".to_string())?;
        let changed_paths: Vec<String> = total.changes.iter().map(|c| c.path.clone()).collect();
        let review = MergeReview {
            final_id: done.final_id,
            main_head,
            original_head: branch_id,
            checkout_base: done.checkout_base.clone(),
            changed_paths,
        };
        self.store.write_stage(
            store,
            session,
            &Stage {
                base: branch_id,
                tree: final_tree.clone(),
                resolved: BTreeSet::new(),
                rebase: None,
                review: Some(review),
            },
        )?;
        self.fast_forward_sandbox(store, sandbox, &done.checkout_base, &final_tree)?;
        Ok(PushReport {
            commit: None,
            changes: total.changes,
            unpushed: 0,
            review_pending: true,
        })
    }

    /// 目的：给复核者生成主线到合并结果的差异摘要（文本按路径展开，二进制只列哈希）。
    fn merge_review_summary(
        &self,
        store: &Path,
        session: &str,
        review: &MergeReview,
    ) -> Result<String, String> {
        let main_tree = match review.main_head {
            Some(id) => Self::tree_of(self.store.as_ref(), store, id)?,
            None => Tree::new(),
        };
        let final_tree = Self::tree_of(self.store.as_ref(), store, review.final_id)?;
        let mut out = format!(
            "待复核合并结果（会话 {session}）\n主线：{} → 合并结果提交 {}\n改动路径：{}",
            review
                .main_head
                .map(|id| id.to_string())
                .unwrap_or_else(|| "（空）".to_string()),
            review.final_id,
            if review.changed_paths.is_empty() {
                "（无）".to_string()
            } else {
                review.changed_paths.join("、")
            }
        );
        let mut budget = 64 * 1024usize;
        for path in &review.changed_paths {
            let old = main_tree.get(path);
            let new = final_tree.get(path);
            let old_bytes = match old {
                Some(hash) => Some(self.store.read_object(store, hash)?),
                None => None,
            };
            let new_bytes = match new {
                Some(hash) => Some(self.store.read_object(store, hash)?),
                None => None,
            };
            let old_text = old_bytes
                .as_deref()
                .and_then(|b| std::str::from_utf8(b).ok());
            let new_text = new_bytes
                .as_deref()
                .and_then(|b| std::str::from_utf8(b).ok());
            let diff = match (old_text, new_text) {
                (Some(old), Some(new))
                    if old_bytes.as_ref().is_none_or(|b| b.len() <= 512 * 1024)
                        && new_bytes.as_ref().is_none_or(|b| b.len() <= 512 * 1024) =>
                {
                    render_hunks(path, &diff_text(old, new))
                }
                _ => format!(
                    "（{} 为二进制或超过 512 KiB，不展开文本差异；主线哈希 {}，结果哈希 {}）",
                    path,
                    old.map_or("（无）", |s| s.as_str()),
                    new.map_or("（无）", |s| s.as_str())
                ),
            };
            if diff.is_empty() {
                continue;
            }
            if diff.len() > budget {
                out.push_str("\n…（复核摘要过大，已截断；请按路径核对）");
                break;
            }
            budget -= diff.len();
            out.push_str("\n\n");
            out.push_str(&diff);
        }
        out.push_str(&format!(
            "\n\n复核操作：review_merge(session_id=\"{session}\", approve=true|false, note=\"...\")\n复核前主线与会话分支保持不动。"
        ));
        Ok(out)
    }

    /// 目的：核心/验收席读取、批准或拒绝一次待复核的冲突合并结果。
    pub(super) fn work_merge_review(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        approve: Option<bool>,
        note: &str,
        reviewer: &str,
    ) -> Result<String, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let Some(stage) = self.store.read_stage(&store, session)? else {
            return Err("这个会话没有待复核的合并结果".to_string());
        };
        let Some(review) = stage.review.clone() else {
            return Err("这个会话没有待复核的合并结果".to_string());
        };
        if approve.is_none() {
            return self.merge_review_summary(&store, session, &review);
        }
        let (branch_id, branch_tree) = self.branch_tree(&store, session)?;
        if approve == Some(false) {
            let final_tree = Self::tree_of(self.store.as_ref(), &store, review.final_id)?;
            self.store.write_stage(
                &store,
                session,
                &Stage {
                    base: branch_id,
                    tree: branch_tree.clone(),
                    resolved: BTreeSet::new(),
                    rebase: None,
                    review: None,
                },
            )?;
            self.fast_forward_sandbox(&store, &sandbox, &final_tree, &branch_tree)?;
            self.cleanup_conflict_artifacts(&sandbox, session);
            return Ok(format!(
                "复核未通过（{}）：{}。已放弃待复核合并结果，会话分支与主线未动；请重新调整后再 work_push。",
                reviewer,
                if note.trim().is_empty() {
                    "未填写理由"
                } else {
                    note
                }
            ));
        }
        let (head, _) = self.head_tree(&store)?;
        if head != review.main_head {
            return Err(
                "主线在复核期间已前进，待复核结果失效；请重新 work_push 处理冲突".to_string(),
            );
        }
        if branch_id != review.original_head {
            return Err("会话分支在复核期间已改动，待复核结果失效".to_string());
        }
        let old_main_tree = match review.main_head {
            Some(id) => Self::tree_of(self.store.as_ref(), &store, id)?,
            None => Tree::new(),
        };
        let done = RebaseDone {
            final_id: review.final_id,
            checkout_base: review.checkout_base.clone(),
        };
        let report = self.finish_branch_push(
            work,
            session,
            &shared,
            &store,
            &sandbox,
            done,
            &old_main_tree,
        )?;
        Ok(format!(
            "复核通过（{}）：{}\n{}",
            reviewer,
            if note.trim().is_empty() {
                "无补充"
            } else {
                note
            },
            crate::units::business::versions::api::render_push(&report)
        ))
    }

    /// 目的：会话分支推送：已经对齐 main 就快进，落后就让分支提交逐条 rebase 到 main 后再快进。
    pub(super) fn work_push_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PushRequest,
    ) -> Result<PushReport, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (branch_id, branch_tree) = self.branch_tree(&store, session)?;
        let stage = self.store.read_stage(&store, session)?;
        if stage.as_ref().is_some_and(|stage| stage.review.is_some()) {
            return Err(
                "合并结果正在等待核心/验收席复核；复核前不能再次推送或修改暂存".to_string(),
            );
        }
        let (head, main_tree) = self.head_tree(&store)?;
        if let Some(rebase) = stage.as_ref().and_then(|stage| stage.rebase.clone()) {
            let Some(first_stage) = stage.as_ref() else {
                return Err("rebase 冲突状态丢失了暂存区".to_string());
            };
            if branch_id != rebase.original_head {
                return Err("rebase 冲突期间会话分支头被改动；先清理冲突状态".to_string());
            }
            if rebase.main != head {
                self.store.write_stage(
                    &store,
                    session,
                    &Stage {
                        base: branch_id,
                        tree: branch_tree.clone(),
                        resolved: BTreeSet::new(),
                        rebase: None,
                        review: None,
                    },
                )?;
                self.cleanup_conflict_artifacts(&sandbox, session);
                return Err("main 在冲突解决期间已前进，当前手动解决暂存已失效；请重新 work_push 处理新冲突".to_string());
            }
            let mut commits = Vec::with_capacity(rebase.remaining.len());
            for id in &rebase.remaining {
                let commit = self
                    .store
                    .read_commit(&store, *id)?
                    .ok_or_else(|| format!("rebase 待重放提交 {} 不存在", id))?;
                commits.push(commit);
            }
            if commits.is_empty() {
                return Err("rebase 冲突状态没有待重放提交".to_string());
            }
            let done = self.replay_commits(
                &store,
                &sandbox,
                session,
                rebase.original_head,
                &branch_tree,
                head,
                rebase.new_head,
                &commits,
                Some(first_stage),
                agent,
                req,
            )?;
            return self.prepare_merge_review(
                session, &store, &sandbox, branch_id, head, &main_tree, done,
            );
        }
        if branch_id.is_none() {
            let has_staged = stage.as_ref().is_some_and(|stage| !stage.tree.is_empty());
            if has_staged {
                return Err(
                    "当前不在冲突态；有未提交的暂存改动：先 work_commit 提交会话分支，再 work_push"
                        .to_string(),
                );
            }
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed: 0,
                review_pending: false,
            });
        }
        if stage
            .as_ref()
            .filter(|stage| stage.base == branch_id && stage.rebase.is_none())
            .is_some_and(|stage| stage.tree != branch_tree)
        {
            return Err("当前不在冲突态；推送被拒：有未提交的暂存改动，先 work_commit 提交会话分支或撤回后再 work_push".to_string());
        }
        if branch_id == head {
            self.store.write_stage(
                &store,
                session,
                &Stage {
                    base: branch_id,
                    tree: branch_tree.clone(),
                    resolved: BTreeSet::new(),
                    rebase: None,
                    review: None,
                },
            )?;
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed: 0,
                review_pending: false,
            });
        }
        let merge = self.merge_base(&store, branch_id, head)?;
        if merge == head {
            let done = RebaseDone {
                final_id: branch_id.expect("分支头已检查为 Some"),
                checkout_base: branch_tree.clone(),
            };
            return self
                .finish_branch_push(work, session, &shared, &store, &sandbox, done, &main_tree);
        }
        let mut commits = Vec::new();
        let mut cursor = branch_id;
        while let Some(id) = cursor {
            if Some(id) == merge {
                break;
            }
            let commit = self
                .store
                .read_commit(&store, id)?
                .ok_or_else(|| format!("会话分支提交 {} 不存在", id))?;
            cursor = commit.parent;
            commits.push(commit);
        }
        if cursor != merge {
            return Err("会话分支历史与分叉点不一致".to_string());
        }
        commits.reverse();
        if commits.is_empty() {
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed: 0,
                review_pending: false,
            });
        }
        let done = self.replay_commits(
            &store,
            &sandbox,
            session,
            branch_id,
            &branch_tree,
            head,
            head,
            &commits,
            None,
            agent,
            req,
        )?;
        self.finish_branch_push(work, session, &shared, &store, &sandbox, done, &main_tree)
    }
}
