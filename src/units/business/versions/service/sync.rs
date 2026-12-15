//! 目的：工作区的拉取与同步用例——把已提交内容取回沙箱、接管沙箱、把外部目录导入共享区。
//! 管：work_sync、work_auto_commit、work_import_root。
//! 不管：提交怎么落盘（commit.rs）、历史与备份怎么查（history.rs / lifecycle.rs）。
//! 联动：service.rs 的底座与 shared_commit 写入路径；回执渲染在 domain::work_tools。

use super::*;
use crate::units::business::versions::api::{Change, ChangeKind, CommitRequest, SyncReport};

/// 目的：主线共享提交的来源与署名（外部同步与共享工作树自动提交共用一条写入路径）。
struct SharedMeta<'a> {
    time: i64,
    author: &'a str,
    session: &'a str,
    label: &'a str,
    source: Source,
}

/// 目的：判断沙箱相对路径是不是本工具 Windows AppContainer 的私有存量（容器的包目录：shell 的缓存与临时文件）。
/// 参数：`rel` 是 `WorkStore::list` 返回的相对路径（`/` 分隔）。
/// 返回：`AppData/Local/Packages/<容器名>/…` 或 `Packages/<容器名>/…`、且容器名以本工具容器前缀开头时为 true。
/// 约束：两段目录与容器名前缀都按 ASCII 大小写不敏感比较（Windows 路径不分大小写）；只认沙箱根的顶层这两段目录，
///   路径中段或更深层出现同名目录不算——`packages/`（NuGet）、`Packages/`（Swift）这类普通包目录照常是候选。
#[allow(dead_code)]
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
    /// 目的：共享工作树会话的自动提交——把工具写入/删除的路径或整棵共享树的一次改动记成主线提交。
    /// 约束：一次调用一条提交；`paths=None` 表示扫描共享树全部可见文件与当前主线树的差异。
    pub(super) fn work_auto_commit(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<SyncReport, String> {
        let mut paths = Vec::new();
        paths.extend(req.paths.iter().cloned());
        paths.extend(req.deletes.iter().cloned());
        let explicit = !paths.is_empty();
        if explicit {
            validate_paths(&paths)?;
        }
        self.shared_commit(
            work,
            if explicit { Some(&paths) } else { None },
            SharedMeta {
                time: req.time,
                author: agent,
                session,
                label: &req.message,
                source: Source::Tool,
            },
        )
    }

    /// 目的：外部工作区改动采纳——把磁盘与主线 head 的差异记成一条 author=external 的主线提交。
    /// 约束：paths 空 = 扫描整棵共享树；外部磁盘是真相，采纳不做冲突拦截（与自动提交同一条写入路径）。
    pub(super) fn work_sync(
        &self,
        work: &str,
        paths: &[String],
        time: i64,
    ) -> Result<SyncReport, String> {
        let explicit = !paths.is_empty();
        if explicit {
            validate_paths(paths)?;
        }
        self.shared_commit(
            work,
            if explicit { Some(paths) } else { None },
            SharedMeta {
                time,
                author: "external",
                session: "",
                label: "外部工作区同步",
                source: Source::External,
            },
        )
    }

    /// 目的：把共享区磁盘与主线 head 的差异记为一条主线提交的共同实现。
    /// 约束：调用方已校验显式路径；整树模式由本方法从可见文件与 head 取全集。
    fn shared_commit(
        &self,
        work: &str,
        paths: Option<&[String]>,
        meta: SharedMeta<'_>,
    ) -> Result<SyncReport, String> {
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
        if let Some(list) = paths {
            for p in list {
                if self.store.stat_under(&shared, p)?.is_some() {
                    disk_files.insert(p.clone());
                }
            }
        }
        let available: BTreeSet<String> = tree
            .keys()
            .cloned()
            .chain(disk_files.iter().cloned())
            .collect();
        let (want, missing) = match paths {
            Some(list) => expand_paths(list, &available),
            None => (available.iter().cloned().collect(), Vec::new()),
        };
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
            author: meta.author.to_string(),
            session: meta.session.to_string(),
            time: meta.time,
            message: format!("{}：{} 条", meta.label, changes.len()),
            changes: changes.clone(),
            tree: deltas_tree(&tree, &changes, depth),
            depth,
            source: meta.source,
            line: CommitLine::Main,
        };
        let pending = Pending::Commit {
            commit: Box::new(commit.clone()),
            line: CommitLine::Main,
        };
        self.store.write_pending(&store, &pending)?;
        let result = self.apply_commit_pending(work, &shared, &store, &commit, CommitLine::Main);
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
        let req = CommitRequest {
            paths: paths.clone(),
            deletes: Vec::new(),
            message: "导入外部工作区".to_string(),
            time,
            line: 0,
        };
        self.work_auto_commit(work, "", "", &req)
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
