//! 目的：工作区的拉取与同步用例——把已提交内容取回沙箱、接管沙箱、把外部目录导入共享区。
//! 管：work_pull、work_adopt_sandbox、work_sync、work_import_root、work_sync_tracked 与过时读判断。
//! 不管：提交怎么落盘（commit.rs）、历史与备份怎么查（history.rs / lifecycle.rs）。
//! 联动：service.rs 的底座与 domain::workstore 的 pull_verdict / status_of。

use super::*;
use crate::units::business::versions::api::{
    AdoptReport, Change, ChangeKind, CommitRequest, HeldChange, PullReport, ReadQuery, ReadVerdict,
    SyncReport,
};

/// 目的：约定文档改动摘要的字符预算：超过就不给 diff，回执退回"只报路径 + 需要时重读"。
/// 约束：一次改动给几万字符的行差异，值不回它破掉的那段缓存（与过期占位符同一把尺子）。
const DOC_DIFF_MAX_CHARS: usize = 4096;

/// 目的：判断沙箱相对路径是不是本工具 Windows AppContainer 的私有存量（容器的包目录：shell 的缓存与临时文件）。
/// 参数：`rel` 是 `WorkStore::list` 返回的相对路径（`/` 分隔）。
/// 返回：`AppData/Local/Packages/<容器名>/…` 或 `Packages/<容器名>/…`、且容器名以本工具容器前缀开头时为 true。
/// 约束：两段目录与容器名前缀都按 ASCII 大小写不敏感比较（Windows 路径不分大小写）；只认沙箱根的顶层这两段目录，
///   路径中段或更深层出现同名目录不算——`packages/`（NuGet）、`Packages/`（Swift）这类普通包目录照常是候选。
fn appcontainer_ignored(rel: &str) -> bool {
    // 权威常量是 `crates/kernel/src/kernel/detail/confine/windows.rs` 的 PROFILE_PREFIX；sync.rs 跨平台编译，不能引用
    // windows 门控模块，这里是重复的字面量：改容器前缀要两处同步。
    const CONTAINER_PREFIX: &str = "Solomni.Agent.";
    // 按 / 切段逐个比 ASCII 大小写，不为每条候选路径分配一份小写副本。
    let mut segments = rel.split('/');
    let first = segments.next().unwrap_or_default();
    // 两条形状都要求容器名紧随其后一段：Packages/<容器名>/… 与 AppData/Local/Packages/<容器名>/…。
    let nested = first.eq_ignore_ascii_case("appdata")
        && segments
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("local"))
        && segments
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("packages"));
    if !first.eq_ignore_ascii_case("packages") && !nested {
        return false;
    }
    let container = segments.next();
    container
        .and_then(|name| name.get(..CONTAINER_PREFIX.len()))
        .is_some_and(|head| head.eq_ignore_ascii_case(CONTAINER_PREFIX))
}

impl VersionService {
    pub(super) fn work_pull(
        &self,
        work: &str,
        agent: &str,
        paths: &[String],
    ) -> Result<PullReport, String> {
        if paths.is_empty() {
            return Err("work_pull 要给出要拉取的路径（文件或文件夹）".to_string());
        }
        validate_paths(paths)?;
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let external = self.places.is_external(&self.workspace_id(work)?);
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (head, tree) = self.head_tree(&store)?;
        let Some(head) = head else {
            return Err("共享区还没有任何提交：没有可拉取的内容".to_string());
        };
        let available: BTreeSet<String> = tree.keys().cloned().collect();
        let (want, missing) = expand_paths(paths, &available);
        let mut index: Index = self.store.read_index(&store, agent)?;
        let mut report = PullReport {
            commit: head,
            missing,
            ..PullReport::default()
        };
        let mut index_dirty = false;
        for rel in want {
            // 逐条收敛：中途失败时，已成功的路径保留在 index 里并落盘，
            // 避免“沙箱已是新版、基线还没推进”在下次上游提交后变成伪冲突。
            let step = (|| -> Result<(), String> {
                let head_hash = tree.get(&rel).cloned().unwrap_or_default();
                if external {
                    // 磁盘是外部工作区的真相：与 head 不一致时绝不拿旧对象覆盖沙箱。
                    if self.disk_hash(&shared, &rel)?.as_deref() != Some(head_hash.as_str()) {
                        report.external.push(rel.clone());
                        return Ok(());
                    }
                }
                let local = self.store.scan_under(&sandbox, &rel, None)?;
                let local_hash = local.as_ref().map(|v| v.hash.clone());
                let base = index.get(&rel).map(String::as_str);
                match pull_verdict(base, Some(&head_hash), local_hash.as_deref()) {
                    PullVerdict::Update => {
                        self.store
                            .copy_object_to_under(&store, &head_hash, &sandbox, &rel)?;
                        index.insert(rel.clone(), head_hash);
                        report.updated.push(rel.clone());
                        index_dirty = true;
                    }
                    PullVerdict::AlreadySame => {
                        index.insert(rel.clone(), head_hash);
                        report.already.push(rel.clone());
                        index_dirty = true;
                    }
                    PullVerdict::NoChange => report.no_change.push(rel.clone()),
                    PullVerdict::LocalModified => report.local_modified.push(rel.clone()),
                    PullVerdict::LocalDeleted => report.local_deleted.push(rel.clone()),
                    PullVerdict::Occupied => report.occupied.push(rel.clone()),
                    PullVerdict::Conflict => {
                        // pull 侧能落到 Conflict 的形态：本地删了/上游改了，或两边都改了。
                        let kind = if local_hash.is_none() {
                            Conflict::DeleteVsModify
                        } else {
                            Conflict::BothModified
                        };
                        report.conflicts.push(ConflictAt {
                            path: rel.clone(),
                            kind,
                        });
                    }
                    PullVerdict::Missing => report.missing.push(rel.clone()),
                }
                Ok(())
            })();
            if let Err(e) = step {
                let written = report.updated.len() + report.already.len();
                let mut msg = format!(
                    "拉取中断：已写入/登记 {} 个路径；失败于 {}：{}",
                    written, rel, e
                );
                if index_dirty {
                    match self.store.write_index(&store, agent, &index) {
                        Ok(()) => msg.push_str("；已完成部分的基线已记录，重试同一路径即可"),
                        Err(se) => msg.push_str(&format!(
                            "；已完成部分的基线写入也失败：{}。重试 work_pull 会收敛",
                            se
                        )),
                    }
                } else {
                    msg.push_str("；还没有写入任何文件，重试同一路径即可");
                }
                return Err(msg);
            }
        }
        if let Err(e) = self.store.write_index(&store, agent, &index) {
            return Err(format!(
                "拉取已写入沙箱，但基线写入失败：{}；重试 work_pull 会收敛（已是最新的文件只更新基线）",
                e
            ));
        }
        Ok(report)
    }

    pub(super) fn work_adopt_sandbox(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        time: i64,
        line: u64,
    ) -> Result<AdoptReport, String> {
        // 外部工作区的真相是磁盘（work_sync 采纳）；沙箱副本不是它的权威版本。
        if self.places.is_external(&self.workspace_id(work)?) {
            return Ok(AdoptReport::default());
        }
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (_, tree) = self.head_tree(&store)?;
        let index: Index = self.store.read_index(&store, agent)?;
        // 候选 = 受管路径 + 沙箱里的全部文件：新增 / 修改 / 删除都在这一遍里认出来。
        let mut all: BTreeSet<String> = index.keys().cloned().collect();
        all.extend(tree.keys().cloned());
        all.extend(self.sandbox_files(&store, &sandbox)?);
        // AppContainer 私有存量不是用户内容：不进候选，也就不进 held / paths / deletes 回执；
        // 已发布进共享区的历史条目不会被自动删，要清用 work_commit 记删除再 work_push。
        all.retain(|rel| !appcontainer_ignored(rel));
        let mut paths: Vec<String> = Vec::new();
        let mut deletes: Vec<String> = Vec::new();
        let mut held: Vec<HeldChange> = Vec::new();
        for rel in all {
            let local = self.store.scan_under(&sandbox, &rel, None)?;
            let local_hash = local.as_ref().map(|v| v.hash.as_str());
            let state = status_of(
                index.get(&rel).map(String::as_str),
                tree.get(&rel).map(String::as_str),
                local_hash,
            );
            match state {
                StatusState::LocalOnly | StatusState::LocalModified => {
                    // 超大文件会让整次提交被拒：单列出来，让剩下的照常进共享区。
                    let size = self.store.stat_under(&sandbox, &rel)?.unwrap_or(0);
                    if size > self.max_asset_bytes {
                        held.push(HeldChange {
                            path: rel,
                            why: format!("超过单文件上限（{} 字节）", self.max_asset_bytes),
                        });
                        continue;
                    }
                    paths.push(rel);
                }
                StatusState::LocalDeleted => deletes.push(rel),
                StatusState::BothPresent => held.push(HeldChange {
                    path: rel,
                    why: "共享区已有这个路径、你的沙箱还没有基线：先 work_pull 再改".to_string(),
                }),
                StatusState::Conflict => held.push(HeldChange {
                    path: rel,
                    why: "共享区先改过、你的沙箱也改了：先 work_pull（冲突用 work_resolve）"
                        .to_string(),
                }),
                _ => {}
            }
        }
        if paths.is_empty() && deletes.is_empty() {
            return Ok(AdoptReport {
                commit: None,
                changed: Vec::new(),
                held,
            });
        }
        let req = CommitRequest {
            paths,
            deletes,
            message: "沙箱改动（shell / 模块工具）".to_string(),
            time,
            line,
        };
        let anchor = CommitAnchor {
            agent: agent.to_string(),
            session: session.to_string(),
            line,
        };
        // 沙箱扫描是「存档」，不是发布：候选路径的取舍仍按主副本核对，但结果只进存档线。
        let report = self.commit_locked(
            work,
            &shared,
            &store,
            &sandbox,
            agent,
            session,
            &req,
            Source::External,
            Some(anchor),
            CommitLine::Save,
        )?;
        Ok(AdoptReport {
            commit: Some(report.id),
            changed: report.changes.iter().map(|c| c.path.clone()).collect(),
            held,
        })
    }

    /// 目的：逐条判定「读过的行现在还在不在」——主副本的读对照 head 树，沙箱的读对照沙箱当前内容。
    /// 返回：与 `queries` 同序的判决；版本变了但读过的内容还在 = Shifted，内容变了 = Changed。
    /// 约束：判定失败一律按 Changed 处理（宁可供模型重读，也不供奉可能错的旧内容）。
    /// 目的：判一份约定文档（共享区主副本）相对上次记录变没变，变了给可进上下文的改动摘要。
    /// 约束：判据是**整份内容指纹**；文件不在 = `Gone`；`known` 传空串（这条还没注入过）时必然不是
    ///   `Same`，返回的就是"当前内容"，调用方据此注入开头；只有"上次正文完整未截断 + 这次也读到完整正文"
    ///   才渲染 diff——两份长度不齐的 diff 会把没读到的尾巴报成删除。摘要超过 `DOC_DIFF_MAX_CHARS` 不给，
    ///   调用方退回"只报路径"。
    pub(super) fn doc_state(
        &self,
        work: &str,
        rel: &str,
        known: &str,
        old: Option<&str>,
        cap: u64,
    ) -> Result<crate::units::business::workbench::api::DocState, String> {
        use crate::units::business::workbench::api::DocState;
        let (shared, _store) = self.work_roots(work)?;
        let Some(now) = self.store.scan_under(&shared, rel, Some(cap as usize))? else {
            return Ok(DocState::Gone);
        };
        if now.hash == known {
            return Ok(DocState::Same);
        }
        // 扫描器已按 cap 取预览并判过**整份** UTF-8：`truncated` = 文件比 cap 长，正文只到开头
        // （切在字符边界上）；`text` 为 None = 含 NUL 或不是 UTF-8，既不注入也不做 diff。
        let complete = !now.truncated;
        let new = now.text.as_deref();
        let diff = match (old.filter(|_| complete), new.filter(|_| complete)) {
            (Some(o), Some(n)) => {
                let report = crate::units::business::versions::domain::workstore::DiffReport {
                    from: "上次注入".to_string(),
                    to: "当前盘上".to_string(),
                    truncated: false,
                    entries: vec![
                        crate::units::business::versions::domain::workstore::DiffEntry {
                            path: rel.to_string(),
                            kind: ChangeKind::Modify,
                            binary: false,
                            too_large: false,
                            hunks: crate::units::business::versions::domain::workstore::diff_text(
                                o, n,
                            ),
                        },
                    ],
                };
                let text =
                    crate::units::business::versions::domain::work_tools::render_diff(&report);
                (text.chars().count() <= DOC_DIFF_MAX_CHARS).then_some(text)
            }
            _ => None,
        };
        Ok(DocState::Changed {
            sha256: now.hash,
            size: now.size,
            text: now.text,
            complete,
            diff,
        })
    }

    pub(super) fn judge_reads(
        &self,
        work: &str,
        agent: &str,
        queries: &[ReadQuery],
    ) -> Result<Vec<ReadVerdict>, String> {
        if queries.is_empty() {
            return Ok(Vec::new());
        }
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (shared, store) = self.work_roots(work)?;
        let _ = shared;
        let _lock = self.store.lock(&store)?;
        let (_head, tree) = self.head_tree(&store)?;
        // 沙箱根只在真有沙箱读时才取（没有沙箱的会话不该因为这条判定失败）。
        let mut sandbox: Option<PathBuf> = None;
        let mut out = Vec::with_capacity(queries.len());
        for q in queries {
            if q.sandbox {
                let root = match &sandbox {
                    Some(p) => p.clone(),
                    None => {
                        let p = self.agent_roots(work, agent)?.2;
                        sandbox = Some(p.clone());
                        p
                    }
                };
                let Some(now) =
                    self.store
                        .scan_under(&root, &q.path, Some(self.max_asset_bytes as usize))?
                else {
                    out.push(ReadVerdict::Changed);
                    continue;
                };
                if now.hash == q.blob {
                    out.push(ReadVerdict::SameVersion);
                    continue;
                }
                let old = self.store.read_object(&store, &q.blob).ok();
                match (old, now.text) {
                    (Some(old), Some(new)) => match String::from_utf8(old) {
                        Ok(old) => out.push(Self::verdict(&old, &new, q)),
                        // 读的时候是文本、现在读不出正文（二进制 / 太大）：按过期处理。
                        Err(_) => out.push(ReadVerdict::Changed),
                    },
                    // 旧对象缺失或现在不是文本：没法按行比，按过期处理。
                    _ => out.push(ReadVerdict::Changed),
                }
                continue;
            }
            // 路径在主副本里没了 = 读过的东西已经不在了。
            let Some(now) = tree.get(&q.path) else {
                out.push(ReadVerdict::Changed);
                continue;
            };
            // 指纹相同 = 读的就是现在的版本（文件头插一行不会走到这里，插入会改指纹，
            // 但下面的行区间比较会把"读过的行没变"判成 Shifted）。
            if *now == q.blob {
                out.push(ReadVerdict::SameVersion);
                continue;
            }
            let old = self.store.read_object(&store, &q.blob).ok();
            let new = self.store.read_object(&store, now).ok();
            match (old, new) {
                (Some(old), Some(new)) => match (String::from_utf8(old), String::from_utf8(new)) {
                    (Ok(old), Ok(new)) => {
                        out.push(Self::verdict(&old, &new, q));
                    }
                    // 非 UTF-8（二进制 / 编码坏掉）：没法按行比，按过期处理。
                    _ => out.push(ReadVerdict::Changed),
                },
                // 旧对象缺失（被 GC 或从未入库）：宁可供模型重读，不供奉可能错的旧内容。
                _ => out.push(ReadVerdict::Changed),
            }
        }
        Ok(out)
    }

    /// 目的：两版正文之间，读过的那段还在不在——还在但版本变了 = Shifted，变了 = Changed。
    fn verdict(old: &str, new: &str, q: &ReadQuery) -> ReadVerdict {
        if lines_changed(old, new, q.from, q.to) {
            ReadVerdict::Changed
        } else {
            ReadVerdict::Shifted
        }
    }

    /// 目的：把工作区磁盘与 head 的差异采纳成一条 `author=external` 的主线提交。
    /// 约束：`anchor` 是这次同步在转录上的位置——回档 / 留档按它判定这条提交在不在点之前
    ///   （没给锚的提交一律不参与选点）。
    pub(super) fn work_sync(
        &self,
        work: &str,
        paths: &[String],
        time: i64,
        anchor: CommitAnchor,
    ) -> Result<SyncReport, String> {
        if paths.is_empty() {
            return Err("work_sync 要给出要同步的路径（文件或文件夹）".to_string());
        }
        validate_paths(paths)?;
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store) = self.work_roots(work)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (head_id, tree) = self.head_tree(&store)?;
        // 文件集合 = 工作区磁盘全部文件 + 当前 head；这样“磁盘新增”和“外部删除”都能被展开。
        // 磁盘这一侧按 `.workignore` 取内容；显式点名的单个文件仍并入（规则只管“发现”，不管“点名叫”）。
        let rules = self.work_rules(&store)?;
        let mut disk_files: BTreeSet<String> = self
            .store
            .list_visible(&shared, Some(&rules))?
            .into_iter()
            .collect();
        for p in paths {
            if self.store.stat_under(&shared, p)?.is_some() {
                disk_files.insert(p.clone());
            }
        }
        let available: BTreeSet<String> = tree
            .keys()
            .cloned()
            .chain(disk_files.iter().cloned())
            .collect();
        let (want, missing) = expand_paths(paths, &available);
        let mut changes: Vec<Change> = Vec::new();
        let mut unchanged: Vec<String> = Vec::new();
        for rel in want {
            let disk = self.disk_hash(&shared, &rel)?;
            let head = tree.get(&rel).map(String::as_str);
            match (disk.as_deref(), head) {
                (None, None) => {}
                (None, Some(_)) => {
                    changes.push(Change {
                        path: rel,
                        kind: ChangeKind::Delete,
                        hash: String::new(),
                    });
                }
                (Some(d), None) => {
                    changes.push(Change {
                        path: rel,
                        kind: ChangeKind::Add,
                        hash: d.to_string(),
                    });
                }
                (Some(d), Some(h)) if d == h => unchanged.push(rel),
                (Some(d), Some(_)) => {
                    changes.push(Change {
                        path: rel,
                        kind: ChangeKind::Modify,
                        hash: d.to_string(),
                    });
                }
            }
        }
        if changes.is_empty() {
            return Ok(SyncReport {
                commit: None,
                changes,
                unchanged,
                missing,
            });
        }
        for ch in &changes {
            if matches!(ch.kind, ChangeKind::Add | ChangeKind::Modify) {
                self.store.ingest_under(
                    &store,
                    &shared,
                    &ch.path,
                    &ch.hash,
                    self.max_asset_bytes,
                )?;
            }
        }
        let id = self.reserve_id(&store)?;
        let depth = self.next_depth(&store, head_id)?;
        let commit = Commit {
            id,
            parent: head_id,
            base: head_id.unwrap_or(0),
            author: "external".to_string(),
            session: String::new(),
            time,
            message: format!("外部工作区同步：{} 条", changes.len()),
            changes: changes.clone(),
            tree: deltas_tree(&tree, &changes, depth),
            depth,
            source: Source::External,
            line: CommitLine::Main,
            sources: Vec::new(),
            anchor: Some(anchor),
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
        Ok(SyncReport {
            commit: Some(id),
            changes,
            unchanged,
            missing,
        })
    }

    pub(super) fn work_import_root(&self, work: &str, time: i64) -> Result<SyncReport, String> {
        if !self.places.is_external(&self.workspace_id(work)?) {
            return Ok(SyncReport::default());
        }
        let (shared, store) = self.work_roots(work)?;
        if self.store.head(&store)?.is_some() {
            return Ok(SyncReport::default());
        }
        let mut paths: Vec<String> = Vec::new();
        let mut total: u64 = 0;
        let rules = self.work_rules(&store)?;
        for rel in self.store.list_visible(&shared, Some(&rules))? {
            let size = self.store.stat_under(&shared, &rel)?.unwrap_or(0);
            if size > self.max_asset_bytes {
                continue;
            }
            total = total.saturating_add(size);
            paths.push(rel);
            if paths.len() >= MAX_IMPORT_FILES || total >= MAX_IMPORT_BYTES {
                break;
            }
        }
        if paths.is_empty() {
            return Ok(SyncReport::default());
        }
        // 首次导入发生在任何转录之前：行锚 0 让它永远算在回档点之前。
        self.work_sync(
            work,
            &paths,
            time,
            CommitAnchor {
                agent: String::new(),
                session: String::new(),
                line: 0,
            },
        )
    }

    pub(super) fn work_sync_tracked(
        &self,
        work: &str,
        time: i64,
        anchor: CommitAnchor,
    ) -> Result<SyncReport, String> {
        let (_, store) = self.work_roots(work)?;
        let (_, tree) = self.head_tree(&store)?;
        let paths: Vec<String> = tree.keys().cloned().collect();
        if paths.is_empty() {
            return Ok(SyncReport::default());
        }
        self.work_sync(work, &paths, time, anchor)
    }
}

#[cfg(test)]
mod tests {
    use super::appcontainer_ignored;

    /// 目的：本工具容器的两类包目录都命中，容器名前缀与目录名大小写不敏感，容器名之后任意层级都算。
    #[test]
    fn appcontainer_private_state_is_ignored() {
        for rel in [
            "AppData/Local/Packages/solomni.agent.9de7325960882cac/AC/Microsoft/PowerShell/StartupProfileData-NonInteractive",
            "AppData/Local/Packages/Solomni.Agent.9de7325960882cac/AC/Temp/x",
            "Packages/Solomni.Agent.9de7325960882cac/AC/Temp/x",
            "appdata/LOCAL/packages/SoLoMnI.aGeNt.9DE7325960882CAC/ac/temp/x",
            "Packages/Solomni.Agent.9de7325960882cac/a/b/c/d/e.txt",
        ] {
            assert!(appcontainer_ignored(rel), "该算私有存量：{}", rel);
        }
    }

    /// 目的：普通包目录（NuGet 的 packages/、Swift 的 Packages/）与别的应用包不被误伤；
    ///   只有目录名、没有本工具容器名段的路径也不算。
    #[test]
    fn ordinary_sandbox_paths_are_not_ignored() {
        for rel in [
            "packages/nuget.config",
            "Packages/Newtonsoft.Json.13.0.1/lib/net45/x.dll",
            "AppData/Local/Packages/Contoso.App_8wekyb3d8bbwe/AC/Temp/x",
            "AppData/Local/Packages/Solomni.AgentX/AC/Temp/x",
            "notes/Packages/Solomni.Agent.x/a",
            "AppData/Other/Packages/x",
            "包/Packages/说明.md",
            "src/packages/mod.rs",
            "Packages",
            "Packages/",
            "AppData/Local/Packages",
            "AppData/Local/Packages/",
        ] {
            assert!(!appcontainer_ignored(rel), "不该算私有存量：{}", rel);
        }
    }
}
