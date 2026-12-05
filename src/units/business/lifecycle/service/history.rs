//! 目的：历史与删除收尾——历史列出 / 打开 / 删除，以及"先停 guest、再删目录、最后后台撤权"的收尾对象。
//! 管：什么时候删、删什么顺序（落盘机制在 session 的 HistoryStore 端口后面）。
//! 不管：事件收编与增量落盘（runtime 的 record_events / Persister）；会话对象怎么建（session 的 domain）。
//! 联动：runtime 的删除入口只做回执移交；`Turn` 由调用方按形参传入，本单元不持第二份。
use super::*;

/// 目的：按租约撤围栏授权的回调——由核心把 `ToolExec::release_by_lease` 包成闭包注入，测试可直接换成记录型替身。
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
/// 目的：会话树随会话消失时的落点清理——撤这棵树的目录；工作区上没有树了就把工作区一起回收。
/// 约束：只删产品自己建的目录（外部共享区与外部根从不碰）；失败只记日志，不影响会话已删除的事实。
struct TreeLayout {
    workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
    id: String,
    tree: String,
    agents: Vec<String>,
    log: Arc<dyn Log + Send + Sync>,
}

impl TreeLayout {
    /// 目的：删树 → 空工作区回收（撤授权、删目录、销台账都在 Workspace::remove 里）。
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
        // 清点失败就不猜：留着工作区比误删用户的目录安全。
        let empty = matches!(self.workspace.trees(&self.id), Ok(t) if t.is_empty());
        if empty
            && let Err(e) = self.workspace.remove(&self.id)
        {
            self.log.warn(
                "lifecycle::delete_tree",
                &format!("回收空工作区未完成（{}）：{}", self.id, e),
            );
        }
    }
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
        }
    }

    pub(crate) fn run(self) -> Result<bool, String> {
        let SessionDelete {
            stop,
            history,
            dirs,
            target,
            fences,
            layout,
        } = self;
        stop.run();
        let mut result = Ok(false);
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
        // 会话目录删完再动树：先删树会让仍在落盘的会话目录变成孤儿。
        if let Some(layout) = layout {
            layout.run();
        }
        if let Some(fences) = fences {
            fences.spawn();
        }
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

    /// 目的：打开历史会话：返回元信息与事件流（只读回放；是否续跑由用户点「继续」授权）。
    ///  回放同样应用 rewind 截断——流水保留审计，会话内容以截断后为准。
    pub fn history_open(
        &self,
        name: &str,
    ) -> Result<(SessionMeta, Vec<serde_json::Value>), String> {
        let (meta, content) = self.history.load(name)?;
        Ok((meta, content.folded_away().to_events()))
    }

    /// 目的：删除会话（含它的整棵子树）。
    /// 约束：口径见 docs/session/session-model.md 七——**子会话不允许单独删**（它由核心按节点派生，删父会话会一起删掉；
    ///   单独删会让父子关系断掉）；**删父带子**按 meta.parent 收集整棵子树，移出内存 → 收集待删目录；
    ///   目录删除在收尾层先停 guest 再执行，删完目录后在后台按租约撤围栏授权；**子树里任一节点在生成中就整体拒绝**，不能删到一半留下半个状态。
    ///   内部的 session::History::delete（纯存储）不受影响——系统路径还需要它。
    #[cfg(test)]
    pub fn history_delete(&self, turn: &mut Turn, name: &str) -> Result<bool, String> {
        self.delete_bookkeeping(turn, name)?.run()
    }

    /// 目的：删除的核心动作（毫秒级）：回收常驻服务、移出内存、收集待删目录——**不停 guest、不删目录**。
    /// 返回：调用方线程要执行的收尾（先停 guest，再删目录，最后后台按租约撤权）。
    pub(crate) fn delete_bookkeeping(
        &self,
        turn: &mut Turn,
        name: &str,
    ) -> Result<SessionDelete, String> {
        // 不是落盘会话（或已不存在）：只清内存，目录交给收尾层如实回 false。
        let Ok((meta, _)) = self.history.load(name) else {
            turn.take(name);
            return Ok(SessionDelete {
                stop: crate::units::business::vm::api::GuestStop::new(
                    Arc::clone(&self.vm),
                    Vec::new(),
                ),
                history: Arc::clone(&self.history),
                dirs: vec![name.to_string()],
                target: name.to_string(),
                fences: None,
                layout: None,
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
        for sid in &subtree {
            if turn.is_running(sid) {
                return Err(Turn::running_refusal(sid));
            }
        }
        // 围栏授权按会话租约持有：撤权放到收尾层、删完目录之后在后台做（不占核心线程与用户等待路径）。
        // 常驻服务租约仍在核心线程回收（毫秒级）。
        for sid in &subtree {
            if let Err(e) = self.residents.reap(sid) {
                self.log.warn(
                    "lifecycle::history_delete",
                    &format!("回收常驻服务租约未完成：{}", e),
                );
            }
        }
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
        let stop =
            crate::units::business::vm::api::GuestStop::new(Arc::clone(&self.vm), guest_leases);
        for sid in &subtree {
            turn.take(sid);
            // 会话没了，它的裁决队随会话一起消失（等待方与转录都不复存在）。
            turn.desk().forget_gate(sid);
        }
        // 目录按后序删：先子后父；父目录被删时，落在它内部的子会话目录一起消失。
        // 真正删除在 `SessionDelete::run`（先停 guest，再删目录，最后后台撤权）。
        let dirs: Vec<String> = subtree.iter().rev().cloned().collect();
        let tools = Arc::clone(&self.tools);
        let release: ReleaseByLease = Arc::new(move |lease: &str| tools.release_by_lease(lease));
        let fences = FenceRelease {
            leases: subtree.clone(),
            release,
            log: Arc::clone(&self.log),
        };
        // 树随根会话走：删的是根会话时，把这棵树的目录一起撤掉，并在没有别的树时回收工作区。
        // 子会话单独删不到这里（上面已经拒了）；它随父一起删时树由根会话那次清理。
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
            TreeLayout {
                workspace: Arc::clone(&self.workspace),
                id: meta.workspace.id.clone(),
                tree: name.to_string(),
                agents,
                log: Arc::clone(&self.log),
            }
        });
        Ok(SessionDelete {
            stop,
            history: Arc::clone(&self.history),
            dirs,
            target: name.to_string(),
            fences: Some(fences),
            layout,
        })
    }
}
