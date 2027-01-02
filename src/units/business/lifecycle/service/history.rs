//! 目的：历史与删除收尾——历史列出 / 打开 / 删除，以及"先停 guest、再删目录、最后后台撤权"的收尾对象。
//! 管：什么时候删、删什么顺序（落盘机制在 session 的 HistoryStore 端口后面）。
//! 不管：事件收编与增量落盘（runtime 的 record_events / Persister）；会话对象怎么建（session 的 domain）。
//! 联动：runtime 的删除入口依次调 `delete_plan`（调用方线程读盘）→ `delete_detach`（核心线程内存账）→ `delete_tail`（调用方线程收尾）；`Turn` 由调用方按形参传入，本单元不持第二份。
use super::*;

/// 目的：按租约撤围栏授权的回调——由核心把 `Executor::release_by_lease` 包成闭包注入，测试可直接换成记录型替身。
pub(crate) type ReleaseByLease = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// 目的：删除收尾里的围栏撤权段：租约清单 + 撤销回调 + 失败日志。
/// 约束：在调用方线程上**只起线程**；真正撤权在后台跑，进程退出时线程被杀留下的无归属条目由启动对账回收。
pub(crate) struct FenceRelease {
    leases: Vec<String>,
    release: ReleaseByLease,
    log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
}

impl FenceRelease {
    /// 目的：起后台线程按租约逐个撤权；线程起不来就同步兜底，不能把撤权丢掉。
    pub(crate) fn spawn(self) {
        if self.leases.is_empty() {
            return;
        }
        let leases = self.leases;
        let release = Arc::clone(&self.release);
        let log = Arc::clone(&self.log);
        let worker = {
            let leases = leases.clone();
            let release = Arc::clone(&release);
            let log = Arc::clone(&log);
            move || {
                for lease in leases {
                    if let Err(e) = release(&lease) {
                        log.warn(
                            "lifecycle::release_fences",
                            &format!("按会话撤销围栏授权未完成（{}）：{}", lease, e),
                        );
                    }
                }
            }
        };
        match std::thread::Builder::new()
            .name("fence-release".to_string())
            .spawn(worker)
        {
            Ok(_) => {}
            Err(e) => {
                log.warn(
                    "lifecycle::release_fences",
                    &format!("后台撤权线程起不来，改为同步撤权：{}", e),
                );
                for lease in &leases {
                    if let Err(e) = release(lease) {
                        log.warn(
                            "lifecycle::release_fences",
                            &format!("按会话撤销围栏授权未完成（{}）：{}", lease, e),
                        );
                    }
                }
            }
        }
    }
}

/// 目的：删除会话的收尾——**先停 guest，再删会话目录，最后把撤权甩到后台**。
/// 约束：在调用方线程上执行；Windows 上 guest / 共享进程可能还占着会话目录里的文件，顺序反过来会 sharing violation。
///   先删目录让产品根内的授权自动走「路径不在 → 只销账」快分支；外部根的递归撤权不占用户等待路径。
/// 目的：会话树随会话消失时的落点清理——只撤这棵树的目录。
/// 约束：工作区是独立实体：空工作区留在清单里（Web 侧栏给空工作区留「+ 开会话」入口），
///   删除工作区只走显式动作 `delete_workspace` / CLI `workspace delete`。
/// 约束：只删产品自己建的目录（外部共享区与外部根从不碰）；失败只记日志，不影响会话已删除的事实。
struct TreeLayout {
    workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
    id: String,
    tree: String,
    agents: Vec<String>,
    log: Arc<dyn Log + Send + Sync>,
}

impl TreeLayout {
    /// 目的：只删树：撤这棵树的目录与各 agent 沙箱，不碰工作区记录与版本库。
    fn run(&self) {
        if let Err(e) = self
            .workspace
            .discard_layout(&self.id, &self.tree, &self.agents)
        {
            self.log.warn(
                "lifecycle::delete_tree",
                &format!("撤会话树目录未完成（{}）：{}", self.tree, e),
            );
        }
    }
}

impl DeletePlan {
    /// 目的：这次删除覆盖的会话（父在前、子在后）——事件台删除后按它清尾巴。
    pub(crate) fn subtree(&self) -> &[String] {
        &self.subtree
    }
}

/// 目的：删除的**只读计划**——读盘、算子树与收尾要的目录/树信息，不碰 `Turn`。
/// 约束：由调用方线程执行（慢也不占核心队列）；核心只拿它做内存里的复核与摘除。
#[derive(Clone)]
pub(crate) struct DeletePlan {
    /// 要删的会话名（回执判据）。
    target: String,
    /// 整棵子树（父在前、子在后）。
    subtree: Vec<String>,
    /// 虚拟机档要销毁的 guest 租约（已去重）。
    guest_leases: Vec<String>,
    /// 待删目录（已按**先子后父**排好）。
    dirs: Vec<String>,
    /// 会话树的落点清理（顶层会话才有）。
    layout: Option<LayoutPlan>,
    /// 是否在盘上（false = 本来就不存在：只清内存，不撤租约、不撤围栏）。
    from_disk: bool,
}

/// 目的：删掉一棵会话树时要撤的目录信息（工作区 id + 树名 + 各 agent 名）。
#[derive(Clone)]
struct LayoutPlan {
    workspace: String,
    tree: String,
    agents: Vec<String>,
}

/// 目的：墓碑旁的续删账——进程中途死掉后，重启时凭它把没做完的收尾补上。
#[derive(serde::Serialize, serde::Deserialize)]
struct RetireNote {
    layout: Option<RetireLayout>,
    #[serde(default)]
    subtree: Vec<String>,
    #[serde(default)]
    guest_leases: Vec<String>,
}

/// 目的：续删账里的撤树信息。
#[derive(serde::Serialize, serde::Deserialize)]
struct RetireLayout {
    workspace: String,
    tree: String,
    agents: Vec<String>,
}

pub(crate) struct SessionDelete {
    stop: crate::units::business::vm::api::GuestStop,
    history: Arc<dyn History + Send + Sync>,
    /// 待删目录（已按**先子后父**排好）。
    dirs: Vec<String>,
    /// 调用方要的“目标会话是否真的删掉了”。
    target: String,
    /// 围栏撤权段；没有租约或测试替身不需要时为 None。
    fences: Option<FenceRelease>,
    /// 会话树的落点清理；子会话删除不动布局（树随根会话走），所以可能为 None。
    layout: Option<TreeLayout>,
    /// 墓碑句柄：顶层会话目录已改名进回收区，收尾只需删这一个条目（整棵子树都在里面）。
    retired: Option<String>,
    /// 删除阶段计时日志（`lifecycle::delete_timing`）的落点。
    log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
}

impl SessionDelete {
    /// 目的：测试用构造：带一个可观察的撤权回调，钉住「后台执行、目录已删、失败也撤」三条契约。
    #[cfg(test)]
    pub(crate) fn for_test_with_fences(
        stop: crate::units::business::vm::api::GuestStop,
        history: Arc<dyn History + Send + Sync>,
        dirs: Vec<String>,
        target: String,
        leases: Vec<String>,
        release: ReleaseByLease,
        log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    ) -> SessionDelete {
        let timing_log = Arc::clone(&log);
        SessionDelete {
            stop,
            history,
            dirs,
            target,
            fences: Some(FenceRelease {
                leases,
                release,
                log,
            }),
            layout: None,
            retired: None,
            log: timing_log,
        }
    }

    pub(crate) fn run(self) -> Result<bool, String> {
        let started = std::time::Instant::now();
        let SessionDelete {
            stop,
            history,
            dirs,
            target,
            fences,
            layout,
            retired,
            log,
        } = self;
        let t = std::time::Instant::now();
        stop.run();
        let stop_ms = t.elapsed().as_millis();
        let mut result = Ok(false);
        let t = std::time::Instant::now();
        if let Some(handle) = retired {
            // 墓碑：整个顶层会话目录已经改名进回收区，删这一个条目就是整棵子树。
            match history.drop_retired(&handle) {
                Ok(ok) => result = Ok(ok),
                Err(e) => result = Err(e),
            }
        } else {
            for sid in dirs {
                match history.delete(&sid) {
                    Ok(ok) => {
                        if sid == target {
                            result = Ok(ok);
                        }
                    }
                    Err(e) => {
                        // 保留原有的逐目录早退：删到一半失败就停，但撤权仍要执行。
                        result = Err(e);
                        break;
                    }
                }
            }
        }
        let drop_ms = t.elapsed().as_millis();
        // 会话目录删完再动树：先删树会让仍在落盘的会话目录变成孤儿。
        let t = std::time::Instant::now();
        if let Some(layout) = layout {
            layout.run();
        }
        let layout_ms = t.elapsed().as_millis();
        let t = std::time::Instant::now();
        if let Some(fences) = fences {
            fences.spawn();
        }
        let fences_ms = t.elapsed().as_millis();
        log.info(
            "lifecycle::delete_timing",
            &format!(
                "删除收尾 {}：停 guest={}ms 删条目={}ms 撤树={}ms 起撤权={}ms 共={}ms",
                target,
                stop_ms,
                drop_ms,
                layout_ms,
                fences_ms,
                started.elapsed().as_millis()
            ),
        );
        result
    }
}

impl Lifecycle {
    /// 目的：历史列表：**树序**（每个父会话紧跟它的子会话）——侧栏据此缩进，
    ///  顺序与缩进同源，不会再出现"子会话排到父会话上面"的错位（见 session-model.md 一）。
    ///  读盘失败如实记日志，返回空表。
    pub fn history_list(&self) -> Vec<HistoryView> {
        match self.history.list() {
            Ok(v) => tree_order(v),
            Err(e) => {
                self.log
                    .error("lifecycle::history_list", &format!("会话列表失败：{}", e));
                Vec::new()
            }
        }
    }

    /// 目的：会话域一次加载的共享不可变快照（列表 / 损坏 / 按名记录同源），读盘在调用线程。
    pub fn history_snapshot(&self) -> Result<Arc<HistorySnapshot>, String> {
        self.history.snapshot()
    }

    /// 目的：打开历史会话：返回元信息与事件流（只读回放；是否续跑由用户点「继续」授权）。
    ///  回放按流水还原会话内容。
    pub fn history_open(
        &self,
        name: &str,
    ) -> Result<(SessionMeta, Vec<serde_json::Value>), String> {
        let (meta, content) = self.history.load(name)?;
        Ok((meta, content.folded_away().to_events()))
    }

    /// 目的：只读一条会话的元信息（不读整份流水）——代理观察等调用线程查询用。
    pub fn history_meta(&self, name: &str) -> Result<SessionMeta, String> {
        self.history.meta(name)
    }

    /// 目的：一个会话工作根下的整棵子树 id（代理归档/恢复在调用线程枚举）。
    pub fn history_subtree(&self, root: &str) -> Vec<String> {
        subtree_of(self.history.as_ref(), root)
    }

    /// 目的：写回一条会话的元信息（代理归档/恢复在调用线程落盘；调用方先占住会话防生成插入）。
    pub fn history_save_meta(&self, meta: &SessionMeta) -> Result<(), String> {
        self.history.save_meta(meta)
    }

    /// 目的：删除会话（含它的整棵子树）——**纯读盘的计划**（可在调用方线程算，不占核心）。
    /// 约束：口径见 docs/session/session-model.md 七——**子会话不允许单独删**（它由核心按节点派生，删父会话会一起删掉）；
    ///   **删父带子**按 meta.parent 收集整棵子树；移出内存等核心内存账在 [`delete_detach`]。
    ///   内部的 session::History::delete（纯存储）不受影响——系统路径还需要它。
    pub(crate) fn delete_plan(&self, name: &str) -> Result<DeletePlan, String> {
        // 不是落盘会话（或已不存在）：只清内存，目录交给收尾层如实回 false。
        let Ok((meta, _)) = self.history.load(name) else {
            return Ok(DeletePlan {
                target: name.to_string(),
                subtree: vec![name.to_string()],
                guest_leases: Vec::new(),
                dirs: vec![name.to_string()],
                layout: None,
                from_disk: false,
            });
        };
        // 子会话由核心管理，不允许用户单独删。
        if let Some(parent) = meta.parent.clone() {
            return Err(format!(
                "会话 {} 是核心管理的子会话（父会话 {}）：删父会话会一起删掉它，不能单独删",
                name, parent
            ));
        }
        let subtree = subtree_of(self.history.as_ref(), name);
        // 虚拟机档的租约交给调用方销毁（guest 关机要等它落盘，别占核心线程）。
        // 共享 guest：按作用域租约去重（协作子会话 / proxy 子树共用一台）。
        let mut guest_leases: Vec<String> = Vec::new();
        for sid in &subtree {
            let Ok(meta) = self.history.meta(sid) else {
                continue;
            };
            if let Ok(Some((lease, _))) = guest_scope(self.history.as_ref(), &meta)
                && !guest_leases.iter().any(|l| l == &lease)
            {
                guest_leases.push(lease);
            }
        }
        // 目录按后序删：先子后父；父目录被删时，落在它内部的子会话目录一起消失。
        let dirs: Vec<String> = subtree.iter().rev().cloned().collect();
        // 树随根会话走：删的是根会话时，把这棵树的目录一起撤掉（工作区是独立实体，不在这里回收）。
        let layout = meta.parent.is_none().then(|| {
            let mut agents: Vec<String> = Vec::new();
            for sid in &subtree {
                if let Ok(m) = self.history.meta(sid) {
                    for a in &m.agents {
                        if !agents.iter().any(|x| x == &a.name) {
                            agents.push(a.name.clone());
                        }
                    }
                }
            }
            LayoutPlan {
                workspace: meta.workspace.id.clone(),
                tree: name.to_string(),
                agents,
            }
        });
        Ok(DeletePlan {
            target: name.to_string(),
            subtree,
            guest_leases,
            dirs,
            layout,
            from_disk: true,
        })
    }

    /// 目的：删除的**核心内存账**（核心线程，只有内存动作）：复核运行态 → 移出内存 → 忘掉裁决队。
    /// 约束：子树里任一节点正在生成就整体拒绝，不能删到一半留下半个状态。
    pub(crate) fn delete_detach(&self, turn: &mut Turn, plan: &DeletePlan) -> Result<(), String> {
        if plan.from_disk {
            for sid in &plan.subtree {
                if turn.is_running(sid) {
                    return Err(Turn::running_refusal(sid));
                }
            }
        }
        for sid in &plan.subtree {
            turn.take(sid);
            // 会话没了，它的裁决队随会话一起消失（等待方与转录都不复存在）。
            turn.desk().forget_gate(sid);
        }
        Ok(())
    }

    /// 目的：常驻服务租约回收（共享端口，**不在核心线程上**做：接口自己带锁，不该借核心队列互等）。
    pub(crate) fn delete_reap_residents(&self, plan: &DeletePlan) {
        for sid in &plan.subtree {
            if let Err(e) = self.residents.reap(sid) {
                self.log.warn(
                    "lifecycle::history_delete",
                    &format!("回收常驻服务租约未完成：{}", e),
                );
            }
        }
    }

    /// 目的：把要删的会话目录**原子改名进回收区**（墓碑）：从这一刻起列表与按名读取都看不见它。
    /// 返回：回收区句柄（收尾时 `drop_retired` 用）；`None` = 不在盘上 / 已经不在。
    pub(crate) fn retire_plan(&self, plan: &DeletePlan) -> Result<Option<String>, String> {
        if !plan.from_disk {
            return Ok(None);
        }
        let Some(handle) = self.history.retire(&plan.target)? else {
            return Ok(None);
        };
        // 续删账：进程中途死掉后，启动的 sweep_retired 凭它补停 guest / 撤树 / 撤围栏。
        let note = RetireNote {
            layout: plan.layout.as_ref().map(|l| RetireLayout {
                workspace: l.workspace.clone(),
                tree: l.tree.clone(),
                agents: l.agents.clone(),
            }),
            subtree: plan.subtree.clone(),
            guest_leases: plan.guest_leases.clone(),
        };
        if let Err(e) = self
            .history
            .set_retired_note(&handle, &serde_json::to_string(&note).unwrap_or_default())
        {
            self.log.warn(
                "lifecycle::session_delete",
                &format!("墓碑续删账未写成（{}）：{}", handle, e),
            );
        }
        Ok(Some(handle))
    }

    /// 目的：把计划变成收尾对象（调用方线程）：先停 guest，再删目录（或墓碑条目），最后后台按租约撤围栏授权。
    pub(crate) fn delete_tail(&self, plan: DeletePlan, retired: Option<String>) -> SessionDelete {
        let tools = Arc::clone(&self.tools);
        let release: ReleaseByLease = Arc::new(move |lease: &str| tools.release_by_lease(lease));
        let fences = plan.from_disk.then(|| FenceRelease {
            leases: plan.subtree.clone(),
            release,
            log: Arc::clone(&self.log),
        });
        let layout = plan.layout.map(|l| TreeLayout {
            workspace: Arc::clone(&self.workspace),
            id: l.workspace,
            tree: l.tree,
            agents: l.agents,
            log: Arc::clone(&self.log),
        });
        SessionDelete {
            stop: crate::units::business::vm::api::GuestStop::new(
                Arc::clone(&self.vm),
                plan.guest_leases,
            ),
            history: Arc::clone(&self.history),
            dirs: plan.dirs,
            target: plan.target,
            fences,
            layout,
            retired,
            log: Arc::clone(&self.log),
        }
    }

    /// 目的：把删除收尾交给后台线程（`session-delete`）：HTTP 回执不等停 guest / 删目录 / 撤树。
    ///  线程起不来就同步兜底（不丢收尾）；失败只记日志（后台没人接错误）。
    pub(crate) fn spawn_delete(&self, delete: SessionDelete) {
        let log = Arc::clone(&self.log);
        let slot = Arc::new(std::sync::Mutex::new(Some(delete)));
        let slot2 = Arc::clone(&slot);
        let worker = move || {
            let pending = slot2.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(delete) = pending
                && let Err(e) = delete.run()
            {
                log.warn(
                    "lifecycle::session_delete",
                    &format!("后台会话删除收尾失败：{}", e),
                );
            }
        };
        match std::thread::Builder::new()
            .name("session-delete".to_string())
            .spawn(worker)
        {
            Ok(_) => {}
            Err(e) => {
                self.log.warn(
                    "lifecycle::session_delete",
                    &format!("后台删除线程起不来，改为同步收尾：{}", e),
                );
                let pending = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(delete) = pending
                    && let Err(e) = delete.run()
                {
                    self.log.warn(
                        "lifecycle::session_delete",
                        &format!("会话删除收尾失败：{}", e),
                    );
                }
            }
        }
    }

    /// 目的：启动续删：把上一次停在回收区里的墓碑目录接着删掉；返回清掉的条目数。
    ///  幂等：条目已不在 → `drop_retired` 回 false，不算失败；失败只记日志（下次启动再试）。
    pub(crate) fn sweep_retired(&self) -> usize {
        let handles = match self.history.retired() {
            Ok(h) => h,
            Err(e) => {
                self.log
                    .warn("lifecycle::session_delete", &format!("读回收区失败：{}", e));
                return 0;
            }
        };
        let mut done = 0;
        for handle in handles {
            let note = self
                .history
                .retired_note(&handle)
                .ok()
                .flatten()
                .and_then(|n| serde_json::from_str::<RetireNote>(&n).ok());
            if let Some(note) = note {
                if self.finish_retired(&handle, &note) {
                    done += 1;
                }
                continue;
            }
            match self.history.drop_retired(&handle) {
                Ok(true) => done += 1,
                Ok(false) => {}
                Err(e) => self.log.warn(
                    "lifecycle::session_delete",
                    &format!("回收区条目未清掉（{}）：{}", handle, e),
                ),
            }
        }
        done
    }

    /// 目的：把一条墓碑的收尾补完（启动续删）：停 guest → 删墓碑条目 → 撤树 → 后台撤围栏。
    ///  没有续删账（旧墓碑 / 账写失败）就走调用处只删目录的降级路。
    fn finish_retired(&self, handle: &str, note: &RetireNote) -> bool {
        crate::units::business::vm::api::GuestStop::new(
            Arc::clone(&self.vm),
            note.guest_leases.clone(),
        )
        .run();
        let dropped = match self.history.drop_retired(handle) {
            Ok(true) => true,
            Ok(false) => false,
            Err(e) => {
                self.log.warn(
                    "lifecycle::session_delete",
                    &format!("回收区条目未清掉（{}）：{}", handle, e),
                );
                false
            }
        };
        if let Some(layout) = &note.layout
            && let Err(e) =
                self.workspace
                    .discard_layout(&layout.workspace, &layout.tree, &layout.agents)
        {
            self.log.warn(
                "lifecycle::session_delete",
                &format!("续删撤树未完成（{}）：{}", layout.tree, e),
            );
        }
        if !note.subtree.is_empty() {
            let tools = Arc::clone(&self.tools);
            let release: ReleaseByLease =
                Arc::new(move |lease: &str| tools.release_by_lease(lease));
            FenceRelease {
                leases: note.subtree.clone(),
                release,
                log: Arc::clone(&self.log),
            }
            .spawn();
        }
        dropped
    }

    /// 目的：删工作区的**调用方线程**账：工作区名 + 它底下所有顶层会话（每棵树的根）。
    ///  原来这段读盘在核心线程上（`Core::delete_workspace` 调 `history_list`），挪到调用方线程。
    pub(crate) fn workspace_delete_view(&self, id: &str) -> Result<(String, Vec<String>), String> {
        let top = self.workspace.fresh_top(id)?;
        let roots: Vec<String> = self
            .history_list()
            .into_iter()
            .filter(|v| v.workspace.as_deref() == Some(id) && v.parent.is_none())
            .map(|v| v.name)
            .collect();
        Ok((top.name, roots))
    }

    /// 目的：工作区的树都删净后撤它的记录与目录（调用方线程）。
    pub(crate) fn remove_workspace(&self, id: &str) -> Result<(), String> {
        self.workspace.remove(id)
    }

    /// 目的：删除会话（含它的整棵子树）——**同步一步到位**（测试与核心内调用用）。
    /// 约束：呈现层入口要拆开：读盘在调用方线程、内存账在核心线程、墓碑改名在调用方线程、收尾在后台。
    #[cfg(test)]
    pub fn history_delete(&self, turn: &mut Turn, name: &str) -> Result<bool, String> {
        let plan = self.delete_plan(name)?;
        self.delete_detach(turn, &plan)?;
        self.delete_reap_residents(&plan);
        let retired = self.retire_plan(&plan)?;
        self.delete_tail(plan, retired).run()
    }
}
