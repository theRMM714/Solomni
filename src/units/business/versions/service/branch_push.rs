//! 目的：会话分支推送用例——逐提交 rebase 到 main 后快进，冲突暂停、暂存手解、再继续。
//! 管：`work_push_branch` 的分支判定、rebase 重放、冲突状态写入、最终主线快进与对话分支/暂存区更新。
//! 不管：旧工作线 `work_push` / `plan_push`（`commit.rs`）、暂存区写入（`stage.rs`）、对象落盘（`detail/`）。
//! 联动：会话工具 `work_push` 经 `work_tools.rs` 调到本文件；分支与树原语在 `commit.rs` 与 `service.rs`。

use super::*;
use crate::units::business::versions::api::{ChangeKind, PushReport, PushRequest};
use crate::units::business::versions::domain::workstore::{RebaseState, merge_attempt};

struct RebaseDone {
    final_id: u64,
    checkout_base: Tree,
}

impl VersionService {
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
        agent: &str,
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
                                },
                            )?;
                            self.fast_forward_sandbox(store, sandbox, &checkout_base, &partial)?;
                            let mut message = render_push_conflicts(&remaining);
                            message.push_str("\n工作副本已切到当前冲突提交的合并态；手动合并这些路径后先 work_add 暂存，再重新 work_push 继续。");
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
                sources: original.sources.clone(),
                anchor: original.anchor.clone().or_else(|| {
                    Some(CommitAnchor {
                        agent: agent.to_string(),
                        session: session.to_string(),
                        line: req.line,
                    })
                }),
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
            },
        )?;
        let pending = Pending::FastForward {
            commit: Box::new(final_commit.clone()),
        };
        self.store.write_pending(store, &pending)?;
        let result = self.apply_fast_forward(shared, store, &final_commit);
        self.settle(work, shared, store, result)?;
        self.fast_forward_sandbox(store, sandbox, &done.checkout_base, &final_tree)?;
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
            if rebase.main != head {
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
            return self
                .finish_branch_push(work, session, &shared, &store, &sandbox, done, &main_tree);
        }
        if branch_id.is_none() {
            let has_staged = stage.as_ref().is_some_and(|stage| !stage.tree.is_empty());
            if has_staged {
                return Err("有未提交的暂存改动：先用 work_commit 提交会话分支".to_string());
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
            return Err("推送被拒：有未提交的暂存改动；先 work_commit 或撤回".to_string());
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
