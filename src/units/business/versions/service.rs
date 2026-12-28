//! 目的：版本化用例的产品适配层——会话/工作区只负责寻址，版本控制语义由 solomni-work crate 承担。
//! 管：把旧的产品版本入站面（work_tree + agent + session）映射成主 work / 会话 work 与上游；锚点索引与按工作树分页。
//! 不管：版本库存储、合并、冲突、上游同步（都在 solomni-work）；工作区布局（问 workspace）。
//! 联动：api.rs 的 Versions trait；policies/driver/work_tools 只经 trait 调进来；crate 的 WorkService 持全部语义。

use crate::kernel::api::path::slash;
use crate::units::business::versions::api as dw;
use crate::units::business::versions::ports::{AnchorEntry, WorkAux};
use crate::units::business::workspace::api::{Workspace, topology};
use solomni_work::WorkService;
use solomni_work::api as wa;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub(crate) mod driver;
pub(crate) mod policies;
pub(crate) mod work_tools;

const MAX_LOG_LIMIT: usize = 200;

fn all_absolute(paths: &[&std::path::Path]) -> bool {
    paths.iter().all(|p| p.is_absolute())
}

fn missing_rule(rule: &str, existing: &[String]) -> bool {
    let key = rule.trim();
    !key.is_empty() && !existing.iter().any(|s| s.trim() == key)
}

/// 目的：给 `.workignore` 相关错误补上名单文件与移除命令，避免从错误文案里猜是哪里不合法。
fn with_workignore_hint(home: &std::path::Path, error: String) -> String {
    if error.contains("过滤规则") || error.contains("过滤名单") {
        format!(
            "{error}（过滤名单：{}；可用 `solomni work ignore --op remove --patterns <规则>` 移除非法规则）",
            slash(&home.join(".workignore"))
        )
    } else {
        error
    }
}

fn asset_size_ok(size: u64) -> bool {
    size <= wa::MAX_ASSET_BYTES
}

/// 目的：产品侧版本服务——占住 Workspace 寻址面与 crate 的 WorkService。
pub struct VersionService {
    places: Arc<dyn Workspace + Send + Sync>,
    work: WorkService,
    aux: Arc<dyn WorkAux>,
    gate: Mutex<()>,
    history_views: Mutex<HistoryViews>,
}

#[derive(Default)]
struct HistoryViews {
    next: u64,
    views: std::collections::BTreeMap<String, CachedHistory>,
}

struct CachedHistory {
    work: String,
    target: String,
    head: Option<dw::CommitSummary>,
    entries: Vec<dw::WorkLogEntry>,
    page_size: usize,
}

/// 目的：某个 work 实例在本机的定位（配置目录 + 工作树根 + 所属工作区）。
struct Located {
    workspace_id: String,
    home: PathBuf,
    root: PathBuf,
}

impl VersionService {
    /// 目的：组合根注入工作区与 work 用例面。
    pub fn new(
        places: Arc<dyn Workspace + Send + Sync>,
        work: WorkService,
        aux: Arc<dyn WorkAux>,
    ) -> VersionService {
        VersionService {
            places,
            work,
            aux,
            gate: Mutex::new(()),
            history_views: Mutex::new(HistoryViews::default()),
        }
    }

    /// 目的：产品内的主 work（工作区共享区的工作树 + 工作区配置里的 .work）。
    fn primary(&self, work: &str) -> Result<Located, String> {
        if !self.places.layout_is_persistent() {
            return Err("工作区布局没有真实文件路径，无法承载 work 实例".to_string());
        }
        let top = self.places.tree_top(work)?;
        let roots = self.places.roots(&top.id, work, &[])?;
        if !all_absolute(&[&roots.workspace_root, &roots.store, &roots.shared]) {
            return Err("工作区布局没有真实绝对路径，无法初始化 work 实例".to_string());
        }
        self.work
            .init(&roots.store, &roots.shared)
            .map_err(|e| format!("初始化主 work 失败：{e}"))?;
        Ok(Located {
            workspace_id: top.id,
            home: roots.store,
            root: roots.shared,
        })
    }

    /// 目的：某棵会话树某 agent 的 work（工作树是它的私有沙箱，上游是工作区主 work）。
    fn session_work(&self, work: &str, agent: &str) -> Result<Located, String> {
        self.session_work_with_pull(work, agent, true)
    }

    fn session_work_with_pull(
        &self,
        work: &str,
        agent: &str,
        pull_if_empty: bool,
    ) -> Result<Located, String> {
        if !self.places.layout_is_persistent() {
            return Err("工作区布局没有真实文件路径，无法承载会话 work".to_string());
        }
        let top = self.places.tree_top(work)?;
        let roots = self.places.roots(&top.id, work, &[agent.to_string()])?;
        let sandbox = roots
            .agents
            .get(agent)
            .cloned()
            .ok_or_else(|| format!("工作区没有给出 agent {agent} 的沙箱路径"))?;
        if !all_absolute(&[&roots.workspace_root, &roots.store, &sandbox]) {
            return Err("会话布局没有真实绝对路径，无法初始化会话 work".to_string());
        }
        let primary_home = topology::store(&roots.workspace_root);
        let shared = roots.shared.clone();
        self.work
            .init(&primary_home, &shared)
            .map_err(|e| format!("初始化主 work 失败：{e}"))?;
        let home = topology::session_work(&roots.workspace_root, work, agent);
        self.work
            .init(&home, &sandbox)
            .map_err(|e| format!("初始化会话 work 失败：{e}"))?;
        // 过滤名单只有一份：把主 work 当前缺失的规则补进会话 work。
        let primary_rules = self
            .work
            .ignore(&primary_home, "list", &[])
            .map_err(|e| with_workignore_hint(&primary_home, e))?
            .rules;
        let session_rules = self
            .work
            .ignore(&home, "list", &[])
            .map_err(|e| with_workignore_hint(&home, e))?
            .rules;
        let missing_rules: Vec<String> = primary_rules
            .into_iter()
            .filter(|r| missing_rule(r, &session_rules))
            .collect();
        if !missing_rules.is_empty() {
            self.work
                .ignore(&home, "add", &missing_rules)
                .map_err(|e| with_workignore_hint(&primary_home, e))?;
        }
        self.work
            .set_upstream(&home, Some(&slash(&primary_home)))
            .map_err(|e| format!("设置会话 work 上游失败：{e}"))?;
        // 首次用时把上游当前头拉进会话 work（旧模型首次 work_add 检出 main 的等价动作）。
        let info = self.work.info(&home).map_err(|e| e.to_string())?;
        if pull_if_empty && info.head.is_none() && info.upstream_head.is_some() {
            self.work
                .pull(&home)
                .map_err(|e| with_workignore_hint(&home, format!("会话 work 拉取上游失败：{e}")))?;
        }
        Ok(Located {
            workspace_id: top.id,
            home,
            root: sandbox,
        })
    }

    fn workspace_dir(&self, workspace_id: &str, work: &str) -> Result<PathBuf, String> {
        let roots = self.places.roots(workspace_id, work, &[])?;
        Ok(roots.workspace_root)
    }

    fn candidate_homes(&self, work: &str) -> Result<Vec<PathBuf>, String> {
        let top = self.places.tree_top(work)?;
        let roots = self.places.roots(&top.id, work, &[])?;
        let mut homes = vec![roots.store];
        homes.extend(self.aux.session_works(&roots.workspace_root, work)?);
        Ok(homes)
    }

    fn convert_change(c: wa::Change) -> dw::Change {
        dw::Change {
            path: c.path,
            kind: match c.kind {
                wa::ChangeKind::Add => dw::ChangeKind::Add,
                wa::ChangeKind::Modify => dw::ChangeKind::Modify,
                wa::ChangeKind::Delete => dw::ChangeKind::Delete,
            },
            hash: c.hash,
        }
    }

    fn convert_changes(list: Vec<wa::Change>) -> Vec<dw::Change> {
        list.into_iter().map(Self::convert_change).collect()
    }

    fn convert_sync(report: wa::SyncReport) -> dw::SyncReport {
        dw::SyncReport {
            commit: report.commit,
            changes: Self::convert_changes(report.changes),
            unchanged: report.unchanged,
            missing: report.missing,
        }
    }

    fn convert_commit_detail(detail: wa::CommitDetail) -> dw::CommitDetail {
        dw::CommitDetail {
            id: detail.id,
            parent: detail.parent,
            author: detail.author,
            session: String::new(),
            time: detail.time,
            message: detail.message,
            changes: detail
                .changes
                .into_iter()
                .map(|c| dw::ChangeView {
                    path: c.path,
                    kind: match c.kind {
                        wa::ChangeKind::Add => dw::ChangeKind::Add,
                        wa::ChangeKind::Modify => dw::ChangeKind::Modify,
                        wa::ChangeKind::Delete => dw::ChangeKind::Delete,
                    },
                    hash: c.hash,
                    size: c.size,
                    media_type: c.media_type,
                })
                .collect(),
            changes_truncated: detail.changes_truncated,
        }
    }

    fn convert_commit_file(file: wa::CommitFileView) -> dw::CommitFileView {
        dw::CommitFileView {
            path: file.path,
            hash: file.hash,
            size: file.size,
            media_type: file.media_type,
            text: file.text,
            truncated: file.truncated,
            too_large: file.too_large,
        }
    }

    fn convert_diff(req: &dw::DiffRequest) -> wa::DiffRequest {
        wa::DiffRequest {
            scope: match req.scope {
                dw::DiffScope::Working => wa::DiffScope::Working,
                dw::DiffScope::Staged => wa::DiffScope::Staged,
                dw::DiffScope::Branch => wa::DiffScope::Branch,
                dw::DiffScope::Commit => wa::DiffScope::Commit,
            },
            paths: req.paths.clone(),
            commit: req.commit,
        }
    }

    fn convert_diff_report(report: wa::DiffReport, scope: dw::DiffScope) -> dw::DiffReport {
        dw::DiffReport {
            scope,
            entries: report
                .entries
                .into_iter()
                .map(|e| dw::DiffEntry {
                    path: e.path,
                    kind: match e.kind {
                        wa::ChangeKind::Add => dw::ChangeKind::Add,
                        wa::ChangeKind::Modify => dw::ChangeKind::Modify,
                        wa::ChangeKind::Delete => dw::ChangeKind::Delete,
                    },
                    size: e.size,
                    binary: e.binary,
                    too_large: e.too_large,
                    truncated: e.truncated,
                    diff: e.diff,
                })
                .collect(),
            total: report.total,
            truncated: report.truncated,
        }
    }

    fn now() -> i64 {
        crate::kernel::api::procs::unix_seconds()
    }

    fn history_work_label(home: &std::path::Path) -> String {
        home.parent()
            .and_then(|dir| dir.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "会话 work".to_string())
    }

    fn history_target_id(home: &std::path::Path, is_main: bool) -> String {
        if is_main {
            "main".to_string()
        } else {
            format!("work:{}", Self::history_work_label(home))
        }
    }

    fn history_home(&self, work: &str, target: &str) -> Result<(std::path::PathBuf, bool), String> {
        let homes = self.candidate_homes(work)?;
        for (i, home) in homes.into_iter().enumerate() {
            let is_main = i == 0;
            if Self::history_target_id(&home, is_main) == target {
                return Ok((home, is_main));
            }
        }
        Err("没有这个工作树：请重新选择当前会话树下的一棵树".to_string())
    }

    fn history_snapshot_from_log(
        log: wa::WorkLog,
        main_ids: &BTreeSet<u64>,
    ) -> (Option<dw::CommitSummary>, Vec<dw::WorkLogEntry>) {
        let head = log.head.map(|h| dw::CommitSummary {
            id: h.id,
            author: h.author,
            time: h.time,
            message: h.message,
        });
        let entries = log
            .commits
            .into_iter()
            .map(|c| dw::WorkLogEntry {
                id: c.id,
                parent: c.parent,
                author: c.author,
                session: String::new(),
                time: c.time,
                message: c.message,
                changes: c.changes,
                on_head: c.on_head,
                pushed: main_ids.contains(&c.id),
            })
            .collect();
        (head, entries)
    }

    fn clear_history_views(&self, work: &str) {
        if let Ok(mut cache) = self.history_views.lock() {
            cache.views.retain(|_, view| view.work != work);
        }
    }

    fn page_of(
        head: Option<dw::CommitSummary>,
        entries: &[dw::WorkLogEntry],
        page: usize,
        page_size: usize,
        view: &str,
    ) -> Result<dw::WorkHistoryPage, String> {
        let total_items = entries.len();
        let total_pages = total_items.div_ceil(page_size);
        let max_page = total_pages.max(1);
        if page > max_page {
            return Err(format!("页码超出范围：共 {total_pages} 页"));
        }
        let start = (page - 1).saturating_mul(page_size);
        let end = (start + page_size).min(total_items);
        Ok(dw::WorkHistoryPage {
            head,
            commits: entries[start..end].to_vec(),
            page,
            page_size,
            total_items,
            total_pages,
            view: view.to_string(),
        })
    }
}

impl dw::Versions for VersionService {
    fn work_add(
        &self,
        work: &str,
        agent: &str,
        _session: &str,
        paths: &[String],
    ) -> Result<dw::AddReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let sw = self.session_work(work, agent)?;
        let r = self.work.add(&sw.home, paths)?;
        Ok(dw::AddReport {
            staged: r.staged,
            deleted: r.deleted,
            unchanged: r.unchanged,
        })
    }

    fn work_commit_staged(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &dw::CommitRequest,
    ) -> Result<dw::CommitReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let _ = session;
        let sw = self.session_work(work, agent)?;
        let r = self.work.commit(
            &sw.home,
            &wa::CommitRequest {
                message: req.message.clone(),
                author: agent.to_string(),
                time: req.time,
            },
        )?;
        Ok(dw::CommitReport {
            id: r.id,
            changes: Self::convert_changes(r.changes),
        })
    }

    fn work_anchor_lines(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        lines: &[u64],
    ) -> Result<Option<u64>, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let sw = self.session_work(work, agent)?;
        let dir = self.workspace_dir(&sw.workspace_id, work)?;
        let mut anchors = self.aux.read_anchors(&dir, session)?;
        let targets: Vec<u64> = lines
            .iter()
            .copied()
            .filter(|line| !anchors.contains_key(line))
            .collect();
        if targets.is_empty() {
            return Ok(None);
        }
        let r = self.work.snapshot(
            &sw.home,
            &wa::CommitRequest {
                message: "消息锚点".to_string(),
                author: agent.to_string(),
                time: Self::now(),
            },
        )?;
        let home = slash(&sw.home);
        for line in targets {
            anchors.insert(
                line,
                AnchorEntry {
                    commit: r.id,
                    home: home.clone(),
                },
            );
        }
        self.aux.write_anchors(&dir, session, &anchors)?;
        Ok(Some(r.id))
    }

    fn work_anchor_at(&self, work: &str, session: &str, line: u64) -> Result<Option<u64>, String> {
        if !self.places.layout_is_persistent() {
            return Err("工作区布局没有真实文件路径，无法读取锚点".to_string());
        }
        let top = self.places.tree_top(work)?;
        let dir = self.workspace_dir(&top.id, work)?;
        Ok(self
            .aux
            .read_anchors(&dir, session)?
            .get(&line)
            .map(|a| a.commit))
    }

    fn work_fork(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        source_session: &str,
        line: u64,
    ) -> Result<u64, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let top = self.places.tree_top(work)?;
        let dir = self.workspace_dir(&top.id, work)?;
        let anchors = self.aux.read_anchors(&dir, source_session)?;
        let anchor = anchors
            .get(&line)
            .ok_or_else(|| format!("这条消息（行 {line}）没有锚点；等这一轮生成完成后再 fork"))?;
        let source_home = PathBuf::from(&anchor.home);
        let sw = self.session_work_with_pull(work, agent, false)?;
        self.work
            .fork_from(&source_home, &sw.home, &sw.root, anchor.commit)?;
        self.work
            .set_upstream(&sw.home, Some(&slash(&self.primary(work)?.home)))?;
        let _ = (session, &sw.workspace_id);
        Ok(anchor.commit)
    }

    fn work_push_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &dw::PushRequest,
    ) -> Result<dw::PushReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let _ = session;
        let sw = self.session_work(work, agent)?;
        let r = self.work.push(
            &sw.home,
            &wa::PushRequest {
                accept_upstream_loss: req.accept_main_loss.clone(),
            },
        )?;
        Ok(dw::PushReport {
            commit: r.upstream_head,
            changes: Self::convert_changes(r.changes),
            unpushed: r.unpushed,
        })
    }

    fn work_status(
        &self,
        work: &str,
        agent: &str,
        _session: &str,
    ) -> Result<dw::WorkStatus, String> {
        let sw = self.session_work(work, agent)?;
        let st = self.work.status(&sw.home)?;
        let external_dirty = if self.places.is_external(&sw.workspace_id) {
            let primary = self.primary(work)?;
            self.work
                .status(&primary.home)?
                .unstaged
                .into_iter()
                .map(|c| c.path)
                .collect()
        } else {
            Vec::new()
        };
        Ok(dw::WorkStatus {
            head: st.upstream_head,
            branch: st.local_head,
            ahead: st.ahead,
            behind: st.behind,
            staged: Self::convert_changes(st.staged),
            unstaged: Self::convert_changes(st.unstaged),
            untracked: st.untracked,
            rebase: st.replay.map(|r| dw::RebaseView {
                remaining: r.remaining,
                conflicts: r.conflicts,
            }),
            external_dirty,
        })
    }

    fn work_diff(
        &self,
        work: &str,
        agent: &str,
        _session: &str,
        req: &dw::DiffRequest,
    ) -> Result<dw::DiffReport, String> {
        let sw = self.session_work(work, agent)?;
        let report = self.work.diff(&sw.home, &Self::convert_diff(req))?;
        Ok(Self::convert_diff_report(report, req.scope))
    }

    fn work_pull_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        _req: &dw::PullRequest,
    ) -> Result<dw::PullReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let _ = session;
        let sw = self.session_work(work, agent)?;
        let r = self.work.pull(&sw.home)?;
        Ok(dw::PullReport {
            branch: r.local_head,
            replayed: r.replayed,
            aligned: r.aligned,
        })
    }

    fn work_push_squash(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &dw::SquashPushRequest,
    ) -> Result<dw::SquashPushReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let _ = session;
        let sw = self.session_work(work, agent)?;
        let r = self.work.push_squash(&sw.home, req)?;
        self.clear_history_views(work);
        Ok(dw::SquashPushReport {
            commit: r.upstream_head,
            folded: r.folded,
            changes: Self::convert_changes(r.changes),
        })
    }

    fn work_history_squash(
        &self,
        work: &str,
        req: &dw::HistorySquashRequest,
    ) -> Result<dw::HistorySquashReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let r = self.work.squash_history(&primary.home, req)?;
        self.clear_history_views(work);
        Ok(r)
    }

    fn work_sync(&self, work: &str, paths: &[String], time: i64) -> Result<dw::SyncReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let r = self.work.commit_working(
            &primary.home,
            paths,
            &[],
            &wa::CommitRequest {
                message: "外部工作区同步".to_string(),
                author: "external".to_string(),
                time,
            },
        )?;
        Ok(Self::convert_sync(r))
    }

    fn work_restore(
        &self,
        work: &str,
        agent: &str,
        _session: &str,
        paths: &[String],
    ) -> Result<dw::RestoreReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let sw = self.session_work(work, agent)?;
        let r = self.work.restore(&sw.home, paths)?;
        Ok(dw::RestoreReport {
            restored: r.restored,
            unchanged: r.unchanged,
        })
    }

    fn work_auto_commit(
        &self,
        work: &str,
        agent: &str,
        _session: &str,
        req: &dw::CommitRequest,
    ) -> Result<dw::SyncReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let r = self.work.commit_working(
            &primary.home,
            &req.paths,
            &req.deletes,
            &wa::CommitRequest {
                message: req.message.clone(),
                author: agent.to_string(),
                time: req.time,
            },
        )?;
        Ok(Self::convert_sync(r))
    }

    fn work_import_root(&self, work: &str, time: i64) -> Result<dw::SyncReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let r = self.work.import_root(&primary.home, time)?;
        Ok(Self::convert_sync(r))
    }

    fn work_ignore(
        &self,
        work: &str,
        op: &str,
        patterns: &[String],
    ) -> Result<dw::IgnoreReport, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let report = self.work.ignore(&primary.home, op, patterns)?;
        if op != "list" {
            for home in self.candidate_homes(work)? {
                if home == primary.home {
                    continue;
                }
                self.work.ignore(&home, op, patterns)?;
            }
        }
        Ok(dw::IgnoreReport {
            rules: report.rules,
        })
    }

    fn work_recover(&self, work: &str) -> Result<(), String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        self.work.recover(&primary.home)?;
        for home in self.candidate_homes(work)? {
            if home != primary.home {
                let _ = self.work.recover(&home);
            }
        }
        Ok(())
    }

    fn work_commit_user_file(
        &self,
        work: &str,
        path: &str,
        source: &std::path::Path,
        time: i64,
        _line: u64,
    ) -> Result<u64, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let rel = crate::kernel::api::path::clean_rel(path)?;
        if rel.contains('/') {
            return Err(format!("用户投喂只收顶层文件名：{rel}"));
        }
        let size = crate::kernel::api::fs::file_len(source)
            .map_err(|f| format!("读上传暂存文件失败 {}：{}", source.display(), f.message))?;
        if !asset_size_ok(size) {
            return Err(format!(
                "提交被拒（文件过大）：{} 字节（上限 {} 字节）",
                size,
                wa::MAX_ASSET_BYTES
            ));
        }
        self.places
            .write_work_from(&primary.workspace_id, &rel, source)?;
        let r = self.work.commit_working(
            &primary.home,
            std::slice::from_ref(&rel),
            &[],
            &wa::CommitRequest {
                message: format!("用户投喂：{rel}"),
                author: "user".to_string(),
                time,
            },
        )?;
        match r.commit {
            Some(id) => Ok(id),
            None => Ok(self.work.info(&primary.home)?.head.unwrap_or(0)),
        }
    }

    fn work_log(
        &self,
        work: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<dw::WorkLog, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        let log = self
            .work
            .log(&primary.home, limit.clamp(1, MAX_LOG_LIMIT), before)?;
        let total = log.total;
        let truncated = log.truncated;
        let main_ids: BTreeSet<u64> = log.commits.iter().map(|c| c.id).collect();
        let (head, commits) = Self::history_snapshot_from_log(log, &main_ids);
        Ok(dw::WorkLog {
            head,
            commits,
            total,
            truncated,
        })
    }

    fn work_history_targets(&self, work: &str) -> Result<Vec<dw::WorkHistoryTarget>, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let homes = self.candidate_homes(work)?;
        let mut targets = Vec::with_capacity(homes.len());
        for (i, home) in homes.iter().enumerate() {
            let is_main = i == 0;
            let log = self.work.log(home, 1, None)?;
            targets.push(dw::WorkHistoryTarget {
                id: Self::history_target_id(home, is_main),
                label: if is_main {
                    "主线".to_string()
                } else {
                    Self::history_work_label(home)
                },
                is_main,
                head: log.head.map(|h| dw::CommitSummary {
                    id: h.id,
                    author: h.author,
                    time: h.time,
                    message: h.message,
                }),
            });
        }
        Ok(targets)
    }

    fn work_history_page(
        &self,
        work: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<dw::WorkHistoryPage, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        if page == 0 {
            return Err("页码必须从 1 开始".to_string());
        }
        if page_size == 0 || page_size > 100 {
            return Err("每页条数必须在 1 到 100 之间".to_string());
        }
        if let Some(token) = view {
            let cache = self.history_views.lock().unwrap_or_else(|e| e.into_inner());
            let Some(c) = cache
                .views
                .get(token)
                .filter(|c| c.work == work && c.target == target)
            else {
                return Err("历史视图已过期，请重新打开提交历史".to_string());
            };
            if c.page_size != page_size {
                return Err("每页条数已变化，请重新打开提交历史".to_string());
            }
            return Self::page_of(c.head.clone(), &c.entries, page, page_size, token);
        }
        let (home, is_main) = self.history_home(work, target)?;
        let log = self.work.log_full(&home)?;
        let main_ids: BTreeSet<u64> = if is_main {
            log.commits.iter().map(|c| c.id).collect()
        } else {
            let primary = self.primary(work)?;
            self.work
                .log_full(&primary.home)?
                .commits
                .iter()
                .map(|c| c.id)
                .collect()
        };
        let (head, entries) = Self::history_snapshot_from_log(log, &main_ids);
        let mut cache = self.history_views.lock().unwrap_or_else(|e| e.into_inner());
        cache.next += 1;
        let token = format!("history-{}-{}", std::process::id(), cache.next);
        let page_data = Self::page_of(head.clone(), &entries, page, page_size, &token);
        cache.views.insert(
            token.clone(),
            CachedHistory {
                work: work.to_string(),
                target: target.to_string(),
                head,
                entries,
                page_size,
            },
        );
        while cache.views.len() > 8 {
            let Some(oldest) = cache.views.keys().next().cloned() else {
                break;
            };
            cache.views.remove(&oldest);
        }
        page_data
    }

    fn work_commit_view(&self, work: &str, commit: u64) -> Result<dw::CommitDetail, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        for home in self.candidate_homes(work)? {
            if let Ok(detail) = self.work.commit_view(&home, commit) {
                return Ok(Self::convert_commit_detail(detail));
            }
        }
        Err(format!("没有提交点 {commit}"))
    }

    fn work_commit_file(
        &self,
        work: &str,
        commit: u64,
        path: &str,
    ) -> Result<dw::CommitFileView, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        for home in self.candidate_homes(work)? {
            if let Ok(file) = self.work.commit_file(&home, commit, path) {
                return Ok(Self::convert_commit_file(file));
            }
        }
        Err(format!("没有提交点 {commit}"))
    }

    fn work_head(&self, work: &str) -> Result<Option<u64>, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let primary = self.primary(work)?;
        Ok(self.work.info(&primary.home)?.head)
    }

    fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &crate::units::pure::permission::api::SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let sw = self.session_work(work, agent)?;
        let svc = WorkService::with_backend(Arc::new(ScopedBackend {
            inner: self.work.backend().clone(),
            scope: scope.clone(),
        }));
        Ok(super::work_cli::execute_with(&svc, &sw.home, args))
    }
}

/// 目的：受控端点的权限壳——所有 work CLI 操作都经它转发到宿主本地后端，按该席共享区归属收口。
struct ScopedBackend {
    inner: Arc<dyn solomni_work::Backend>,
    scope: crate::units::pure::permission::api::SharedScope,
}

impl ScopedBackend {
    fn require_read(&self) -> Result<(), String> {
        if self.scope.may_read() {
            Ok(())
        } else {
            Err("读取被拒：当前会话没有共享区读取权限".to_string())
        }
    }

    fn require_commit(&self, action: &str) -> Result<(), String> {
        if self.scope.may_commit() {
            Ok(())
        } else {
            Err(format!("{action}被拒：当前会话没有共享区提交权限"))
        }
    }
}

impl solomni_work::Backend for ScopedBackend {
    fn init(
        &self,
        _home: &std::path::Path,
        _root: &std::path::Path,
    ) -> Result<wa::WorkMeta, String> {
        Err("受控端点不允许初始化 work 实例；会话 work 由产品建好".to_string())
    }

    fn load(&self, home: &std::path::Path) -> Result<wa::WorkMeta, String> {
        self.require_read()?;
        self.inner.load(home)
    }

    fn set_upstream(
        &self,
        _home: &std::path::Path,
        _upstream: Option<&str>,
    ) -> Result<wa::WorkMeta, String> {
        Err("受控端点不允许改上游；上游由产品按工作区/会话关系注入".to_string())
    }

    fn info(&self, home: &std::path::Path) -> Result<wa::WorkInfo, String> {
        self.require_read()?;
        self.inner.info(home)
    }

    fn status(&self, home: &std::path::Path) -> Result<wa::WorkStatus, String> {
        self.require_read()?;
        self.inner.status(home)
    }

    fn add(&self, home: &std::path::Path, paths: &[String]) -> Result<wa::AddReport, String> {
        self::work_tools::check_writable(&self.scope, paths, &[])?;
        self.inner.add(home, paths)
    }

    fn commit(
        &self,
        home: &std::path::Path,
        req: &wa::CommitRequest,
    ) -> Result<wa::CommitReport, String> {
        self.require_commit("提交")?;
        self.inner.commit(home, req)
    }

    fn snapshot(
        &self,
        _home: &std::path::Path,
        _req: &wa::CommitRequest,
    ) -> Result<wa::CommitReport, String> {
        Err("受控端点不提供 snapshot".to_string())
    }

    fn fork_from(
        &self,
        _source_home: &std::path::Path,
        _dest_home: &std::path::Path,
        _dest_root: &std::path::Path,
        _commit: u64,
    ) -> Result<(), String> {
        Err("受控端点不提供 fork_from".to_string())
    }

    fn commit_working(
        &self,
        home: &std::path::Path,
        paths: &[String],
        deletes: &[String],
        req: &wa::CommitRequest,
    ) -> Result<wa::SyncReport, String> {
        if paths.is_empty() && deletes.is_empty() {
            return Err(
                "受控端点要求显式路径：请用 work_add + work_commit，或给 sync 指定路径".to_string(),
            );
        }
        self::work_tools::check_writable(&self.scope, paths, deletes)?;
        self.inner.commit_working(home, paths, deletes, req)
    }

    fn import_root(&self, _home: &std::path::Path, _time: i64) -> Result<wa::SyncReport, String> {
        Err("受控端点不提供 import_root".to_string())
    }

    fn push(
        &self,
        home: &std::path::Path,
        req: &wa::PushRequest,
    ) -> Result<wa::PushReport, String> {
        self.require_commit("推送")?;
        self.inner.push(home, req)
    }

    fn pull(&self, home: &std::path::Path) -> Result<wa::PullReport, String> {
        self.require_commit("拉取")?;
        self.inner.pull(home)
    }

    fn push_squash(
        &self,
        home: &std::path::Path,
        req: &wa::SquashPushRequest,
    ) -> Result<wa::SquashPushReport, String> {
        self.require_commit("squash 推送")?;
        self.inner.push_squash(home, req)
    }

    fn squash_history(
        &self,
        _home: &std::path::Path,
        _req: &wa::HistorySquashRequest,
    ) -> Result<wa::HistorySquashReport, String> {
        Err("重建历史是用户操作，受控 agent 端点不提供".to_string())
    }

    fn log(
        &self,
        home: &std::path::Path,
        limit: usize,
        before: Option<u64>,
    ) -> Result<wa::WorkLog, String> {
        self.require_read()?;
        self.inner.log(home, limit, before)
    }

    fn log_full(&self, home: &std::path::Path) -> Result<wa::WorkLog, String> {
        self.require_read()?;
        self.inner.log_full(home)
    }

    fn commit_view(&self, home: &std::path::Path, id: u64) -> Result<wa::CommitDetail, String> {
        self.require_read()?;
        self.inner.commit_view(home, id)
    }

    fn commit_file(
        &self,
        home: &std::path::Path,
        id: u64,
        path: &str,
    ) -> Result<wa::CommitFileView, String> {
        self.require_read()?;
        self.inner.commit_file(home, id, path)
    }

    fn diff(
        &self,
        home: &std::path::Path,
        req: &wa::DiffRequest,
    ) -> Result<wa::DiffReport, String> {
        self.require_read()?;
        self.inner.diff(home, req)
    }

    fn restore(
        &self,
        home: &std::path::Path,
        paths: &[String],
    ) -> Result<wa::RestoreReport, String> {
        self.require_commit("恢复")?;
        self.inner.restore(home, paths)
    }

    fn ignore(
        &self,
        home: &std::path::Path,
        op: &str,
        patterns: &[String],
    ) -> Result<wa::IgnoreReport, String> {
        if op == "list" {
            self.require_read()?;
        } else {
            self.require_commit("改过滤规则")?;
        }
        self.inner.ignore(home, op, patterns)
    }

    fn recover(&self, home: &std::path::Path) -> Result<(), String> {
        self.require_commit("恢复")?;
        self.inner.recover(home)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::pure::permission::api::{ScopeMode, SharedScope};
    use solomni_work::Backend;

    fn scoped(scope: SharedScope) -> ScopedBackend {
        let state = crate::tests::scratch("versions-service-scoped");
        ScopedBackend {
            inner: Arc::new(solomni_work::LocalBackend::with_state_root(state)),
            scope,
        }
    }

    #[test]
    fn path_rule_size_and_clock_helpers_cover_their_boundaries() {
        let abs = std::env::current_dir().expect("cwd");
        assert!(all_absolute(&[&abs]));
        assert!(!all_absolute(&[&abs, &PathBuf::from("rel")]));
        assert!(missing_rule(" add ", &[]));
        assert!(missing_rule("a", &["b".to_string()]));
        assert!(!missing_rule(" a ", &["a".to_string()]));
        assert!(!missing_rule("  ", &[]));
        assert!(asset_size_ok(wa::MAX_ASSET_BYTES));
        assert!(!asset_size_ok(wa::MAX_ASSET_BYTES + 1));
        assert!(VersionService::now() > 1_700_000_000);
    }

    #[test]
    fn scoped_backend_rejects_stubs_and_closed_scope_writes() {
        let p = PathBuf::from("missing-scoped-home");
        let all = scoped(SharedScope::default());
        assert!(
            all.fork_from(&p, &p, &p, 1)
                .unwrap_err()
                .contains("不提供 fork_from")
        );
        assert!(
            all.import_root(&p, 0)
                .unwrap_err()
                .contains("不提供 import_root")
        );
        assert!(all.restore(&p, &[]).is_err());
        assert!(all.ignore(&p, "list", &[]).is_err());
        assert!(all.recover(&p).is_err());
        assert!(
            all.commit_working(&p, &[], &[], &wa::CommitRequest::default())
                .unwrap_err()
                .contains("显式路径")
        );
        let err = all
            .commit_working(&p, &[], &["x".to_string()], &wa::CommitRequest::default())
            .unwrap_err();
        assert!(
            !err.contains("显式路径"),
            "有 deletes 就不该被空路径短路：{err}"
        );

        let no_commit = scoped(SharedScope {
            write: ScopeMode::None,
            ..Default::default()
        });
        assert!(
            no_commit
                .require_commit("提交")
                .unwrap_err()
                .contains("提交被拒")
        );
        let no_read = scoped(SharedScope {
            read: ScopeMode::None,
            ..Default::default()
        });
        assert!(
            no_read
                .ignore(&p, "list", &[])
                .unwrap_err()
                .contains("读取被拒")
        );
    }
}
