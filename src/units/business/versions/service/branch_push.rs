//! 目的：会话分支推送用例——逐提交 rebase 到 main 后快进，冲突暂停、暂存手解、再继续。
//! 管：`work_push_branch` 的分支判定、rebase 重放、冲突状态写入、最终主线快进与对话分支/暂存区更新。
//! 不管：暂存区写入（`stage.rs`）、对象落盘（`detail/`）。
//! 联动：会话工具 `work_push` 经 `work_tools.rs` 调到本文件；分支与树原语在 `commit.rs` 与 `service.rs`。

use super::*;
use crate::units::business::versions::api::{
    ChangeKind, PullReport, PullRequest, PushReport, PushRequest,
};
use crate::units::business::versions::domain::workstore::{RebaseState, Resolution, merge_attempt};
use crate::units::business::workbench::api::{DiffSign, diff_text};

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

/// 目的：两棵树之间内容指纹不同（含增删）的路径，按字典序。
fn changed_paths(before: &Tree, after: &Tree) -> Vec<String> {
    let mut paths: BTreeSet<&String> = BTreeSet::new();
    paths.extend(before.keys());
    paths.extend(after.keys());
    paths
        .into_iter()
        .filter(|path| before.get(*path) != after.get(*path))
        .cloned()
        .collect()
}

/// 目的：回执渲染路径清单；超过上限截断并给总数，避免大清单撑爆回执。
fn render_path_list(paths: &[String]) -> String {
    const MAX_SHOWN: usize = 10;
    if paths.len() <= MAX_SHOWN {
        return paths.join("、");
    }
    format!("{} 等共 {} 处", paths[..MAX_SHOWN].join("、"), paths.len())
}

/// 目的：从暂存区提取手解结果：只保留已解决路径的内容指纹（缺路径 = 解决为删除）。
fn stage_resolution(stage: &Stage) -> Resolution {
    let tree = stage
        .resolved
        .iter()
        .filter_map(|path| {
            stage
                .tree
                .get(path)
                .map(|hash| (path.clone(), hash.clone()))
        })
        .collect();
    Resolution {
        resolved: stage.resolved.clone(),
        tree,
    }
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

    /// 目的：收集会话分支自分叉点以来的提交（从旧到新）；历史与分叉点不一致时报错。
    fn branch_commits(
        &self,
        store: &Path,
        branch_id: Option<u64>,
        merge: Option<u64>,
    ) -> Result<Vec<Commit>, String> {
        let mut commits = Vec::new();
        let mut cursor = branch_id;
        while let Some(id) = cursor {
            if Some(id) == merge {
                break;
            }
            let commit = self
                .store
                .read_commit(store, id)?
                .ok_or_else(|| format!("会话分支提交 {} 不存在", id))?;
            cursor = commit.parent;
            commits.push(commit);
        }
        if cursor != merge {
            return Err("会话分支历史与分叉点不一致".to_string());
        }
        commits.reverse();
        Ok(commits)
    }

    /// 目的：把提交逐条重放到新的主线头上；冲突时把会话切到暂停态并返回手解回执。
    /// 约束：手解按原始提交号套用（`resolutions`）；暂停时未重放到的提交的手解随 `RebaseState` 携带。
    #[allow(clippy::too_many_arguments)]
    fn replay_commits(
        &self,
        store: &Path,
        sandbox: &Path,
        session: &str,
        original_head: Option<u64>,
        main_head: Option<u64>,
        mut new_head: Option<u64>,
        commits: &[Commit],
        checkout_base: &Tree,
        resolutions: &BTreeMap<u64, Resolution>,
        _agent: &str,
        req: &PushRequest,
    ) -> Result<RebaseDone, String> {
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
            let resolution = resolutions.get(&original.id);
            let plan = match plan_merge(&base, &mine, &theirs) {
                Ok(plan) => plan,
                Err(conflicts) => {
                    let mut base2 = base.clone();
                    let mut mine2 = mine.clone();
                    if let Some(resolution) = resolution {
                        for conflict in &conflicts {
                            if !resolution.resolved.contains(&conflict.path) {
                                continue;
                            }
                            self.validate_resolved_conflict(
                                store,
                                &conflict.path,
                                base.get(&conflict.path),
                                theirs.get(&conflict.path),
                                resolution.tree.get(&conflict.path),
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
                            match resolution.tree.get(&conflict.path) {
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
                            let remaining_ids: Vec<u64> =
                                commits[index..].iter().map(|commit| commit.id).collect();
                            let carried: BTreeMap<u64, Resolution> = resolutions
                                .iter()
                                .filter(|(id, _)| **id != original.id && remaining_ids.contains(id))
                                .map(|(id, resolution)| (*id, resolution.clone()))
                                .collect();
                            let state = RebaseState {
                                new_head,
                                original_head,
                                main: main_head,
                                remaining: remaining_ids,
                                conflicts: remaining.iter().map(|c| c.path.clone()).collect(),
                                resolutions: carried,
                            };
                            let resolved = resolution
                                .map(|resolution| resolution.resolved.clone())
                                .unwrap_or_default();
                            self.store.write_stage(
                                store,
                                session,
                                &Stage {
                                    base: new_head,
                                    tree: partial.clone(),
                                    resolved,
                                    rebase: Some(state),
                                },
                            )?;
                            self.fast_forward_sandbox(store, sandbox, checkout_base, &partial)?;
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
            checkout_base: checkout_base.clone(),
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
        })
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
        let (head, main_tree) = self.head_tree(&store)?;
        if let Some(rebase) = stage.as_ref().and_then(|stage| stage.rebase.clone()) {
            let Some(first_stage) = stage.as_ref() else {
                return Err("rebase 冲突状态丢失了暂存区".to_string());
            };
            if branch_id != rebase.original_head {
                return Err("rebase 冲突期间会话分支头被改动；先清理冲突状态".to_string());
            }
            // 手解结果：当前冲突提交的在暂存区里，其余按原始提交号携带。
            let mut resolutions = rebase.resolutions.clone();
            if let Some(first) = rebase.remaining.first()
                && !first_stage.resolved.is_empty()
            {
                resolutions.insert(*first, stage_resolution(first_stage));
            }
            if rebase.main != head {
                let paused_tree = match rebase.main {
                    Some(id) => Self::tree_of(self.store.as_ref(), &store, id)?,
                    None => Tree::new(),
                };
                let touched: Vec<String> = rebase
                    .conflicts
                    .iter()
                    .filter(|path| paused_tree.get(*path) != main_tree.get(*path))
                    .cloned()
                    .collect();
                if touched.is_empty() {
                    // 冲突文件未被主线改动：携带手解从当前主线头重放整条分支链，
                    // 不能接旧前缀续推——那会把主线在解决期间的新内容回滚掉。
                    let merge = self.merge_base(&store, rebase.original_head, head)?;
                    let commits = self.branch_commits(&store, rebase.original_head, merge)?;
                    if commits.is_empty() {
                        return Err("会话分支历史与分叉点不一致".to_string());
                    }
                    let done = self.replay_commits(
                        &store,
                        &sandbox,
                        session,
                        rebase.original_head,
                        head,
                        head,
                        &commits,
                        &first_stage.tree,
                        &resolutions,
                        agent,
                        req,
                    )?;
                    return self.finish_branch_push(
                        work, session, &shared, &store, &sandbox, done, &main_tree,
                    );
                }
                // 冲突文件被主线改动：手解可能丢主线新内容，作废并点名改动路径。
                self.store.write_stage(
                    &store,
                    session,
                    &Stage {
                        base: branch_id,
                        tree: branch_tree.clone(),
                        resolved: BTreeSet::new(),
                        rebase: None,
                    },
                )?;
                self.cleanup_conflict_artifacts(&sandbox, session);
                let moved = changed_paths(&paused_tree, &main_tree);
                return Err(format!(
                    "main 在冲突解决期间已前进（主线改动：{}）；你的冲突文件被主线改动：{}。当前手动解决暂存已失效，请重新 work_push 处理新冲突",
                    render_path_list(&moved),
                    touched.join("、")
                ));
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
                head,
                rebase.new_head,
                &commits,
                &first_stage.tree,
                &resolutions,
                agent,
                req,
            )?;
            return self
                .finish_branch_push(work, session, &shared, &store, &sandbox, done, &main_tree);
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
                },
            )?;
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed: 0,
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
        let commits = self.branch_commits(&store, branch_id, merge)?;
        if commits.is_empty() {
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed: 0,
            });
        }
        let done = self.replay_commits(
            &store,
            &sandbox,
            session,
            branch_id,
            head,
            head,
            &commits,
            &branch_tree,
            &BTreeMap::new(),
            agent,
            req,
        )?;
        self.finish_branch_push(work, session, &shared, &store, &sandbox, done, &main_tree)
    }

    /// 目的：会话分支拉取：把分支提交逐条重放到当前 main 并移动分支引用 / 暂存 / 沙箱，**不动 main 与共享区**。
    /// 约束：冲突态拒绝（用 work_add → work_push 续做）；有未提交暂存改动拒绝（先 work_commit）；
    ///   冲突复用推送的暂停态（RebaseState），续做与校验同 work_push 口径。
    pub(super) fn work_pull_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PullRequest,
    ) -> Result<PullReport, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let stage = self.store.read_stage(&store, session)?;
        if stage.as_ref().is_some_and(|s| s.rebase.is_some()) {
            return Err("冲突态不能 pull：先 work_add 冲突路径 → work_push 续做".to_string());
        }
        let (branch_id, branch_tree) = self.branch_tree(&store, session)?;
        let Some(branch_id) = branch_id else {
            return Ok(PullReport {
                branch: None,
                replayed: 0,
                aligned: false,
            });
        };
        let (head, _main_tree) = self.head_tree(&store)?;
        if Some(branch_id) == head {
            return Ok(PullReport {
                branch: Some(branch_id),
                replayed: 0,
                aligned: true,
            });
        }
        if stage
            .as_ref()
            .filter(|s| s.base == Some(branch_id))
            .is_some_and(|s| s.tree != branch_tree)
        {
            return Err(
                "拉取被拒：有未提交的暂存改动，先 work_commit 提交会话分支再 work_pull".to_string(),
            );
        }
        let merge = self.merge_base(&store, Some(branch_id), head)?;
        if merge == head {
            return Ok(PullReport {
                branch: Some(branch_id),
                replayed: 0,
                aligned: true,
            });
        }
        let commits = self.branch_commits(&store, Some(branch_id), merge)?;
        if commits.is_empty() {
            // 分支没有自己的提交（纯落后）：快进分支到 main 头，沙箱检出主线树。
            let head_id = head.ok_or_else(|| "主线没有 head，无法快进分支".to_string())?;
            let main_tree = Self::tree_of(self.store.as_ref(), &store, head_id)?;
            self.set_line_head(
                &store,
                &Self::branch_ref(session),
                RefKind::Branch,
                Some(head_id),
            )?;
            self.store.write_stage(
                &store,
                session,
                &Stage {
                    base: Some(head_id),
                    tree: main_tree.clone(),
                    resolved: BTreeSet::new(),
                    rebase: None,
                },
            )?;
            self.fast_forward_sandbox(&store, &sandbox, &branch_tree, &main_tree)?;
            return Ok(PullReport {
                branch: Some(head_id),
                replayed: 0,
                aligned: false,
            });
        }
        let push_req = PushRequest {
            message: req.message.clone(),
            time: req.time,
            line: req.line,
            accept_main_loss: Vec::new(),
        };
        let done = self.replay_commits(
            &store,
            &sandbox,
            session,
            Some(branch_id),
            head,
            head,
            &commits,
            &branch_tree,
            &BTreeMap::new(),
            agent,
            &push_req,
        )?;
        let final_tree = Self::tree_of(self.store.as_ref(), &store, done.final_id)?;
        self.set_line_head(
            &store,
            &Self::branch_ref(session),
            RefKind::Branch,
            Some(done.final_id),
        )?;
        self.store.write_stage(
            &store,
            session,
            &Stage {
                base: Some(done.final_id),
                tree: final_tree.clone(),
                resolved: BTreeSet::new(),
                rebase: None,
            },
        )?;
        self.fast_forward_sandbox(&store, &sandbox, &done.checkout_base, &final_tree)?;
        Ok(PullReport {
            branch: Some(done.final_id),
            replayed: commits.len(),
            aligned: false,
        })
    }
}
