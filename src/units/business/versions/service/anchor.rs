//! 目的：消息锚点——把会话工作副本与暂存区拍成不可变快照，记录到版本库自己的锚点表。
//! 管：`work_anchor`（建快照提交 + 暂存区副本）与 `work_anchor_at`（按行查提交号）。
//! 不管：转录行号（调用方传入；版本库不反向认识消息）、fork 建分支（下一阶段）、落盘（`ports::WorkStore`）。
//! 联动：`runtime` 在生成完成后按会话调 `work_anchor`；`work` 的 fork 用例按 `work_anchor_at` 取快照。

use super::*;
use crate::units::business::versions::domain::workstore::Anchor;

impl VersionService {
    /// 目的：给一批消息行共用同一次工作状态快照；已有锚点的行不覆盖。
    pub(super) fn work_anchor_lines(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        lines: &[u64],
    ) -> Result<Option<u64>, String> {
        self.anchor_snapshot(work, agent, session, lines, true)
    }

    fn anchor_snapshot(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        lines: &[u64],
        skip_existing: bool,
    ) -> Result<Option<u64>, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        self.ensure_branch_checked_out(&store, &sandbox, session)?;
        let mut anchors = self.store.read_anchors(&store, session)?;
        let targets: Vec<u64> = if skip_existing {
            lines
                .iter()
                .copied()
                .filter(|line| !anchors.contains_key(line))
                .collect()
        } else {
            lines.to_vec()
        };
        if targets.is_empty() {
            return Ok(None);
        }
        let (head, base) = self.branch_tree(&store, session)?;
        let mut tree = Tree::new();
        for rel in self.sandbox_files(&store, &sandbox)? {
            let scanned = self
                .store
                .scan_under(&sandbox, &rel, None)?
                .ok_or_else(|| format!("锚点扫描时文件已不存在：{}", rel))?;
            if scanned.size > self.max_asset_bytes {
                return Err(render_oversize(
                    &[(rel.clone(), scanned.size)],
                    self.max_asset_bytes,
                ));
            }
            self.store
                .ingest_under(&store, &sandbox, &rel, &scanned.hash, self.max_asset_bytes)?;
            tree.insert(rel, scanned.hash);
        }
        let plan = plan_merge(&base, &tree, &base)
            .map_err(|_| "锚点工作树快照与当前基线比较失败".to_string())?;
        let id = self.reserve_id(&store)?;
        let commit = Commit {
            id,
            parent: head,
            base: head.unwrap_or(0),
            author: agent.to_string(),
            session: session.to_string(),
            time: crate::kernel::api::procs::unix_seconds(),
            message: "消息锚点".to_string(),
            changes: plan.changes,
            tree: Some(tree),
            depth: 0,
            source: Source::Tool,
            line: CommitLine::Branch,
            sources: Vec::new(),
        };
        self.store.write_commit(&store, &commit)?;
        let stage = self.store.read_stage(&store, session)?.map(|mut stage| {
            stage.rebase = None;
            stage
        });
        for line in targets {
            anchors.insert(
                line,
                Anchor {
                    commit: id,
                    stage: stage.clone(),
                },
            );
        }
        self.store.write_anchors(&store, session, &anchors)?;
        Ok(Some(id))
    }

    /// 目的：用源会话某行锚点的新分支/检出/暂存放进新会话，原会话与 main 不动。
    pub(super) fn work_fork(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        source_session: &str,
        line: u64,
    ) -> Result<u64, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let anchors = self.store.read_anchors(&store, source_session)?;
        let anchor = anchors
            .get(&line)
            .ok_or_else(|| format!("这条消息（行 {}）没有锚点；等这一轮生成完成后再 fork", line))?;
        let commit = self
            .store
            .read_commit(&store, anchor.commit)?
            .ok_or_else(|| format!("锚点提交 {} 不存在", anchor.commit))?;
        let tree = Self::tree_of(self.store.as_ref(), &store, commit.id)?;
        self.set_line_head(
            &store,
            &Self::branch_ref(session),
            RefKind::Branch,
            Some(commit.id),
        )?;
        self.fast_forward_sandbox(&store, &sandbox, &Tree::new(), &tree)?;
        if let Some(mut stage) = anchor.stage.clone() {
            stage.base = Some(commit.id);
            stage.rebase = None;
            self.store.write_stage(&store, session, &stage)?;
        }
        Ok(commit.id)
    }

    /// 目的：查某行消息的锚点提交号；没有 = None。
    #[allow(dead_code)]
    pub(super) fn work_anchor_at(
        &self,
        work: &str,
        session: &str,
        line: u64,
    ) -> Result<Option<u64>, String> {
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        Ok(self
            .store
            .read_anchors(&store, session)?
            .get(&line)
            .map(|anchor| anchor.commit))
    }
}
