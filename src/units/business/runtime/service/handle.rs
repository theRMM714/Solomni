//! 目的：运行时的核心手柄（Handle）——命令队列这一侧的唯一入口：呈现层经 entry/faces 拿它拆面。
//! 管：起线程（spawn）、投递命令（call）、事件台发布与提示、交互前端开关，以及回合宿主端口 TurnHost 的实现。
//! 不管：长步骤编排（在 activation）、动作分发（在 action）、代理入站桥（在 bridge）。
//! 联动：kernel::api::actor::Actor 是机制壳；回合引擎在下层 turn，它要的宿主能力由本文件实现。

use super::jobs::JobRegistry;
use super::*;

/// 目的：核心手柄：呈现层用它发命令。克隆廉价（内部只是通道 + 两个共享句柄）。
#[derive(Clone)]
pub struct Handle {
    /// 目的：命令队列：核心状态只在它自己那条线程上被执行（机制壳在 `crates/kernel/src/kernel/domain/actor.rs`）。
    pub(super) actor: crate::kernel::api::actor::Actor<Core>,
    pub(super) jobs: Arc<JobRegistry>,
    /// 目的：有没有"能作答"的交互前端（Web 在服务时打开）：打开才把工具级确认接进裁决队。
    ///  纯终端同步生成不打开，避免生成线程空等一个没人回答的问题。
    pub(super) interactive: Arc<std::sync::atomic::AtomicBool>,
    pub(super) bus: Arc<dyn Events>,
    /// 目的：日志句柄：呈现层经 LogOps 能力写日志，拿不到这个端口对象本身。
    pub(super) log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    /// 目的：代理会话注入成员侧执行者要的两份装配材料（与核心共享同一份，不在桥这一侧重装）。
    pub(super) book: crate::units::business::tools::api::ToolBook,
    /// 目的：组合根命令簿的只读句柄（`CommandOps::list` 与代理命令处理器从这里读声明）。
    pub(super) commands: Arc<solomni_cli::CommandBook>,
    /// 目的：工具执行面："人直接跑一个模块工具"（无会话）也走它，不另起一套执行机制。
    pub(super) tools: Arc<dyn crate::units::business::tools::api::ToolExec + Send + Sync>,
    /// 目的：常驻服务面（与核心共享同一份）：ResidentOps 由它转发。
    pub(crate) residents:
        Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync>,
    /// 目的：隐秘字段面（与核心共享同一份）：SecretOps 由它转发。
    pub(crate) secrets:
        Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>,
    /// 目的：模块公地入站面（与核心共享同一份）：模块事实与启停写面由它转发。
    pub(super) modules:
        Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
    /// 目的：构建入站面（与核心共享同一份）：创建会话前在**调用方线程**补编模块产物。
    pub(super) builds:
        Arc<dyn crate::units::business::maintenance::builds::api::Builds + Send + Sync>,
    /// 目的：正在启动的 guest 租约：同一台 guest 的并发启用/生成只能有一个在拉，别互相替换。
    pub(super) booting: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// 目的：会话生命周期的用例面（与核心共享同一批 Arc 句柄）：删除的**读盘计划**在调用方线程算，
    ///  只有内存账经 `self.call` 回到核心线程——读盘再慢也不占核心队列。
    pub(super) lifecycle: crate::units::business::lifecycle::api::Lifecycle,
}

impl Handle {
    /// 目的：把核心搬到它自己的执行线程：此后所有核心状态只被这一个线程碰。 全部手柄丢弃后线程自然结束（通道断开即退出）。
    pub fn spawn(core: Core) -> Result<Handle, String> {
        let worker_log = core.log_handle();
        let jobs = JobRegistry::new();
        let interactive = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let bus = crate::units::business::turn::turn::api::event_bus();
        let book = core.systools_handle().book();
        let commands = core.systools_handle().command_book();
        let tools = core.tools_handle();
        let residents = core.residents_handle();
        let secrets = core.secrets_handle();
        let modules = core.modules_handle();
        let builds = core.builds_handle();
        let lifecycle = core.lifecycle.clone();
        // 队列与线程是纯机制：起线程、逐条执行、接住 panic 都在 kernel 的壳里。
        let actor = crate::kernel::api::actor::Actor::spawn(
            "solomni-core",
            "runtime::api",
            Arc::clone(&worker_log),
            core,
        )?;
        let handle = Handle {
            actor,
            jobs,
            interactive,
            bus,
            log: Arc::clone(&worker_log),
            book,
            commands,
            tools,
            residents,
            secrets,
            modules,
            builds,
            booting: Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new())),
            lifecycle,
        };
        // 启动续删：上一次进程停在墓碑区的目录，在后台接着清（幂等；失败只记日志）。
        let sweep = handle.lifecycle.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("session-trash-sweep".to_string())
            .spawn(move || {
                let _ = sweep.sweep_retired();
            })
        {
            handle.log.warn(
                "lifecycle::session_delete",
                &format!("启动续删线程起不来：{}", e),
            );
        }
        Ok(handle)
    }

    /// 目的：发一条命令并等回复：呈现层因此仍是「调用即拿结果」，不需要改成异步。
    pub(crate) fn call<T, F>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Core) -> Result<T, String> + Send + 'static,
    {
        self.actor.call(f)
    }

    /// 目的：删除工作区（**调用方线程**）：逐棵树走会话删除链（核心只做 detach 的内存账），
    ///  全部删完再撤工作区记录。核心线程不再替这个动作做读盘 / 删目录。
    pub(crate) fn delete_workspace_off_core(&self, id: &str) -> Result<serde_json::Value, String> {
        let (name, roots) = self.lifecycle.workspace_delete_view(id)?;
        let mut removed = 0usize;
        for root in &roots {
            let plan = self.lifecycle.delete_plan(root)?;
            let on_core = plan.clone();
            self.call(move |core| core.lifecycle.delete_detach(&mut core.turn, &on_core))?;
            self.lifecycle.delete_reap_residents(&plan);
            let retired = self.lifecycle.retire_plan(&plan)?;
            self.lifecycle.delete_tail(plan, retired).run()?;
            removed += 1;
        }
        self.lifecycle.remove_workspace(id)?;
        Ok(serde_json::json!({ "workspace": name, "sessions": removed }))
    }

    /// 目的：内置工具声明表（只给呈现层的宿主工具门与目录用）。
    pub(crate) fn book(&self) -> crate::units::business::tools::api::ToolBook {
        self.book.clone()
    }

    /// 目的：受控 work 端点把一条 CLI 命令交给核心线程，按会话树 + agent 的共享区权限执行。
    pub(crate) fn work_endpoint_cli(
        &self,
        tree: &str,
        agent: &str,
        args: &[String],
    ) -> Result<solomni_work::cli::CliOutcome, String> {
        let tree = tree.to_string();
        let agent = agent.to_string();
        let args = args.to_vec();
        self.call(move |core| core.work_endpoint_cli(&tree, &agent, &args))
    }

    /// 目的：接上工具级确认：有交互前端（Web）在服务时才调，纯终端不调（生成线程不能空等一个没人回答的问题）。
    pub fn allow_tool_cards(&self) {
        self.interactive
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// 目的：本核心的事件台（多端订阅）。
    pub fn events(&self) -> Arc<dyn Events> {
        Arc::clone(&self.bus)
    }

    /// 目的：这个会话的**工具层提问端口**：一张卡的登记 + 外送/落盘 + 停会话，全走同一个会话的那条道。
    /// 参数：`door` = 该会话的裁决通道（与核心各关卡共用）；`bus` / `persister` = 卡的外送与落盘。
    pub(super) fn session_ask(
        &self,
        door: &Arc<dyn crate::units::business::turn_state::api::Gates>,
        sid: &str,
        bus: Arc<dyn Events>,
        persister: crate::units::business::conversation::session::api::Persister,
    ) -> Arc<dyn crate::kernel::ports::AskUser> {
        let owner = sid.to_string();
        let emit: Box<dyn Fn(SessionEvent) + Send + Sync> = Box::new(move |ev: SessionEvent| {
            bus.push(&owner, std::slice::from_ref(&ev));
            if let Some(warn) = persister.persist(std::slice::from_ref(&ev)) {
                bus.push(&owner, std::slice::from_ref(&SessionEvent::Notice(warn)));
            }
        });
        // 停会话仍走命令队列手柄（它是唯一能级联停的那一层）：闭包持它，本层类型不外泄。
        let handle = Arc::new(std::sync::Mutex::new(self.clone()));
        let stop: Box<dyn Fn(&str) + Send + Sync> = Box::new(move |sid: &str| {
            let handle = handle.lock().unwrap_or_else(|e| e.into_inner());
            crate::units::business::turn::turn::api::TurnHost::stop(&*handle, sid);
        });
        crate::units::business::turn_state::api::session_ask(Arc::clone(door), sid, emit, stop)
    }

    /// 目的：这个会话的**裁决队**（工具级确认进它）：只有接了交互前端才给——否则这一趟不接确认。
    /// 约束：在**派发之前**取（生成线程一开始就可能要问），取的是同一份句柄。
    pub(super) fn decisions_of(
        &self,
        sid: &str,
    ) -> Result<Option<Arc<dyn crate::units::business::turn_state::api::Gates>>, String> {
        if !self.interactive.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(None);
        }
        let sid = sid.to_string();
        self.call(move |core| Ok(core.turn.desk_of(&sid))).map(Some)
    }

    pub(crate) fn publish(&self, sid: &str, events: Vec<SessionEvent>) {
        if events.is_empty() {
            return;
        }
        self.bus.push(sid, &events);
    }

    /// 目的：机制往一个会话记一条**内容类提示**：能行化就行化（有 id、可回档），否则退回瞬时提示； 落盘（它进历史重放）+ 推它的事件台（在场的前端立刻看到）——代理转达与控制记录走这条。
    pub(crate) fn record_notice(&self, sid: &str, ev: SessionEvent) {
        let SessionEvent::Notice(text) = ev else {
            return;
        };
        let target = sid.to_string();
        if let Ok(events) = self.call(move |core| {
            let mut events = core.turn.notice_row(&target, &text);
            core.turn.record_events(&target, &mut events);
            Ok(events)
        }) {
            self.bus.push(sid, &events);
        }
    }

    /// 目的：测试专用：注入一条必定 panic 的命令，验证「一条命令 panic 不带垮整个核心」。
    #[cfg(test)]
    pub(crate) fn panic_probe(&self) -> Result<(), String> {
        self.call(|_core| -> Result<(), String> { panic!("入站契约测试注入的 panic") })
    }
}

impl crate::units::business::turn::turn::api::TurnHost for Handle {
    fn wake_after_multi_node(&self, sid: &str, text: &str) {
        let _ = <Self as crate::units::business::turn::turn::api::TurnOps>::say(
            self,
            sid,
            text,
            crate::units::business::turn::turn::api::Output::Stream,
        );
    }

    fn after_generation(&self, sid: &str) {
        let sid = sid.to_string();
        if let Err(e) = self.call({
            let sid = sid.clone();
            move |core| {
                core.session_ops.anchor_session(&sid);
                Ok(())
            }
        }) {
            // 锚点失败不影响已完成的生成；下一次操作仍可继续。
            self.record_notice(
                &sid,
                SessionEvent::Notice(format!("[警告] 消息锚点保存失败：{}", e)),
            );
        }
    }

    fn core<T>(
        &self,
        f: impl FnOnce(&mut crate::units::business::turn_state::api::Turn) -> Result<T, String>
        + Send
        + 'static,
    ) -> Result<T, String>
    where
        T: Send + 'static,
    {
        self.call(move |core| f(&mut core.turn))
    }

    fn core_env<T>(
        &self,
        f: impl FnOnce(
            &mut crate::units::business::turn_state::api::Turn,
            &dyn crate::units::business::catalog::registry::api::Registry,
            &dyn crate::kernel::ports::HostProbe,
        ) -> Result<T, String>
        + Send
        + 'static,
    ) -> Result<T, String>
    where
        T: Send + 'static,
    {
        // 登记处与宿主探针留在核心字段上（回档重建要它们与 &mut turn 分开借用）。
        self.call(move |core| f(&mut core.turn, core.registry.as_ref(), core.probe.as_ref()))
    }

    fn events(&self) -> Arc<dyn Events> {
        Arc::clone(&self.bus)
    }

    fn ensure_guest(&self, sid: &str) -> Result<(), String> {
        Handle::ensure_guest(self, sid)
    }

    fn stop(&self, sid: &str) {
        let _ = RuntimeOps::stop(self, sid);
    }

    fn decisions_of(
        &self,
        sid: &str,
    ) -> Result<Option<Arc<dyn crate::units::business::turn_state::api::Gates>>, String> {
        Handle::decisions_of(self, sid)
    }

    fn session_ask(
        &self,
        door: &Arc<dyn crate::units::business::turn_state::api::Gates>,
        sid: &str,
        bus: Arc<dyn Events>,
        persister: crate::units::business::conversation::session::api::Persister,
    ) -> Arc<dyn crate::kernel::ports::AskUser> {
        Handle::session_ask(self, door, sid, bus, persister)
    }

    fn inject_proxy_handler(
        &self,
        session: crate::units::business::agentloop::api::AgentSession,
        sid: &str,
    ) -> Result<crate::units::business::agentloop::api::AgentSession, String> {
        Handle::inject_proxy_handler(self, session, sid)
    }

    fn register_job(&self, sid: &str) -> Arc<std::sync::atomic::AtomicBool> {
        self.jobs.register(sid)
    }

    fn unregister_job(&self, sid: &str, flag: &Arc<std::sync::atomic::AtomicBool>) {
        self.jobs.unregister(sid, flag)
    }

    fn answer_card(
        &self,
        sid: &str,
        card: &str,
        option: &str,
        note: &str,
    ) -> Result<crate::units::business::turn::turn::api::Advance, String> {
        TurnOps::answer_card(self, sid, card, option, note)
    }
}

impl crate::units::business::runtime::api::HostToolOps for Handle {
    fn run_builtin(
        &self,
        id: &str,
        args_json: &str,
        cwd: &std::path::Path,
    ) -> Result<serde_json::Value, String> {
        let mut args: serde_json::Value =
            serde_json::from_str(args_json).map_err(|e| format!("参数不是 JSON 对象：{}", e))?;
        // 人直接跑时路径可以相对 cwd；Bench 只收绝对路径，先在这里归一。
        if let Some(obj) = args.as_object_mut() {
            for key in ["path", "workspace"] {
                if let Some(serde_json::Value::String(raw)) = obj.get_mut(key) {
                    let p = std::path::PathBuf::from(&*raw);
                    if !p.is_absolute() {
                        *raw = cwd.join(p).to_string_lossy().to_string();
                    }
                }
            }
        }
        let bench = crate::units::business::workbench::api::Bench {
            work_name: "host".to_string(),
            session: "host".to_string(),
            agent: "host".to_string(),
            shared: cwd.to_path_buf(),
            private: cwd.to_path_buf(),
            modules: Default::default(),
            module_data: Default::default(),
            scope: Default::default(),
            path_codec: None,
            filter_rules: cwd.join(".workignore"),
            shared_writable: true,
            module_access: Default::default(),
        };
        let recorded = self.tools.run_builtin(
            &bench,
            &self.book,
            Default::default(),
            None,
            crate::units::business::tools::api::ResultBudget::full(),
            id,
            &serde_json::to_string(&args).map_err(|e| e.to_string())?,
        );
        Ok(serde_json::json!({
            "ok": recorded.outcome.ok,
            "output": recorded.outcome.output,
        }))
    }
}
