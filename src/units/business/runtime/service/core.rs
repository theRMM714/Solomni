//! 目的：运行时的核心本体（Core）——持有注入的端口、入站面与会话中心，只在核心自己的线程上被碰。
//! 管：容器各成员（端口 / 入站面 / 会话中心 / base roots）与访问器，以及对下层用例的薄转发（一行一次）。
//! 不管：命令队列与线程切换（在 handle）、动作分发（在 action）、回合与会话内部（在下层单元）。
//! 联动：组合根造它（main.rs）；service/handle 在 spawn 里把它移进执行线程；测试访问器供契约测试读会话内容。

use super::*;

/// 目的：**应用服务**：持有注入的端口、入站面与会话中心；入口与呈现层拿不到它（只拿 `presentation::faces::Faces`）。
///  组合根在 `Handle::spawn` 里把它**移进核心自己的执行线程**——此后状态只被那一个线程碰，
///  所以这里不加任何锁（并发不变式见 docs/architecture/direction.md）。
pub struct Core {
    /// 目的：登记处能力（**四份 yaml 的状态在它里面**）——runtime 只按 `Registry` 调用，看不见它的字段。
    pub(crate) registry: Box<dyn Registry>,
    /// 目的：会话历史直连面（**不持它的端口**，R12）——造/读/写/删会话都走它。
    pub(super) history: Arc<dyn History + Send + Sync>,
    /// 目的：虚拟机档用例面（**不持它的端口**，R12）——guest 生命周期与档位就绪检测走它。
    pub(super) vm: Arc<dyn Vm + Send + Sync>,
    /// 目的：模块子业务（**不持它的端口**，R12）——模块清单事实的唯一上游。
    pub(super) modules: Arc<dyn Modules + Send + Sync>,
    /// 目的：构建入站面（**不持它的端口**，R12）——创建会话前补编声明了 `build:` 的模块。
    pub(super) builds: Arc<dyn Builds + Send + Sync>,
    /// 目的：模型用例面——请求记录的读取与保留上限的热更新经它，不另存一份记录。
    pub(super) llm: Arc<dyn Llm + Send + Sync>,
    /// 目的：压缩通道工厂——全局设置只在这里对账，会话在压缩触发时现取（不刷新会话）。
    pub(super) compact: Arc<CompactRuntime>,
    /// 目的：工具执行面（**不持它的端口**，R12）——跑外部/内置工具、释放围栏授权都走它。
    pub(super) tools: Arc<dyn ToolExec + Send + Sync>,
    pub(super) log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    /// 目的：宿主能力探测——读环境、查路径存在性都在它后面，runtime 因此不碰 std::env 与文件系统。
    pub(crate) probe: Arc<dyn crate::kernel::ports::HostProbe + Send + Sync>,
    /// 目的：常驻服务的统一管理面（**不持它的端口**）——动作面与会话回收经它。
    pub(super) residents:
        Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync>,
    /// 目的：隐秘字段的统一管理面——工具 / 服务起进程时按它解析注入项并脱敏。
    pub(super) secrets:
        Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>,
    /// 目的：项目内基础工具链的只读安装根（python / node / cc）——shell 每次调用都放行它们。
    ///  来源是组合根读到的 active.json；不按 agent 的模块重复注入。
    pub(super) base_roots: Vec<std::path::PathBuf>,
    /// 目的：机器级围栏授权的运行期事实（与工具执行器、Web 状态页共用同一份）。
    authority: Arc<crate::kernel::api::fence::FenceAuthority>,
    /// 目的：机器级预授的端口（组合根接 entry 的 SetupHost）；None = 测试装配，不预授。
    fence_ensure: Option<Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
    /// 目的：工具总表与机制参与者位的入站面（授权两张表；名字表由组合根另取）——**表本体在 `tools` 单元里**，与册子互不依赖。
    pub(super) systools: Arc<dyn Tools>,
    /// 目的：回合状态本体（`turn_state`）——在世会话表、运行态与创建占位、裁决队、每会话的 shell 活进程槽。
    ///   一席的装配不在这里（在 `agentloop` 的 `domain/assembly.rs`）。
    pub(crate) turn: crate::units::business::turn_state::api::Turn,
    /// 目的：工作与会话配置的用例面（`usecase`）——建工作 / 改配 / 视图 / 报告 / guest 起停都经它。
    ///   本单元只做命令队列、协作链推进与代理工具族；work 用例的方法原样转发。
    pub(crate) session_ops: SessionOpsService,
    /// 目的：会话历史生命周期（`usecase`）——历史列出 / 只读打开 / 删除收尾 / 回档三模式都经它。
    ///   回合状态本体按形参交过去（`&mut turn`），它不持第二份。
    pub(crate) lifecycle: crate::units::business::lifecycle::api::Lifecycle,
    /// 目的：会话形状声明（类型表与段表）——解释工具面时按它重算，不另存一份。
    pub(super) decls: Arc<crate::units::business::session_model::api::SessionDecls>,
    /// 目的：执行环境策略注册表——补编与呈现层要按声明解析出「在哪一侧、哪个客机」。
    pub(super) policies: crate::units::business::sandbox::api::SandboxPolicies,
    /// 目的：提示词册的入站面——解释工具面时要读这一席的静态文本（查"文本点了名、面里没有"）；
    ///   会话自己按同一份端口渲染，这里只多持一个引用，不另存文本。
    pub(super) prompt: Arc<dyn crate::units::business::prompt::api::Prompt>,
}

/// 目的：在世会话形态（`turn_state` 的状态类型）：测试访问器用它读会话内容。
#[cfg(test)]
pub(crate) use crate::units::business::turn_state::api::Session;

/// 目的：回合状态本体（`turn_state` 的 `Turn`）：准入、派发闸、重建与代理由这里转调。
pub(crate) use crate::units::business::turn_state::api::Turn;

impl Core {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        root: std::path::PathBuf,
        registry: Box<dyn Registry>,
        history: Arc<dyn History + Send + Sync>,
        workspace: Arc<dyn Workspace + Send + Sync>,
        versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync>,
        vm: Arc<dyn Vm + Send + Sync>,
        policies: crate::units::business::sandbox::api::SandboxPolicies,
        bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
        context: Arc<dyn crate::units::business::context::api::Context>,
        packages: Arc<dyn Packages + Send + Sync>,
        provision: Arc<dyn Provision + Send + Sync>,
        modules: Arc<dyn Modules + Send + Sync>,
        builds: Arc<dyn Builds + Send + Sync>,
        llm: Arc<dyn Llm + Send + Sync>,
        tools: Arc<dyn ToolExec + Send + Sync>,
        prompt: Arc<dyn Prompt>,
        systools: Arc<dyn Tools>,
        log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
        probe: Arc<dyn crate::kernel::ports::HostProbe + Send + Sync>,
        residents: Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync>,
        secrets: Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>,
        decls: Arc<crate::units::business::session_model::api::SessionDecls>,
    ) -> Core {
        let compact = Arc::new(CompactRuntime::new(Arc::clone(&llm)));
        // 流程注册表在这里装配：turn / work 只认 `turn_state::api::Flows`，具体流程的类型只出现在 `collab` 单元里。
        // 段声明点名要哪个实现（`systools/loops.yaml` 的 `builder`），表在这里按名字登记，装配点没有分支。
        let flows: Arc<dyn crate::units::business::turn_state::api::Flows> =
            Arc::new(crate::units::business::turn_state::api::FlowBuilders::new(
                Arc::clone(&decls),
                crate::units::business::collab::api::flow_builders(
                    Arc::clone(&llm),
                    Arc::clone(&modules),
                    Arc::clone(&prompt),
                    Arc::clone(&systools),
                    Arc::clone(&tools),
                    Arc::clone(&log),
                    Arc::clone(&context),
                ),
            ));
        // 回合状态收在 turn_state：它只认入站面与压缩工厂，不认 runtime 的端口（`mechanism` 不得依赖 `usecase`）。
        let turn = crate::units::business::turn_state::api::Turn::new(
            Arc::clone(&workspace),
            Arc::clone(&bench_policies),
            Arc::clone(&context),
            Arc::new(policies.clone()),
            Arc::clone(&residents),
            Arc::clone(&secrets),
            Arc::clone(&tools),
            Arc::clone(&systools),
            Arc::clone(&prompt),
            Arc::clone(&llm),
            Arc::clone(&log),
            compact.clone(),
            Vec::new(),
            root.clone(),
            Arc::clone(&history),
            Arc::clone(&modules),
            Arc::clone(&packages),
            Arc::clone(&flows),
            Arc::clone(&decls),
        );
        // work 用例面与 runtime 共享同一批入站面（Arc 克隆，不新建实现）。
        let session_ops = SessionOpsService::new(
            root.clone(),
            Arc::clone(&history),
            Arc::clone(&workspace),
            Arc::clone(&versions),
            Arc::clone(&vm),
            policies.clone(),
            Arc::clone(&bench_policies),
            Arc::clone(&packages),
            Arc::clone(&provision),
            Arc::clone(&modules),
            Arc::clone(&llm),
            Arc::clone(&tools),
            Arc::clone(&prompt),
            Arc::clone(&systools),
            Arc::clone(&log),
            flows,
        );
        let lifecycle = crate::units::business::lifecycle::api::Lifecycle::new(
            crate::units::business::lifecycle::api::LifecycleDeps {
                history: Arc::clone(&history),
                tools: Arc::clone(&tools),
                vm: Arc::clone(&vm),
                residents: Arc::clone(&residents),
                workspace: Arc::clone(&workspace),
                log: Arc::clone(&log),
            },
        );
        let c = Core {
            prompt: Arc::clone(&prompt),
            authority: Arc::new(crate::kernel::api::fence::FenceAuthority::new(false, false)),
            fence_ensure: None,
            registry,
            history,
            vm,
            modules,
            builds,
            llm,
            compact,
            tools,
            log,
            probe,
            residents,
            secrets,
            base_roots: Vec::new(),
            systools,
            turn,
            session_ops,
            lifecycle,
            decls,
            policies,
        };
        c.sync_compact_choice();
        c.llm
            .set_prompt_history_limit(c.registry().app_settings().prompt_history as usize);
        c
    }

    /// 目的：从登记处重算压缩选择（设置 / 模型 / 供应商变更后调用）。
    /// 约束：只读登记处、只换共享选择；不重建任何会话。
    pub(crate) fn sync_compact_choice(&self) {
        let app = self.registry.app();
        let id = app.compact_model.trim();
        let choice = if id.is_empty() {
            CompactChoice::Session
        } else {
            match self.registry.channel(Some(id)) {
                Ok(channel) => CompactChoice::Model {
                    id: id.to_string(),
                    channel,
                    window: self.registry.context_of(Some(id)),
                },
                Err(e) => CompactChoice::Unavailable(format!("压缩模型 {} 不可用：{}", id, e)),
            }
        };
        self.compact.set(choice);
    }

    /// 目的：注入项目内基础工具链的只读安装根；组合根读到 active.json 后调用。
    pub fn with_base_roots(mut self, roots: Vec<std::path::PathBuf>) -> Core {
        self.base_roots = roots.clone();
        self.turn.set_base_roots(roots);
        self
    }

    /// 目的：注入机器级围栏授权的运行期事实与预授端口（组合根调用一次）。
    pub fn with_fence_authority(
        mut self,
        authority: Arc<crate::kernel::api::fence::FenceAuthority>,
        ensure: Option<Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
    ) -> Core {
        self.authority = authority;
        self.fence_ensure = ensure;
        self
    }

    /// 目的：设置写盘 + 机器级围栏授权的联动（`set_settings` 的唯一落点）。
    /// 约束：授权变化要先查环境变量锁与运行中的会话，再写设置；关授权只丢在世会话，不撤已授 ACL。
    pub(crate) fn set_app_settings(&mut self, app: AppSettings) -> Result<(), String> {
        let before = self
            .registry()
            .app_settings()
            .sandbox
            .machine
            .windows
            .write_acl;
        let next = app.sandbox.machine.windows.write_acl;
        let changed = crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP && before != next;
        if changed {
            if self.authority.locked() {
                return Err(
                    "机器级围栏授权由 SOLOMNI_FENCE_WRITE 锁定：运行中不能改；去掉这个环境变量并重启后再改"
                        .to_string(),
                );
            }
            if self.turn.running_iter().next().is_some() {
                return Err("有会话正在生成：先停止或等它结束，再改机器级围栏授权".to_string());
            }
        }
        self.registry_write(|r| r.set_app_settings(app))?;
        self.llm
            .set_prompt_history_limit(self.registry().app_settings().prompt_history as usize);
        crate::kernel::api::admit::install(self.registry().app_settings().admission_limits());
        if changed {
            self.switch_fence_authority(next);
        }
        Ok(())
    }

    /// 目的：运行中切换机器级授权。
    /// 开：立即生效，机器级预授在后台跑；关：立即停止写权限项，丢掉在世会话（不撤已授 ACL）。
    fn switch_fence_authority(&mut self, on: bool) {
        if on {
            self.authority.begin_prepare();
            let Some(ensure) = self.fence_ensure.clone() else {
                self.authority.mark_ready();
                return;
            };
            let authority = Arc::clone(&self.authority);
            std::thread::spawn(move || match ensure() {
                Ok(()) => authority.mark_ready(),
                Err(e) => {
                    eprintln!(
                        "[沙箱] 机器级预授未完成：{}（可稍后用 solomni --setup=fence 重跑）",
                        e
                    );
                    authority.mark_failed(e);
                }
            });
            return;
        }
        self.authority.off();
        let sids: Vec<String> = self
            .turn
            .sessions_iter()
            .map(|(sid, _)| sid.to_string())
            .collect();
        for sid in sids {
            if let Err(e) = self.residents.reap(&sid) {
                self.log
                    .warn("runtime::fence", &format!("回收常驻服务租约未完成：{}", e));
            }
            self.turn.take(&sid);
        }
    }

    /// 目的：模块的**有效**启用（用户覆盖 ?? 作者默认）。
    pub fn module_enabled(&self, id: &str) -> bool {
        self.modules.module_enabled(id)
    }

    /// 目的：服务的**有效**启用（模块停用 ⇒ false）。
    pub fn service_enabled(&self, module: &str, service: &str) -> bool {
        self.modules.service_enabled(module, service)
    }

    /// 目的：取历史落盘端口的句柄（与 `log_handle` 同形态），给 api 层与测试调会话树派生。
    pub(crate) fn history_handle(&self) -> Arc<dyn History + Send + Sync> {
        Arc::clone(&self.history)
    }

    /// 目的：模块入站面（手柄与核心共享同一份；启停写面经它）。
    pub(crate) fn modules_handle(&self) -> Arc<dyn Modules + Send + Sync> {
        Arc::clone(&self.modules)
    }

    /// 目的：构建入站面（手柄与核心共享同一份；创建会话前在调用方线程补编，核心线程不陪着等编译）。
    pub(crate) fn builds_handle(&self) -> Arc<dyn Builds + Send + Sync> {
        Arc::clone(&self.builds)
    }

    /// 目的：常驻服务面（手柄与核心共享同一份；动作与会话回收经它）。
    pub(crate) fn residents_handle(
        &self,
    ) -> Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync> {
        Arc::clone(&self.residents)
    }

    /// 目的：隐秘字段面（手柄与核心共享同一份）。
    pub(crate) fn secrets_handle(
        &self,
    ) -> Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync> {
        Arc::clone(&self.secrets)
    }

    /// 目的：日志端口句柄：入站手柄（runtime::api）与组合根共用同一份事实记录。
    pub fn log_handle(&self) -> Arc<dyn crate::kernel::ports::Log + Send + Sync> {
        Arc::clone(&self.log)
    }

    /// 目的：工具执行面句柄——入站手柄跑"人直接用的模块工具"要用同一份执行面（不重装）。
    pub fn tools_handle(&self) -> Arc<dyn ToolExec + Send + Sync> {
        Arc::clone(&self.tools)
    }

    /// 目的：登记处入站面（只读）：组合根与测试读登记处的事实走这里。
    pub fn registry(&self) -> &dyn Registry {
        self.registry.as_ref()
    }

    /// 目的：登记处入站面（可写）：登记处的用例只经它调用。
    pub fn registry_mut(&mut self) -> &mut dyn Registry {
        self.registry.as_mut()
    }

    /// 目的：登记处写操作的统一出口——写完重算压缩选择，避免汇总模型指向旧通道。
    pub(crate) fn registry_write<T>(
        &mut self,
        f: impl FnOnce(&mut dyn Registry) -> Result<T, String>,
    ) -> Result<T, String> {
        let out = f(self.registry.as_mut())?;
        self.sync_compact_choice();
        Ok(out)
    }

    /// 目的：工具总表面（手柄与核心共享同一份）：代理执行者在队列桥那一侧校验参数、拼回执要用。
    pub(crate) fn systools_handle(&self) -> Arc<dyn crate::units::business::tools::api::Tools> {
        Arc::clone(&self.systools)
    }
}

#[cfg(test)]
impl Core {
    pub fn single_history(&self, sid: &str) -> Option<Vec<Msg>> {
        match self.turn.session(sid) {
            Some(Session::Single(s)) => Some(s.dialogue().to_vec()),
            _ => None,
        }
    }

    /// 目的：单 agent 会话的**约定文档账本**（路径 → 整份指纹与可用正文）：回放一致性用它对账。
    /// 约束：只读投影，账本本体在会话上（派生自转录，不单独落盘）。
    pub fn single_docs(
        &self,
        sid: &str,
    ) -> Option<std::collections::BTreeMap<String, crate::units::business::agentloop::api::DocSeen>>
    {
        match self.turn.session(sid) {
            Some(Session::Single(s)) => Some(s.docs().clone()),
            _ => None,
        }
    }

    pub fn single_reads(
        &self,
        sid: &str,
    ) -> Option<Vec<crate::units::business::agentloop::api::ReadAt>> {
        match self.turn.session(sid) {
            Some(Session::Single(s)) => Some(s.reads().to_vec()),
            _ => None,
        }
    }

    /// 目的：测试用：往某个会话的流水追加事件（造「压过之后再重启」这类历史）。
    #[allow(dead_code)]
    pub fn history_append(
        &mut self,
        sid: &str,
        events: &[serde_json::Value],
    ) -> Result<(), String> {
        self.history.append(
            sid,
            &crate::units::business::transcript::api::Content::of_events(events),
        )
    }

    /// 目的：测试用：读回某个会话的元信息与内容（造「换个工作台策略再看回档」这类前提）。
    pub fn history_read(
        &self,
        sid: &str,
    ) -> Result<
        (
            crate::units::business::session_model::api::SessionMeta,
            crate::units::business::transcript::api::Content,
        ),
        String,
    > {
        self.history.load(sid)
    }

    /// 目的：该会话此刻的**身份块**（按当前提示词册与形态现渲染）：测试用它断言"它被告诉了什么"。
    pub fn single_identity(&self, sid: &str) -> Option<String> {
        self.turn.identity_block(sid)
    }
}

impl Core {
    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn activation_build_request(
        &self,
        sid: &str,
    ) -> Result<(Vec<String>, SandboxDecl), String> {
        self.session_ops.activation_build_request(sid)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn prepare_activation(&self, sid: &str) -> Result<PreparedActivation, String> {
        self.session_ops
            .prepare_activation(&self.turn, self.registry.as_ref(), &self.probe, sid)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn commit_activation(
        &mut self,
        prepared: PreparedActivation,
    ) -> Result<SessionView, String> {
        self.session_ops.commit_activation(
            &mut self.turn,
            self.registry.as_ref(),
            self.probe.as_ref(),
            prepared,
        )
    }

    /// 目的：按会话 meta 重算一席的工具面，并说清每个 id 的判定与这一段准不准（只读）。
    /// 参数：`sid` = 会话 id；`agent` / `loop_id` / `role` 留空时用会话 meta 里的值。
    /// 返回：解释报告；会话或 agent 不存在、模块清单读不到时报错。
    pub(crate) fn explain_tools(
        &self,
        sid: &str,
        agent: &str,
        loop_id: &str,
        role: &str,
    ) -> Result<crate::units::business::agentloop::api::ExplainReport, String> {
        let meta = self.history.meta(sid)?;
        let name = if agent.trim().is_empty() {
            meta.agents
                .first()
                .map(|a| a.name.clone())
                .ok_or_else(|| format!("这个会话里还没有 agent：{}", sid))?
        } else {
            agent.to_string()
        };
        let who = meta
            .agents
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| format!("这个会话里没有 agent {}：{}", name, sid))?;
        let roster = self.modules.roster();
        let modules: Vec<Module> = roster
            .modules
            .into_iter()
            .filter(|m| who.modules.iter().any(|id| id == &m.manifest.id))
            .collect();
        let services = self.residents.services().unwrap_or_default();
        let history: &dyn History = self.history.as_ref();
        let workspace =
            crate::units::business::conversation::session::api::work_root_of(history, &meta)?;
        let book = self.systools.book();
        let commands = self.systools.command_book();
        let open_commands = self.registry().app_settings().open_commands;
        let loop_id = if loop_id.trim().is_empty() {
            meta.spec.loop_id.as_str()
        } else {
            loop_id
        };
        let role = if role.trim().is_empty() {
            meta.spec.role.as_str()
        } else {
            role
        };
        // 对账素材：这一席会收进提示词的静态段 + 它装的模块说明。
        // 模块文本按模块进册子（每个模块各写各的 brief/system），所以按模块逐条给，段标签带上模块 id。
        let mut texts = self.prompt.audit_texts(role);
        for m in &modules {
            texts.push((
                format!("模块 {} 的能力摘要", m.manifest.id),
                m.manifest.brief.clone(),
            ));
            texts.push((
                format!("模块 {} 的工具用法", m.manifest.id),
                m.manifest.system.clone(),
            ));
        }
        Ok(crate::units::business::agentloop::api::explain(
            crate::units::business::agentloop::api::ExplainInput {
                kind: &meta.spec.kind,
                loop_id,
                role,
                agent: &name,
                open_commands: &open_commands,
                workspace_name: Some(workspace.as_str()),
                modules: &modules,
                services: &services,
                loops: self.decls.loops(),
                book: &book,
                commands: commands.as_ref(),
                texts: &texts,
            },
        ))
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn session_config(&self, sid: &str) -> Result<SessionConfig, String> {
        self.session_ops.session_config(
            &self.turn,
            self.registry.as_ref(),
            self.probe.as_ref(),
            sid,
        )
    }

    #[cfg(test)]
    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn edit_session(&mut self, sid: &str, edit: SessionEdit) -> Result<(), String> {
        self.session_ops.edit_session(
            &mut self.turn,
            self.registry.as_ref(),
            &self.probe,
            sid,
            edit,
        )
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn prepare_edit(
        &mut self,
        sid: &str,
        edit: SessionEdit,
    ) -> Result<(PreparedEdit, Option<EditGuest>), String> {
        self.session_ops.prepare_edit(
            &mut self.turn,
            self.registry.as_ref(),
            &self.probe,
            sid,
            edit,
        )
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn set_permission_profile(
        &mut self,
        sid: &str,
        profile: crate::units::pure::permission::api::ProfileId,
    ) -> Result<(), String> {
        self.session_ops
            .set_permission_profile(&mut self.turn, sid, profile)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn commit_edit(&mut self, prepared: PreparedEdit) -> Result<(), String> {
        self.session_ops.commit_edit(&mut self.turn, prepared)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn unique_work_name(&self, base: &str, fallback: &str) -> String {
        self.session_ops
            .unique_work_name(&self.turn, base, fallback)
    }

    #[cfg(test)]
    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn create_work(&mut self, spec: SessionSpec) -> Result<SessionOpened, String> {
        self.session_ops
            .create_work(&mut self.turn, self.registry.as_ref(), &self.probe, spec)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn prepare_work(
        &mut self,
        spec: SessionSpec,
        parent: Option<&str>,
    ) -> Result<(PreparedSession, Option<GuestBoot>), String> {
        self.session_ops.prepare_work(
            &mut self.turn,
            self.registry.as_ref(),
            &self.probe,
            spec,
            parent,
        )
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn commit_work(
        &mut self,
        prepared: PreparedSession,
    ) -> Result<SessionOpened, String> {
        self.session_ops.commit_work(
            &mut self.turn,
            self.registry.as_ref(),
            self.probe.as_ref(),
            prepared,
        )
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn abort_work(&mut self, prepared: PreparedSession) {
        self.session_ops.abort_work(&mut self.turn, prepared)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn prepare_guest_boot(&self, sid: &str) -> Result<Option<GuestBoot>, String> {
        self.session_ops
            .prepare_guest_boot(&self.turn, self.registry.as_ref(), &self.probe, sid)
    }

    /// 目的：测试访问器：本次模型调用的通道参数（判据在 turn，与生产同一条）。
    #[cfg(test)]
    pub(crate) fn llm_opts(&self, want_stream: bool) -> crate::units::business::llm::api::LlmOpts {
        crate::units::business::turn::turn::api::llm_opts(self.registry.as_ref(), want_stream)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn set_thinking(&mut self, sid: &str, level: &str) -> Result<(), String> {
        self.session_ops
            .set_thinking(&mut self.turn, self.registry.as_ref(), sid, level)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）；保底 percent 缺省沿用现值。
    pub(crate) fn set_context_freshness(
        &mut self,
        sid: &str,
        on: bool,
        keep_percent: Option<u8>,
    ) -> Result<(), String> {
        self.session_ops
            .set_context_freshness(&mut self.turn, sid, on, keep_percent)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn set_context_docs(&mut self, sid: &str, docs: Vec<String>) -> Result<(), String> {
        self.session_ops
            .set_context_docs(&mut self.turn, sid, &docs)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn runtime_report(&self, sandbox: &SandboxDecl) -> RuntimeReport {
        self.session_ops
            .runtime_report(self.probe.as_ref(), sandbox)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn sandbox_choices(
        &self,
        root: Option<&std::path::Path>,
        worktree: Option<bool>,
    ) -> SandboxChoices {
        self.session_ops.sandbox_choices(root, worktree)
    }

    /// 目的：薄转发到 `work`：某个执行环境策略缺的依赖怎么补（列清单）。
    pub fn fix_plan(
        &self,
        policy: &str,
        ids: &[String],
    ) -> Result<Vec<crate::units::pure::exec_model::api::FixStep>, String> {
        self.session_ops.fix_plan(policy, ids)
    }

    /// 目的：薄转发到 `work`：按策略起补齐作业。
    pub fn fix_start(&self, policy: &str, ids: Vec<String>) -> Result<(), String> {
        self.session_ops.fix_start(policy, ids)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub(crate) fn host_plan_now(
        &self,
        modules: &[Module],
    ) -> crate::units::business::catalog::packages::api::PackagePlan {
        self.session_ops.host_plan_now(self.probe.as_ref(), modules)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn unavailable_modules_now(&self) -> BTreeMap<String, Vec<String>> {
        self.session_ops
            .unavailable_modules_now(self.probe.as_ref())
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn suggest_models(
        &self,
        task: &str,
        kind: &str,
    ) -> Result<(Vec<AgentSuggestion>, Vec<SessionEvent>), String> {
        self.session_ops
            .suggest_models(self.registry.as_ref(), task, kind)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn session_types(&self) -> Vec<crate::units::business::session_ops::api::SessionTypeView> {
        self.session_ops.session_types()
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn workspaces(
        &self,
    ) -> Result<Vec<crate::units::business::session_ops::api::WorkspaceView>, String> {
        self.session_ops.workspaces()
    }

    /// 目的：薄转发到 `work`：按根解析要复用的工作区（外部根 / 产品默认工作区）。
    pub fn workspace_at(
        &self,
        root: Option<&std::path::Path>,
    ) -> Result<Option<crate::units::business::session_ops::api::WorkspaceView>, String> {
        self.session_ops.workspace_at(root)
    }

    /// 目的：单独开一个工作区（动作面 `create_workspace` 的落点）——外部根按虚拟侧过策略。
    pub fn create_workspace(
        &self,
        spec: crate::units::business::workspace::api::WorkspaceSpec,
    ) -> Result<crate::units::business::session_ops::api::WorkspaceView, String> {
        self.session_ops.open_workspace(spec, self.probe.as_ref())
    }

    /// 目的：改工作区显示名（动作面 `rename_workspace` 的落点）——id 不动，会话引用不受影响。
    pub fn rename_workspace(
        &self,
        id: &str,
        name: &str,
    ) -> Result<crate::units::business::session_ops::api::WorkspaceView, String> {
        self.session_ops.rename_workspace(id, name)
    }

    /// 目的：换工作区的外部根（动作面 `rebind_workspace_root` 的落点）——身份不同须确认。
    pub fn rebind_workspace_root(
        &self,
        id: &str,
        root: &std::path::Path,
        confirm: bool,
    ) -> Result<crate::units::business::session_ops::api::WorkspaceView, String> {
        self.session_ops
            .rebind_workspace_root(id, root, confirm, self.probe.as_ref())
    }

    /// 目的：拉起宿主文件管理器定位到工作区共享区根（动作面 `reveal_workspace_root` 的落点）。
    pub fn reveal_workspace_root(&self, id: &str) -> Result<String, String> {
        let path = self.session_ops.shared_root(id)?;
        crate::kernel::api::reveal::reveal_in_folder(&path)?;
        Ok(path.display().to_string())
    }

    /// 目的：删掉一个工作区连同它下面的全部会话（动作面 `delete_workspace` 的落点）。
    pub fn delete_workspace(&mut self, id: &str) -> Result<serde_json::Value, String> {
        // 先逐个删树根会话：子会话与树目录在生命周期那条链上；工作区随后显式删。
        let top = self.turn.workspace.top(id)?;
        let roots: Vec<String> = self
            .lifecycle
            .history_list()
            .iter()
            .filter(|v| v.workspace.as_deref() == Some(id) && v.parent.is_none())
            .map(|v| v.name.clone())
            .collect();
        let mut removed = 0usize;
        for name in roots {
            let plan = self.lifecycle.delete_plan(&name)?;
            self.lifecycle.delete_detach(&mut self.turn, &plan)?;
            self.lifecycle.delete_reap_residents(&plan);
            let retired = self.lifecycle.retire_plan(&plan)?;
            self.lifecycle.delete_tail(plan, retired).run()?;
            removed += 1;
        }
        // 删会话只撤树，不回收工作区：这里显式删掉工作区记录与目录（空工作区是合法状态）。
        if self.turn.workspace.top(id).is_ok() {
            self.turn.workspace.remove(id)?;
        }
        Ok(serde_json::json!({ "workspace": top.name, "sessions": removed }))
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn ambient_workspace(&self, raw: &std::path::Path) -> Result<std::path::PathBuf, String> {
        self.session_ops.ambient_workspace(self.probe.as_ref(), raw)
    }

    /// 目的：薄转发到 `work` 的共享区落点（终端默认目录用）。
    pub fn workspace_shared_root(&self, workspace: &str) -> Result<std::path::PathBuf, String> {
        self.session_ops.shared_root(workspace)
    }

    /// 目的：声明解析成事实（在哪一侧、哪个客机）——补编与建会话前的判定读它。
    /// 错误：策略没登记或参数不成立时如实拒绝。
    pub fn sandbox_facts(
        &self,
        sandbox: &SandboxDecl,
    ) -> Result<crate::units::business::sandbox::api::SandboxFacts, String> {
        self.policies.facts(sandbox)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn session_views(&self, history: &[HistoryView]) -> Vec<SessionView> {
        self.session_ops
            .session_views(&self.turn, self.registry.as_ref(), history)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn session_exists(&self, name: &str) -> bool {
        self.session_ops.session_exists(&self.turn, name)
    }

    /// 目的：薄转发到 session_ops 的上传用例（runtime 只做应用编排）。
    pub fn upload_begin(
        &mut self,
        sid: &str,
        name: &str,
        size: u64,
        overwrite: bool,
    ) -> Result<Option<crate::units::business::session_ops::api::UploadTicket>, String> {
        self.session_ops
            .upload_begin(&self.turn, sid, name, size, overwrite)
    }

    /// 目的：薄转发到 session_ops 的上传分片用例。
    pub fn upload_chunk(
        &mut self,
        upload_id: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        self.session_ops.upload_chunk(upload_id, offset, bytes)
    }

    /// 目的：薄转发到 session_ops 的上传进度查询。
    pub fn upload_status(
        &mut self,
        upload_id: &str,
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        self.session_ops.upload_status(upload_id)
    }

    /// 目的：薄转发到 session_ops 的上传完成用例。
    pub fn upload_finish(
        &mut self,
        upload_id: &str,
        name: Option<&str>,
        overwrite: bool,
    ) -> Result<bool, String> {
        self.session_ops
            .upload_finish(&self.turn, upload_id, name, overwrite)
    }

    /// 目的：薄转发到 session_ops 的上传放弃用例。
    pub fn upload_abort(&mut self, upload_id: &str) -> Result<(), String> {
        self.session_ops.upload_abort(upload_id)
    }

    /// 目的：受控 work 端点——按会话树 + agent 定位该席权限后执行一条 work CLI。
    pub(crate) fn work_endpoint_cli(
        &self,
        tree: &str,
        agent: &str,
        args: &[String],
    ) -> Result<solomni_work::cli::CliOutcome, String> {
        let scope = self.turn.endpoint_scope_for(tree, agent)?;
        self.session_ops.work_cli(tree, agent, &scope, args)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn files_view(&self, sid: &str) -> Result<FilesView, String> {
        self.session_ops
            .files_view(&self.turn, self.probe.as_ref(), sid)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<crate::units::business::versions::api::WorkLog, String> {
        self.session_ops.work_log(sid, limit, before)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_commit_view(
        &self,
        sid: &str,
        commit: u64,
    ) -> Result<crate::units::business::versions::api::CommitDetail, String> {
        self.session_ops.work_commit_view(sid, commit)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<crate::units::business::versions::api::CommitFileView, String> {
        self.session_ops.work_commit_file(sid, commit, path)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_status(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkStatus, String> {
        self.session_ops.work_status(sid, agent)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &crate::units::business::versions::api::DiffRequest,
    ) -> Result<crate::units::business::versions::api::DiffReport, String> {
        self.session_ops.work_diff(sid, agent, req)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_add(
        &mut self,
        sid: &str,
        agent: Option<&str>,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::AddReport, String> {
        self.session_ops.work_add(&self.turn, sid, agent, paths)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_commit_staged(
        &mut self,
        sid: &str,
        agent: Option<&str>,
        message: &str,
    ) -> Result<crate::units::business::versions::api::CommitReport, String> {
        self.session_ops
            .work_commit_staged(&self.turn, sid, agent, message)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_push_branch(
        &mut self,
        sid: &str,
        agent: Option<&str>,
        accept_main_loss: &[String],
    ) -> Result<crate::units::business::versions::api::PushReport, String> {
        self.session_ops
            .work_push_branch(&self.turn, sid, agent, accept_main_loss)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_ignore(
        &mut self,
        sid: &str,
        op: &str,
        patterns: &[String],
    ) -> Result<crate::units::business::versions::api::IgnoreReport, String> {
        self.session_ops.work_ignore(&self.turn, sid, op, patterns)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_pull(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::PullReport, String> {
        self.session_ops.work_pull(&self.turn, sid, agent)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_sync(
        &self,
        sid: &str,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::SyncReport, String> {
        self.session_ops.work_sync(&self.turn, sid, paths)
    }

    /// 目的：薄转发到 `work` 的同名方法（runtime 只做应用编排）。
    pub fn work_restore(
        &self,
        sid: &str,
        agent: Option<&str>,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::RestoreReport, String> {
        self.session_ops.work_restore(&self.turn, sid, agent, paths)
    }
}
