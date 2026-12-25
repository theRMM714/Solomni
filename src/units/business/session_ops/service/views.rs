//! 目的：会话中心与工作文件的视图——在世会话 × 历史的并集、继续判据、文件视图 / 上传 / 日志 / 提交与恢复。
//! 管：会话视图与存在性、继续判据、文件视图、上传、日志、提交视图与回滚恢复。
//! 不管：会话怎么建（`create.rs`）、配置怎么改（`config.rs`）、提交本身（workspace）。
//! 联动：api 层的会话与文件接口直接转发到这里。
//!   本方法族只碰 workspace / sessions / history / running 这四个字段。

use super::*;
use crate::units::business::conversation::session::api::{subtree_of, work_root};
use crate::units::business::session_ops::api::UploadTicket;

/// 目的：一次可续传上传的盘上记录（暂存目录内的 <id>.json）。
#[derive(serde::Serialize, serde::Deserialize)]
struct UploadMeta {
    upload_id: String,
    session_id: String,
    tree: String,
    name: String,
    size: u64,
}

static UPLOAD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_upload_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = UPLOAD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{nanos:x}-{:x}-{seq:x}", std::process::id())
}

fn upload_meta_path(dir: &std::path::Path, id: &str) -> std::path::PathBuf {
    dir.join(format!("{id}.json"))
}

fn upload_part_path(dir: &std::path::Path, id: &str) -> std::path::PathBuf {
    dir.join(format!("{id}.part"))
}

fn read_upload_meta(dir: &std::path::Path, id: &str) -> Result<UploadMeta, String> {
    let raw = crate::kernel::api::fs::read_string(&upload_meta_path(dir, id))
        .map_err(|f| format!("读上传会话失败：{}", f.message))?;
    let meta: UploadMeta =
        serde_json::from_str(&raw).map_err(|e| format!("上传会话记录损坏：{e}"))?;
    if meta.upload_id != id {
        return Err("上传会话记录与 id 不符".to_string());
    }
    Ok(meta)
}

fn upload_received(dir: &std::path::Path, id: &str) -> Result<u64, String> {
    crate::kernel::api::fs::file_len(&upload_part_path(dir, id))
        .map_err(|f| format!("读上传暂存文件失败：{}", f.message))
}

impl SessionOpsService {
    /// 目的：工作区清单：记录 + 挂在下面的会话树（树名 = 根会话名）。
    /// 约束：只报事实；还有树的工作区在这里照样列出（删不掉由 `remove` 自己拒）。
    pub(crate) fn workspaces(&self) -> Result<Vec<WorkspaceView>, String> {
        let mut out = Vec::new();
        for top in self.workspace.list()? {
            out.push(self.workspace_view(&top)?);
        }
        Ok(out)
    }

    /// 目的：按根解析要复用的工作区——外部根按 `by_root`（一根一工作区），无根按产品默认工作区固定 id。
    /// 约束：只报事实；None = 这个根还没有工作区（调用方据此走新建）。
    pub(crate) fn workspace_at(
        &self,
        root: Option<&std::path::Path>,
    ) -> Result<Option<WorkspaceView>, String> {
        let top = match root {
            Some(r) => self.workspace.by_root(r)?,
            None => self
                .workspace
                .top(crate::units::business::workspace::api::DEFAULT_WORKSPACE_ID)
                .ok(),
        };
        match top {
            Some(t) => Ok(Some(self.workspace_view(&t)?)),
            None => Ok(None),
        }
    }

    /// 目的：工作区共享区的本机落点路径（动作面 `reveal_workspace_root` 的寻址）。
    /// 约束：外部根失联时如实报错，不臆造路径。
    pub(crate) fn shared_root(&self, workspace: &str) -> Result<std::path::PathBuf, String> {
        self.workspace.shared_root(workspace)
    }

    /// 目的：一个工作区记录翻成界面要的样子——树清单就是目录本身。
    pub(crate) fn workspace_view(
        &self,
        top: &crate::units::business::workspace::api::WorkspaceTop,
    ) -> Result<WorkspaceView, String> {
        Ok(WorkspaceView {
            root: top.root.as_ref().map(|r| r.display().to_string()),
            id: top.id.clone(),
            name: top.name.clone(),
            trees: self.workspace.trees(&top.id).unwrap_or_default(),
            created_at: top.created_at,
            root_missing: self.workspace.root_missing(&top.id),
        })
    }

    /// 目的：会话类型表翻成界面要的样子（名字、一句说明、要不要名单与需求）。
    /// 约束：顺序照声明；要不要需求按声明里的流程（有流程才必填本次需求）；代理式（没有流程、坐核心代理席）不要名单。
    pub(crate) fn session_types(&self) -> Vec<SessionTypeView> {
        let decls = &self.decls;
        decls
            .profiles()
            .profiles
            .iter()
            .map(|p| {
                let auto = p.auto;
                SessionTypeView {
                    kind: p.id.clone(),
                    name: if p.name.trim().is_empty() {
                        p.id.clone()
                    } else {
                        p.name.clone()
                    },
                    hint: p.hint.clone(),
                    flows: false,
                    roster: !auto,
                    needs_task: false,
                    min_agents: 0,
                    agent_visible: p.agent_visible,
                }
            })
            .collect()
    }

    /// 目的：上下文「继续」是否该出现——判据只在后端（前端不按末条/类型猜）。
    /// 约束：正在跑、已归档、已停止、代理、或没有真实断点时不出现；有流程的会话有挂起卡时由卡承担。
    ///   已停止 / 已归档都是历史态，恢复入口是「启用会话」/「恢复归档」；这时的「继续」会被派发闸拒掉。
    fn continue_action(
        &self,
        turn: &Turn,
        sid: &str,
        running: bool,
        entry: Option<&HistoryView>,
        _has_pending: bool,
    ) -> Option<ContinueView> {
        let _flows = entry.is_some_and(|h| h.flows);
        let auto = entry.is_some_and(|h| h.auto);
        let run = entry.map(|h| h.run.as_str()).unwrap_or("active");
        if running || run == "archived" || run == RunState::Stopped.as_str() {
            return None;
        }
        if auto {
            return None;
        }
        // 只有「上一轮还没答完」才算断点：末条是 AI 发言时继续会撞上「请先发言再继续」。
        let user_last = matches!(turn.session(sid), Some(Session::Single(s)) if s.last_is_user());
        user_last.then(|| ContinueView {
            kind: "turn".to_string(),
            label: "继续".to_string(),
            reason: "上一轮被打断：继续会把这轮重答一遍".to_string(),
        })
    }

    /// 目的：一条会话的权威视图（启用回包 / 正在生成时附着用）：状态、运行态与上下文继续。
    pub(crate) fn session_view(
        &self,
        turn: &Turn,
        registry: &dyn Registry,
        sid: &str,
    ) -> Result<SessionView, String> {
        self.session_views(turn, registry, &self.history_list())
            .into_iter()
            .find(|v| v.sid == sid)
            .ok_or_else(|| format!("无此会话：{}", sid))
    }

    /// 目的：会话列表视图（进行中的工作）。形态取落盘 meta（单一真相，不在内存里留影子状态）。
    pub fn session_views(
        &self,
        turn: &Turn,
        registry: &dyn Registry,
        history: &[HistoryView],
    ) -> Vec<SessionView> {
        // 在表里的会话 + **正在生成的会话**（后者对象在工作线程上，但它确实存在、也确实在跑）。
        // 漏掉它们会让界面以为会话不见了。
        let running: Vec<(String, bool)> = turn
            .running_iter()
            .map(|sid| (sid.clone(), false))
            .collect();
        let running_now: std::collections::BTreeSet<String> =
            turn.running_iter().cloned().collect();
        let listed: Vec<(String, bool)> = turn
            .sessions_iter()
            .map(|(sid, _s)| (sid.clone(), false))
            .chain(running)
            .collect();
        // 思考视图按**工作根**算一次、整棵子树复用（同一条工作里所有会话共享一个档位）。
        let mut thinking_cache: BTreeMap<String, ThinkingView> = BTreeMap::new();
        listed
            .into_iter()
            .map(|(sid, done)| {
                let entry = history.iter().find(|h| h.name == sid);
                let kind = entry.map(|h| h.kind.clone()).unwrap_or_default();
                let flows = entry.is_some_and(|h| h.flows);
                let auto = entry.is_some_and(|h| h.auto);
                // 运行态取落盘事实（不在内存里留影子状态）；拿不到（生成中 / 未落盘）按正常运行。
                let run = entry
                    .map(|h| h.run.as_str())
                    .unwrap_or("active")
                    .to_string();
                // 记的档位来自落盘 meta（权威）：环境变了也要如实提示——**不拦打开**（记录是用户的）。
                let sandbox = entry
                    .map(|h| h.sandbox.clone())
                    .unwrap_or_else(crate::units::business::sandbox::api::SandboxDecl::host);
                let facts = entry.map(|h| h.facts.clone()).unwrap_or_default();
                let readiness = self.policies.readiness(&sandbox, &sandbox.target(&facts));
                let sandbox_capabilities: Vec<String> = self
                    .policies
                    .of(&sandbox.policy)
                    .map(|p| {
                        p.decl()
                            .capabilities
                            .iter()
                            .map(|c| c.id().to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                let can_update_task = false;
                // 待裁决：**判据只有队本身**（核心各关卡与工具级确认排在同一条队上）——
                // 正在生成的会话（对象在工作线程手里）照样取得到；推的卡片事件与它是同一份。
                let pending = turn.desk().peek_gate(&sid).and_then(|d| d.json());
                let running = running_now.contains(&sid);
                let continue_action =
                    self.continue_action(turn, &sid, running, entry, pending.is_some());
                // 只有持续对话的会话才有单一上下文；协作主会话由核心按次组上下文，不伪造数字。
                let context = match turn.session(&sid) {
                    Some(Session::Single(s)) => s.context_usage(),
                    None => None,
                };
                let (permission_profile, permission_label, permission_narrowed, permission_parent) =
                    match self.history.meta(&sid) {
                        Ok(m) => {
                            let parent = m.parent.as_ref().and_then(|p| {
                                self.history.meta(p).ok().and_then(|pm| {
                                    turn.permissions_for(&pm)
                                        .ok()
                                        .map(|ep| ep.profile.as_str().to_string())
                                })
                            });
                            match turn.permissions_for(&m) {
                                Ok(p) => (
                                    p.profile.as_str().to_string(),
                                    p.profile.label().to_string(),
                                    m.parent.is_some() && m.permission.narrowing.is_some(),
                                    parent,
                                ),
                                Err(_) => (String::new(), "权限不可用".to_string(), false, None),
                            }
                        }
                        Err(_) => (String::new(), String::new(), false, None),
                    };
                let shell = turn.shell_view(&sid);
                // 过期内容替换是**工作根**的会话级事实：子会话与工作根共享同一个开关与保底。
                // 约定文档名单也在这份根 meta 里（子会话沿根共享同一份名单）：一次读齐三格。
                let (context_freshness, freshness_keep_percent, context_docs) =
                    match work_root(self.history.as_ref(), &sid) {
                        Ok(root) => self
                            .history
                            .meta(&root)
                            .map(|m| {
                                (
                                    m.context_freshness,
                                    m.freshness_keep_percent,
                                    m.context_docs,
                                )
                            })
                            .unwrap_or((false, 80, Vec::new())),
                        Err(_) => (false, 80, Vec::new()),
                    };
                // 最近一次发送视图的替换统计只活在活会话里：重建后为 None，面板就不显示这一行。
                let freshness_stats = match turn.session(&sid) {
                    Some(Session::Single(s)) => s.freshness_stats(),
                    None => None,
                };
                // 累计用量是这条会话自己的账面：生成中对象在工作线程上，视图把这次生成已发生的真实调用增量叠在 meta 累计上；
                // 交回时 put_single 把增量并进 meta 并摘掉它，所以回合末不重复。
                let mut usage_totals = self
                    .history
                    .meta(&sid)
                    .map(|m| m.usage_totals)
                    .unwrap_or_default();
                usage_totals.add(turn.live_usage(&sid));
                let thinking = match work_root(self.history.as_ref(), &sid) {
                    Ok(root) => thinking_cache
                        .entry(root.clone())
                        .or_insert_with(|| self.thinking_view_for_root(registry, &root))
                        .clone(),
                    Err(_) => ThinkingView {
                        level: None,
                        default_level: None,
                        label: "未设置".to_string(),
                        options: Vec::new(),
                        note: String::new(),
                    },
                };
                // 工作树开关来自这条会话自己的 meta：不独立工作树的会话不给版本入口。
                let workspace_id = self
                    .history
                    .meta(&sid)
                    .map(|m| m.workspace.id.clone())
                    .or_else(|_| entry.and_then(|h| h.workspace.clone()).ok_or(()))
                    .unwrap_or_default();
                // 工作区的名字 / 外部根都来自**工作区记录**（一次取全，条目里不重复问）。
                let top = self.workspace.top(&workspace_id).ok();
                let workspace_name = top
                    .as_ref()
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| workspace_id.clone());
                let workspace_root = top
                    .as_ref()
                    .and_then(|t| t.root.as_ref())
                    .map(|r| r.display().to_string());
                // 记录里说"工作区已不在"，或者记录根本读不到（工作区被删）：都按"不存在"标红。
                let workspace_missing = entry.map(|h| h.workspace_missing).unwrap_or(false)
                    || (!workspace_id.is_empty() && top.is_none());
                let worktree = self.history.meta(&sid).map(|m| m.worktree).unwrap_or(true);
                let capabilities: Vec<String> = self
                    .bench_policies
                    .get(crate::units::business::workbench::api::policy_for_worktree(
                        worktree,
                    ))
                    .map(|p| p.capabilities().iter().map(|s| s.to_string()).collect())
                    .unwrap_or_default();
                SessionView {
                    running,
                    sid,
                    kind,
                    flows,
                    auto,
                    done,
                    sandbox: sandbox.policy.clone(),
                    sandbox_ready: readiness.ready(),
                    sandbox_missing: readiness.missing().iter().map(|s| s.to_string()).collect(),
                    sandbox_capabilities,
                    permission_profile,
                    permission_label,
                    thinking,
                    context_freshness,
                    freshness_keep_percent,
                    context_docs,
                    freshness_stats,
                    permission_narrowed,
                    permission_parent,
                    can_update_task,
                    run,
                    pending,
                    continue_action,
                    context,
                    usage_totals,
                    shell,
                    workspace_id,
                    workspace_name,
                    worktree,
                    workspace_root,
                    workspace_missing,
                    capabilities,
                }
            })
            .collect()
    }

    pub fn session_exists(&self, turn: &Turn, name: &str) -> bool {
        turn.holds(name)
    }
}

impl SessionOpsService {
    /// 目的：开始一次可续传上传；返回 None = 同名文件已存在且未选择覆盖。
    /// 约束：声明的大小不得超过单文件上限；暂存落在工作区的 .uploads/，不在共享区里显示。
    pub fn upload_begin(
        &mut self,
        turn: &Turn,
        sid: &str,
        name: &str,
        size: u64,
        overwrite: bool,
    ) -> Result<Option<UploadTicket>, String> {
        use crate::kernel::api::fs as kfs;
        let name = crate::units::business::workbench::api::safe_file_name(name)?;
        if !turn.holds(sid) && self.history.load(sid).is_err() {
            return Err(format!("无此会话：{}", sid));
        }
        let cap = crate::units::business::versions::api::MAX_ASSET_BYTES;
        if size > cap {
            return Err(format!("文件超过单文件上限（{} MiB）", cap / 1024 / 1024));
        }
        let work = work_root(self.history.as_ref(), sid).unwrap_or_else(|_| sid.to_string());
        let top = self.workspace.tree_top(&work)?;
        self.versions.work_recover(&work)?;
        if self.workspace.work_has(&top.id, &name) && !overwrite {
            return Ok(None);
        }
        let roots = self.workspace.roots(&top.id, &work, &[])?;
        let dir = crate::units::business::workspace::api::topology::uploads(&roots.workspace_root);
        kfs::ensure_dir(&dir).map_err(|f| format!("建上传暂存目录失败：{}", f.message))?;
        let upload_id = next_upload_id();
        let meta = UploadMeta {
            upload_id: upload_id.clone(),
            session_id: sid.to_string(),
            tree: work,
            name,
            size,
        };
        let prepared = (|| -> Result<(), String> {
            let bytes =
                serde_json::to_vec(&meta).map_err(|e| format!("上传会话元数据序列化失败：{e}"))?;
            kfs::write(
                None,
                &upload_meta_path(&dir, &upload_id),
                &bytes,
                kfs::Expect::Any,
            )
            .map_err(|f| format!("写上传会话元数据失败：{}", f.message))?;
            kfs::write(
                None,
                &upload_part_path(&dir, &upload_id),
                b"",
                kfs::Expect::Any,
            )
            .map_err(|f| format!("建上传暂存文件失败：{}", f.message))?;
            Ok(())
        })();
        if let Err(e) = prepared {
            let _ = kfs::remove_tree(&upload_meta_path(&dir, &upload_id));
            let _ = kfs::remove_tree(&upload_part_path(&dir, &upload_id));
            return Err(e);
        }
        self.uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(upload_id.clone(), dir);
        Ok(Some(UploadTicket {
            upload_id,
            received: 0,
            size,
        }))
    }

    /// 目的：按 upload_id 找上传暂存目录；内存索引未命中时扫各工作区的 .uploads（进程重启后仍可续传）。
    fn upload_dir(&self, upload_id: &str) -> Result<std::path::PathBuf, String> {
        if upload_id.is_empty()
            || !upload_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("上传会话 id 不合法".to_string());
        }
        {
            let map = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(dir) = map.get(upload_id)
                && crate::kernel::api::fs::path_is_file(&upload_meta_path(dir, upload_id))
            {
                return Ok(dir.clone());
            }
        }
        for top in self.workspace.list()? {
            let roots = self.workspace.roots(&top.id, "", &[])?;
            let dir =
                crate::units::business::workspace::api::topology::uploads(&roots.workspace_root);
            if crate::kernel::api::fs::path_is_file(&upload_meta_path(&dir, upload_id)) {
                self.uploads
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(upload_id.to_string(), dir.clone());
                return Ok(dir);
            }
        }
        Err(format!(
            "没有这个上传会话：{upload_id}（可能已结束或已放弃）"
        ))
    }

    /// 目的：查询可续传上传的当前进度。
    pub fn upload_status(&self, upload_id: &str) -> Result<UploadTicket, String> {
        let dir = self.upload_dir(upload_id)?;
        let meta = read_upload_meta(&dir, upload_id)?;
        let received = upload_received(&dir, upload_id)?;
        Ok(UploadTicket {
            upload_id: meta.upload_id,
            received,
            size: meta.size,
        })
    }

    /// 目的：按 offset 追加一个上传分片；offset 必须等于已收到字节数，内存只占这一片。
    pub fn upload_chunk(
        &mut self,
        upload_id: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<UploadTicket, String> {
        use crate::kernel::api::fs as kfs;
        let dir = self.upload_dir(upload_id)?;
        let meta = read_upload_meta(&dir, upload_id)?;
        let received = upload_received(&dir, upload_id)?;
        if offset != received {
            return Err(format!(
                "上传偏移不连续：已收到 {received} 字节，收到 offset={offset}"
            ));
        }
        let chunk_cap = crate::units::business::versions::api::CHUNK_BYTES;
        if bytes.len() as u64 > chunk_cap {
            return Err(format!(
                "单个上传分片超过上限（{} MiB）",
                chunk_cap / 1024 / 1024
            ));
        }
        let next = received
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| "上传字节数溢出".to_string())?;
        if next > meta.size {
            return Err(format!(
                "上传分片超过声明的文件大小：{next} > {}",
                meta.size
            ));
        }
        let part = upload_part_path(&dir, upload_id);
        kfs::stream_into(None, &part, true, "上传分片", |sink| {
            sink.write_all(bytes)
                .map_err(|e| kfs::Fault::new(kfs::FS_IO, format!("写上传分片失败：{e}")))
        })
        .map_err(|f| f.message)?;
        let now = upload_received(&dir, upload_id)?;
        if now != next {
            return Err(format!("上传分片写入后大小不符：{now} != {next}"));
        }
        Ok(UploadTicket {
            upload_id: meta.upload_id,
            received: now,
            size: meta.size,
        })
    }

    /// 目的：完成上传：字节齐了才流式写进共享区并做一次 user 提交；返回 false = 同名未覆盖。
    pub fn upload_finish(
        &mut self,
        turn: &Turn,
        upload_id: &str,
        name: Option<&str>,
        overwrite: bool,
    ) -> Result<bool, String> {
        use crate::kernel::api::fs as kfs;
        let dir = self.upload_dir(upload_id)?;
        let meta = read_upload_meta(&dir, upload_id)?;
        let received = upload_received(&dir, upload_id)?;
        if received != meta.size {
            return Err(format!(
                "上传还没完成：已收到 {received} / {} 字节",
                meta.size
            ));
        }
        let sid = meta.session_id.clone();
        if !turn.holds(&sid) && self.history.load(&sid).is_err() {
            return Err(format!("无此会话：{sid}"));
        }
        let final_name = match name {
            Some(n) => crate::units::business::workbench::api::safe_file_name(n)?,
            None => meta.name.clone(),
        };
        let work = meta.tree.clone();
        let top = self.workspace.tree_top(&work)?;
        self.versions.work_recover(&work)?;
        if self.workspace.work_has(&top.id, &final_name) && !overwrite {
            return Ok(false);
        }
        let line = match turn.session(&sid) {
            Some(Session::Single(s)) => s.next_line,
            None => 0,
        };
        let part = upload_part_path(&dir, upload_id);
        self.versions.work_commit_user_file(
            &work,
            &final_name,
            &part,
            crate::kernel::api::procs::unix_seconds(),
            line,
        )?;
        let _ = kfs::remove_tree(&part);
        let _ = kfs::remove_tree(&upload_meta_path(&dir, upload_id));
        self.uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(upload_id);
        Ok(true)
    }

    /// 目的：放弃一次上传并清掉暂存与元数据。
    pub fn upload_abort(&mut self, upload_id: &str) -> Result<(), String> {
        use crate::kernel::api::fs as kfs;
        let dir = self.upload_dir(upload_id)?;
        let _ = kfs::remove_tree(&upload_part_path(&dir, upload_id));
        let _ = kfs::remove_tree(&upload_meta_path(&dir, upload_id));
        self.uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(upload_id);
        Ok(())
    }

    /// 目的：本工作可引用的文件清单 + 真实根（前端 @ 菜单与「长路径缩写」用）。
    ///  名单取自会话 meta（活动会话与历史会话都以 meta.agents 为权威）；列目录的流程在 Workspace 端口，
    ///  根取自沙箱（与文件清单同源）：agents 与 roots.agents 同序同名。
    pub fn files_view(
        &self,
        turn: &Turn,
        probe: &dyn HostProbe,
        sid: &str,
    ) -> Result<FilesView, String> {
        let (meta, _) = self
            .history
            .load(sid)
            .map_err(|_| format!("无此会话：{}", sid))?;
        let names: Vec<String> = meta.agents.iter().map(|a| a.name.clone()).collect();
        // 清单按（工作区，树）问：同一工作区下的多棵树各有各的共享区与沙箱。
        let work = work_root(self.history.as_ref(), sid)?;
        let files = self.workspace.files(&meta.workspace.id, &work, &names)?;
        let usage = self.workspace.usage(&meta.workspace.id, &work, &names)?;
        let roster = self.modules.roster();
        let sandboxes = turn.sandboxes(probe, &meta, &roster)?;
        let mut agents: Vec<FilesAgentView> = Vec::new();
        let mut agent_roots: Vec<FilesAgentRootView> = Vec::new();
        for a in &meta.agents {
            agents.push(FilesAgentView {
                name: a.name.clone(),
                files: files.agents.get(&a.name).cloned().unwrap_or_default(),
            });
            agent_roots.push(FilesAgentRootView {
                name: a.name.clone(),
                root: sandboxes
                    .for_agent(&a.name)
                    .map(|s| crate::kernel::api::path::slash(&s.private))
                    .unwrap_or_default(),
            });
        }
        Ok(FilesView {
            work: files.work,
            agents,
            roots: FilesRootsView {
                work: crate::kernel::api::path::slash(&sandboxes.shared),
                agents: agent_roots,
            },
            usage,
        })
    }

    /// 目的：版本写动作与工作区版本状态的前提——这条会话要有独立工作树。
    /// 约束：只读提交历史不走这里（见 `work_history_root`）：plain 共享区的自动提交 main 同样有历史。
    fn versioned_work_root(&self, sid: &str) -> Result<String, String> {
        let meta = self.history.meta(sid)?;
        let policy = crate::units::business::workbench::api::policy_for_worktree(meta.worktree);
        if !crate::units::business::workbench::api::supports_versions(
            self.bench_policies.as_ref(),
            policy,
        ) {
            return Err(format!(
                "这个会话没有独立工作树（{}）：版本写动作与工作区版本状态不成立；共享区直接改文件即可（提交历史可只读查看）",
                policy
            ));
        }
        work_root(self.history.as_ref(), sid)
    }

    /// 目的：提交历史（只读）的根：不要求独立工作树；plain 的共享区自动提交 main 也能读。
    fn work_history_root(&self, sid: &str) -> Result<String, String> {
        work_root(self.history.as_ref(), sid)
    }

    /// 目的：提交历史（只读）：工作根从会话的 meta 上溯；列表与当前 head 一起给。
    pub fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<crate::units::business::versions::api::WorkLog, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_log(&work, limit, before)
    }

    /// 目的：提交历史的页码页；不带 view 建立新快照，之后在同一视图里翻页。
    pub fn work_history_targets(
        &self,
        sid: &str,
    ) -> Result<Vec<crate::units::business::versions::api::WorkHistoryTarget>, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_history_targets(&work)
    }

    /// 目的：提交历史的页码页；不带 view 建立所选工作树的新快照，之后在同一视图里翻页。
    pub fn work_history_page(
        &self,
        sid: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkHistoryPage, String> {
        let work = self.work_history_root(sid)?;
        self.versions
            .work_history_page(&work, target, page, page_size, view)
    }

    /// 目的：用户重建工作区主 work 当前历史的一个提交；整棵树生成中拒绝。
    pub fn work_history_squash(
        &self,
        turn: &Turn,
        work: &str,
        req: &crate::units::business::versions::api::HistorySquashRequest,
    ) -> Result<crate::units::business::versions::api::HistorySquashReport, String> {
        self.refuse_running(turn, work)?;
        self.versions.work_history_squash(work, req)
    }

    /// 目的：一条提交的详情（只读）。
    pub fn work_commit_view(
        &self,
        sid: &str,
        commit: u64,
    ) -> Result<crate::units::business::versions::api::CommitDetail, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_commit_view(&work, commit)
    }

    /// 目的：一条提交里某个文件的内容预览（只读）。
    pub fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<crate::units::business::versions::api::CommitFileView, String> {
        let work = self.work_history_root(sid)?;
        self.versions.work_commit_file(&work, commit, path)
    }

    /// 目的：解析要操作的 agent：点名必须在名单里；省略 = 名单第一个。
    fn session_agent(&self, sid: &str, agent: Option<&str>) -> Result<String, String> {
        let meta = self.history.meta(sid)?;
        match agent {
            Some(a) if meta.agents.iter().any(|m| m.name == a) => Ok(a.to_string()),
            Some(a) => Err(format!(
                "agent {} 不在这条会话的名单里（{}）",
                a,
                meta.agents
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            )),
            None => meta
                .agents
                .first()
                .map(|m| m.name.clone())
                .ok_or_else(|| "这条会话没有 agent：无法寻址沙箱".to_string()),
        }
    }

    /// 目的：人的写版本动作在整棵工作树生成中拒绝（同 set_thinking 口径）。
    fn refuse_running(&self, turn: &Turn, root: &str) -> Result<(), String> {
        for s in subtree_of(self.history.as_ref(), root) {
            if turn.is_running(&s) {
                return Err(Turn::running_refusal(&s));
            }
        }
        Ok(())
    }

    /// 目的：work_status（只读）：会话工作副本的四参照状态。
    pub fn work_status(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkStatus, String> {
        let work = self.versioned_work_root(sid)?;
        let agent = self.session_agent(sid, agent)?;
        self.versions.work_status(&work, &agent, sid)
    }

    /// 目的：work_diff（只读）：四个范围的文件级差异。
    pub fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &crate::units::business::versions::api::DiffRequest,
    ) -> Result<crate::units::business::versions::api::DiffReport, String> {
        let work = self.versioned_work_root(sid)?;
        let agent = self.session_agent(sid, agent)?;
        self.versions.work_diff(&work, &agent, sid, req)
    }

    /// 目的：work_pull：分支重放到最新主线，不发布；生成中拒绝。
    pub fn work_pull(
        &self,
        turn: &Turn,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::PullReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        let agent = self.session_agent(sid, agent)?;
        let req = crate::units::business::versions::api::PullRequest {
            message: String::new(),
            time: crate::kernel::api::procs::unix_seconds(),
            line: 0,
        };
        self.versions.work_pull_branch(&work, &agent, sid, &req)
    }

    /// 目的：work_sync：采纳外部改动成主线提交；生成中拒绝。
    pub fn work_sync(
        &self,
        turn: &Turn,
        sid: &str,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::SyncReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        self.versions
            .work_sync(&work, paths, crate::kernel::api::procs::unix_seconds())
    }

    /// 目的：work_add：把工作副本路径加入暂存区；生成中拒绝。
    pub fn work_add(
        &self,
        turn: &Turn,
        sid: &str,
        agent: Option<&str>,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::AddReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        let agent = self.session_agent(sid, agent)?;
        self.versions.work_add(&work, &agent, sid, paths)
    }

    /// 目的：work_commit：把暂存区提交到会话分支；生成中拒绝。
    pub fn work_commit_staged(
        &self,
        turn: &Turn,
        sid: &str,
        agent: Option<&str>,
        message: &str,
    ) -> Result<crate::units::business::versions::api::CommitReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        let agent = self.session_agent(sid, agent)?;
        let req = crate::units::business::versions::api::CommitRequest {
            paths: Vec::new(),
            deletes: Vec::new(),
            message: message.to_string(),
            time: crate::kernel::api::procs::unix_seconds(),
            line: 0,
        };
        self.versions.work_commit_staged(&work, &agent, sid, &req)
    }

    /// 目的：work_push：把会话分支的提交推送进主线；生成中拒绝。
    pub fn work_push_branch(
        &self,
        turn: &Turn,
        sid: &str,
        agent: Option<&str>,
        accept_main_loss: &[String],
    ) -> Result<crate::units::business::versions::api::PushReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        let agent = self.session_agent(sid, agent)?;
        let req = crate::units::business::versions::api::PushRequest {
            message: String::new(),
            time: crate::kernel::api::procs::unix_seconds(),
            line: 0,
            accept_main_loss: accept_main_loss.to_vec(),
        };
        self.versions.work_push_branch(&work, &agent, sid, &req)
    }

    /// 目的：work_ignore：读 / 改共享区过滤名单；生成中拒绝。
    pub fn work_ignore(
        &self,
        turn: &Turn,
        sid: &str,
        op: &str,
        patterns: &[String],
    ) -> Result<crate::units::business::versions::api::IgnoreReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        self.versions.work_ignore(&work, op, patterns)
    }

    /// 目的：work_restore：按路径丢弃工作副本未提交改动；生成中拒绝。
    pub fn work_restore(
        &self,
        turn: &Turn,
        sid: &str,
        agent: Option<&str>,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::RestoreReport, String> {
        let work = self.versioned_work_root(sid)?;
        self.refuse_running(turn, &work)?;
        let agent = self.session_agent(sid, agent)?;
        self.versions.work_restore(&work, &agent, sid, paths)
    }
}

impl SessionOpsService {
    /// 目的：历史列表：**树序**（每个父会话紧跟它的子会话）——侧栏据此缩进，
    ///  顺序与缩进同源，不会再出现"子会话排到父会话上面"的错位（见 session-model.md 一）。
    ///  读盘失败如实记日志，返回空表。
    pub(super) fn history_list(&self) -> Vec<HistoryView> {
        match self.history.list() {
            Ok(v) => crate::units::business::conversation::session::api::tree_order(v),
            Err(e) => {
                self.log
                    .error("session_ops::history_list", &format!("会话列表失败：{}", e));
                Vec::new()
            }
        }
    }

    /// 目的：事件落盘；失败如实告知（追加一条警告事件），不静默丢历史。
    pub(super) fn record_events(&self, sid: &str, events: &mut Vec<SessionEvent>) {
        crate::units::business::conversation::session::api::record_events(
            self.history.as_ref(),
            self.log.as_ref(),
            sid,
            events,
        );
    }

    /// 目的：打开历史会话：返回元信息与事件流（只读回放；是否续跑由用户点「继续」授权）。
    ///  回放按流水还原会话内容。
    pub(super) fn history_open(
        &self,
        sid: &str,
    ) -> Result<(SessionMeta, Vec<serde_json::Value>), String> {
        let (meta, content) = self.history.load(sid)?;
        Ok((meta, content.folded_away().to_events()))
    }
}
