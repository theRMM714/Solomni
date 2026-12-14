//! 目的：会话分支推送用例——按分叉点三方合并、按暂存区手动解决冲突、落主线提交并快进会话分支。
//! 管：`plan_merge_resolved` 的冲突覆盖规则与 `work_push_branch` 的推送事务。
//! 不管：旧工作线 `work_push` / `plan_push`（`commit.rs`）、暂存区写入（`stage.rs`）、对象落盘（`detail/`）。
//! 联动：会话工具 `work_push` 经 `work_tools.rs` 调到本文件；分支与树原语在 `commit.rs` 与 `service.rs`。

use super::*;
use crate::units::business::versions::api::{ChangeKind, PushReport, PushRequest};
use crate::units::business::versions::domain::workstore::MergePlan;

impl VersionService {
    /// 目的：三方合并并按暂存区里的显式冲突解决结果覆盖；返回合并计划或尚未解决的冲突。
    fn plan_merge_resolved(
        base: Tree,
        mine: Tree,
        theirs: &Tree,
        stage: Option<&Stage>,
    ) -> Result<Result<MergePlan, Vec<ConflictAt>>, String> {
        let conflicts = match plan_merge(&base, &mine, theirs) {
            Ok(plan) => {
                if let Some(stage) = stage
                    && Self::staged_outside(stage, &mine, &BTreeSet::new())
                {
                    return Err(
                        "推送被拒：有未提交的暂存改动；先 work_commit，或只暂存冲突路径用于手解。"
                            .to_string(),
                    );
                }
                return Ok(Ok(plan));
            }
            Err(conflicts) => conflicts,
        };
        let Some(stage) = stage else {
            return Ok(Err(conflicts));
        };
        let conflict_paths: BTreeSet<String> = conflicts.iter().map(|c| c.path.clone()).collect();
        if Self::staged_outside(stage, &mine, &conflict_paths) {
            return Err(
                "推送被拒：非冲突路径有未提交的暂存改动；先 work_commit 或撤回，再处理冲突。"
                    .to_string(),
            );
        }
        let mut base = base;
        let mut mine = mine;
        for conflict in &conflicts {
            if !stage.resolved.contains(&conflict.path) {
                continue;
            }
            match theirs.get(&conflict.path) {
                Some(hash) => {
                    base.insert(conflict.path.clone(), hash.clone());
                }
                None => {
                    base.remove(&conflict.path);
                }
            }
            match stage.tree.get(&conflict.path) {
                Some(hash) => {
                    mine.insert(conflict.path.clone(), hash.clone());
                }
                None => {
                    mine.remove(&conflict.path);
                }
            }
        }
        Ok(plan_merge(&base, &mine, theirs))
    }

    /// 目的：推会话分支 refs/heads/<session> 的净改动到 main：按分叉点做三方合并，成功落一条主线提交并快进分支。
    pub(super) fn work_push_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PushRequest,
    ) -> Result<PushReport, String> {
        let msg = req.message.trim();
        if msg.is_empty() {
            return Err("提交说明不能为空（推送要一条主线提交的说明）".to_string());
        }
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (branch_id, mine) = self.branch_tree(&store, session)?;
        let stage = self
            .store
            .read_stage(&store, session)?
            .filter(|s| s.base == branch_id);
        if branch_id.is_none() {
            let has_staged = stage
                .as_ref()
                .is_some_and(|s| !s.tree.is_empty() || s.base.is_some());
            if has_staged {
                return Err("有未提交的暂存改动：先用 work_commit 提交会话分支".to_string());
            }
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed: 0,
            });
        }
        let (head, theirs) = self.head_tree(&store)?;
        let base = match self.merge_base(&store, branch_id, head)? {
            Some(id) => Self::tree_of(self.store.as_ref(), &store, id)?,
            None => Tree::new(),
        };
        let main_ancestors = self.head_ancestors(&store, head)?;
        let sources: Vec<u64> = self
            .head_ancestors(&store, branch_id)?
            .into_iter()
            .filter(|id| !main_ancestors.contains(id))
            .collect();
        let unpushed = sources.len();
        let plan = match Self::plan_merge_resolved(base, mine.clone(), &theirs, stage.as_ref())? {
            Ok(plan) => plan,
            Err(conflicts) => {
                let mut msg = render_push_conflicts(&conflicts);
                msg.push_str("\n手动合并这些路径后先 work_add 暂存，再重新 work_push。");
                return Err(msg);
            }
        };
        if plan.changes.is_empty() {
            self.store.write_stage(
                &store,
                session,
                &Stage {
                    base: branch_id,
                    tree: mine.clone(),
                    resolved: BTreeSet::new(),
                },
            )?;
            return Ok(PushReport {
                commit: None,
                changes: Vec::new(),
                unpushed,
            });
        }
        let mut locals: BTreeMap<String, Option<String>> = BTreeMap::new();
        for ch in &plan.changes {
            let value = match ch.kind {
                ChangeKind::Delete => None,
                ChangeKind::Add | ChangeKind::Modify => Some(ch.hash.clone()),
            };
            locals.insert(ch.path.clone(), value);
        }
        if self.places.is_external(&self.workspace_id(work)?) {
            self.reject_external_changes(&shared, &theirs, &locals)?;
        }
        for ch in &plan.changes {
            if matches!(ch.kind, ChangeKind::Add | ChangeKind::Modify) {
                self.store.stat_object(&store, &ch.hash).map_err(|e| {
                    format!("推送被拒：{} 的内容对象不在版本库里（{}）", ch.path, e)
                })?;
            }
        }
        let id = self.reserve_id(&store)?;
        let commit = Commit {
            id,
            parent: head,
            base: head.unwrap_or(0),
            author: agent.to_string(),
            session: session.to_string(),
            time: req.time,
            message: msg.to_string(),
            changes: plan.changes.clone(),
            tree: Some(plan.tree.clone()),
            depth: 0,
            source: Source::Tool,
            line: CommitLine::Main,
            sources,
            anchor: Some(CommitAnchor {
                agent: agent.to_string(),
                session: session.to_string(),
                line: req.line,
            }),
        };
        let pending = Pending::Commit {
            commit: Box::new(commit.clone()),
            index: None,
            line: CommitLine::Main,
        };
        self.store.write_pending(&store, &pending)?;
        let result =
            self.apply_commit_pending(work, &shared, &store, &commit, None, CommitLine::Main);
        self.settle(work, &shared, &store, result)?;
        self.fast_forward_sandbox(&store, &sandbox, &mine, &plan.tree)?;
        self.set_line_head(
            &store,
            &Self::branch_ref(session),
            RefKind::Branch,
            Some(id),
        )?;
        self.store.write_stage(
            &store,
            session,
            &Stage {
                base: Some(id),
                tree: plan.tree.clone(),
                resolved: BTreeSet::new(),
            },
        )?;
        Ok(PushReport {
            commit: Some(id),
            changes: plan.changes,
            unpushed: 0,
        })
    }
}
