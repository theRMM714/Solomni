//! 目的：入站契约的实现：把每个窄契约的每个方法落到一次 call 或一次转发上。
//! 管：SessionOps / TurnOps / RuntimeOps / RegistryOps / HistoryOps / ModulesOps / LogOps 七个实现。
//! 不管：方法体里的业务判定（在下层单元）；长步骤编排（activation / action）。
//! 联动：呈现层经 entry/faces.rs 拿到这里实现的窄契约；每个方法都进核心线程执行。

use super::*;

impl SessionOps for Handle {
    fn create_work(&self, spec: SessionSpec) -> Result<(SessionOpened, u64), String> {
        let bus = Arc::clone(&self.bus);
        // 先补编：名单里声明了 `build:` 的模块若在目标环境还没有入口，就在这一段（调用方线程）编好。
        {
            let mut ids: Vec<String> = Vec::new();
            for a in &spec.agents {
                for m in &a.modules {
                    if !ids.contains(m) {
                        ids.push(m.clone());
                    }
                }
            }
            self.ensure_built(&ids, &spec.sandbox)?;
        }
        // 两段：核心准备（毫秒级）→ 起 guest（这一段）→ 提交。核心线程不陪着等 QEMU。
        let (prepared, boot) = self.call(move |core| core.prepare_work(spec, None))?;
        if let Some(boot) = boot
            && let Err(e) = boot.run()
        {
            let _ = self.call(move |core| {
                core.abort_work(prepared);
                Ok(())
            });
            return Err(e);
        }
        let opened = self.call(move |core| core.commit_work(prepared))?;
        let head = bus.push(&opened.sid, &opened.facts);
        Ok((opened, head))
    }

    fn work_anchor_at(&self, sid: &str, line: u64) -> Result<Option<u64>, String> {
        let sid = sid.to_string();
        self.call(move |core| core.session_ops.anchor_at(&sid, line))
    }
    fn config(&self, sid: &str) -> Result<SessionConfig, String> {
        let sid = sid.to_string();
        self.call(move |core| core.session_config(&sid))
    }

    fn edit(&self, sid: &str, edit: SessionEdit) -> Result<(), String> {
        // 两段：核心校验 + 出计划；停旧 guest / 起新的要等（秒级到分钟级），在这一段上跑。
        let (prepared, job) = self.call({
            let sid = sid.to_string();
            let edit = edit.clone();
            move |core| core.prepare_edit(&sid, edit)
        })?;
        if let Some(job) = job {
            // 失败什么都不改：meta 还没落盘。
            job.run()?;
        }
        self.call(move |core| core.commit_edit(prepared))
    }

    fn upload_begin(
        &self,
        sid: &str,
        name: &str,
        size: u64,
        overwrite: bool,
    ) -> Result<Option<crate::units::business::session_ops::api::UploadTicket>, String> {
        let sid = sid.to_string();
        let name = name.to_string();
        self.call(move |core| core.upload_begin(&sid, &name, size, overwrite))
    }

    fn upload_chunk(
        &self,
        upload_id: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        let upload_id = upload_id.to_string();
        let bytes = bytes.to_vec();
        self.call(move |core| core.upload_chunk(&upload_id, offset, &bytes))
    }

    fn upload_status(
        &self,
        upload_id: &str,
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        let upload_id = upload_id.to_string();
        self.call(move |core| core.upload_status(&upload_id))
    }

    fn upload_finish(
        &self,
        upload_id: &str,
        name: Option<&str>,
        overwrite: bool,
    ) -> Result<bool, String> {
        let upload_id = upload_id.to_string();
        let name = name.map(str::to_string);
        self.call(move |core| core.upload_finish(&upload_id, name.as_deref(), overwrite))
    }

    fn upload_abort(&self, upload_id: &str) -> Result<(), String> {
        let upload_id = upload_id.to_string();
        self.call(move |core| core.upload_abort(&upload_id))
    }

    fn files(&self, sid: &str) -> Result<FilesView, String> {
        let sid = sid.to_string();
        self.call(move |core| core.files_view(&sid))
    }

    fn exists(&self, sid: &str) -> Result<bool, String> {
        let sid = sid.to_string();
        self.call(move |core| Ok(core.session_exists(&sid)))
    }

    fn session_views(
        &self,
        snapshot: std::sync::Arc<HistorySnapshot>,
        only: Option<&str>,
    ) -> Result<Vec<SessionView>, String> {
        let only = only.map(str::to_string);
        self.call(move |core| Ok(core.session_views(&snapshot, only.as_deref())))
    }

    fn runtime_report(&self, sandbox: &SandboxDecl) -> Result<RuntimeReport, String> {
        let sandbox = sandbox.clone();
        self.call(move |core| Ok(core.runtime_report(&sandbox)))
    }

    fn sandbox_choices(
        &self,
        root: Option<&std::path::Path>,
        worktree: Option<bool>,
    ) -> Result<SandboxChoices, String> {
        let root = root.map(|p| p.to_path_buf());
        self.call(move |core| Ok(core.sandbox_choices(root.as_deref(), worktree)))
    }

    fn fix_plan(
        &self,
        policy: &str,
        ids: &[String],
    ) -> Result<Vec<crate::units::pure::exec_model::api::FixStep>, String> {
        let policy = policy.to_string();
        let ids = ids.to_vec();
        self.call(move |core| core.fix_plan(&policy, &ids))
    }

    fn fix_start(&self, policy: &str, ids: Vec<String>) -> Result<(), String> {
        let policy = policy.to_string();
        self.call(move |core| core.fix_start(&policy, ids))
    }

    fn workspaces(&self) -> Result<Vec<WorkspaceView>, String> {
        self.call(|core| core.workspaces())
    }

    fn workspace_state(
        &self,
    ) -> Result<crate::units::business::session_ops::api::WorkspaceStateView, String> {
        self.call(|core| core.workspace_state())
    }

    fn workspace_at(
        &self,
        root: Option<&std::path::Path>,
    ) -> Result<Option<WorkspaceView>, String> {
        let root = root.map(|p| p.to_path_buf());
        self.call(move |core| core.workspace_at(root.as_deref()))
    }

    fn ambient_workspace(&self, raw: &std::path::Path) -> Result<std::path::PathBuf, String> {
        let raw = raw.to_path_buf();
        self.call(move |core| core.ambient_workspace(&raw))
    }

    fn workspace_shared_root(&self, workspace: &str) -> Result<std::path::PathBuf, String> {
        let workspace = workspace.to_string();
        self.call(move |core| core.workspace_shared_root(&workspace))
    }
}

impl TurnOps for Handle {
    fn say(&self, sid: &str, text: &str, out: Output) -> Result<Advance, String> {
        crate::units::business::turn::turn::api::single_generation(
            self,
            sid,
            Some(text.to_string()),
            out,
        )
    }

    fn continue_flow(&self, sid: &str, out: Output) -> Result<Advance, String> {
        // 「继续」= 把这轮重答一遍，**不替用户发言**：末条已是用户发言，直接拿现有对话问模型；
        // 要新增一条用户发言的只有 `say`。先解冻整棵子树（停止过的会话在这里翻回活跃），再按形态接着走。
        let _resumed = self.call({
            let s = sid.to_string();
            move |core| core.turn.resume_subtree(&s)
        })?;
        crate::units::business::turn::turn::api::single_generation(self, sid, None, out)
    }

    /// **回答一张裁决卡**（唯一的回答口）：与「停止」同一条直路——回答**先落定**
    /// （校验 + 出队 + 记一条回答，都在核心线程上跑完），处置再脱离调用方跑。
    /// 为什么必须先落定：界面据此立刻看到队首换人；等待方（工具级确认那种）当场就被唤醒。
    fn answer_card(
        &self,
        sid: &str,
        card: &str,
        option: &str,
        note: &str,
    ) -> Result<Advance, String> {
        let events = self.call({
            let (sid, card, option, note) = (
                sid.to_string(),
                card.to_string(),
                option.to_string(),
                note.to_string(),
            );
            move |core| core.turn.answer_card(&sid, &card, &option, &note)
        })?;
        let head = self.bus.push(sid, &events);
        Ok(Advance { head })
    }

    /// 当前挂着的那一队裁决（队首卡 + 后面还在等的那几张）：CLI 与 Web 照同一份渲染。
    /// 约束：判据只有这一处——核心各关卡与工具级确认共用同一条队。
    fn open_queue(&self, sid: &str) -> Result<Option<DecisionQueue>, String> {
        let sid = sid.to_string();
        self.call(move |core| {
            core.turn
                .open_queue(&sid, core.registry.as_ref(), core.probe.as_ref())
        })
    }

    fn compact(&self, sid: &str) -> Result<Advance, String> {
        crate::units::business::turn::turn::api::compact(self, sid)
    }

    fn is_running(&self, sid: &str) -> bool {
        self.jobs.is_running(sid)
    }
}

impl RuntimeOps for Handle {
    fn activate(&self, sid: &str) -> Result<SessionView, String> {
        self.activate_session(sid)
    }

    /// 中断 = 取消正在跑的生成；这两步都不走命令队列里的长操作，生成期间照样立刻生效。
    /// 运行态不动：中断后派发与唤醒照常，「继续」从断点重开一轮。
    fn interrupt(&self, sid: &str) -> Vec<String> {
        // 等用户裁决的队一律作废（落盘 + 如实外送），等待方因此解开。
        self.void_gates(sid);
        self.stop_tree(sid).unwrap_or_default()
    }

    /// 停止会话 = **把整棵子树落成「已停止」**（拦住之后的一切派发与唤醒），再中断正在跑的生成。
    /// **顺序不能反**：先冻态再取消——否则被停会话收尾写的那条"这一轮结束"会先把父会话叫醒。
    /// 用户「继续」（`continue_flow`）是它的逆操作。
    fn stop(&self, sid: &str) -> Vec<String> {
        let sid_owned = sid.to_string();
        let _ = self.call(move |core| core.turn.set_subtree_run(&sid_owned, RunState::Stopped));
        self.interrupt(sid)
    }
}

impl RegistryOps for Handle {
    fn providers(&self) -> Result<Vec<ProviderView>, String> {
        self.call(|core| Ok(core.registry().provider_views()))
    }

    fn upsert_provider(
        &self,
        expected_version: u64,
        id: &str,
        base_url: &str,
        api_key: &str,
    ) -> Result<(), String> {
        let (id, base_url, api_key) = (id.to_string(), base_url.to_string(), api_key.to_string());
        self.call(move |core| {
            core.registry_write(|r| r.provider_upsert(expected_version, &id, &base_url, &api_key))
        })
    }

    fn remove_provider(&self, expected_version: u64, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |core| core.registry_write(|r| r.provider_remove(expected_version, &id)))
    }

    fn models(&self) -> Result<Vec<ModelView>, String> {
        self.call(|core| Ok(core.registry().model_views()))
    }

    fn core_model(&self) -> Result<Option<String>, String> {
        self.call(|core| Ok(core.registry().core_model()))
    }

    fn upsert_model(
        &self,
        expected_version: u64,
        draft: crate::units::pure::registry_model::api::ModelDraft,
    ) -> Result<(), String> {
        // 保存前实测（原生工具与发送形状）与落盘判据都在 registry：本层只把它交到核心线程上跑。
        self.call(move |core| {
            core.registry_write(|r| {
                crate::units::business::catalog::registry::api::save_model(
                    r,
                    expected_version,
                    draft,
                )
            })
        })
    }

    fn remove_model(&self, expected_version: u64, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |core| core.registry_write(|r| r.model_remove(expected_version, &id)))
    }

    fn set_core_model(&self, expected_version: u64, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |core| core.registry_mut().core_set_model(expected_version, &id))
    }

    fn agents(&self) -> Result<Vec<AgentView>, String> {
        self.call(|core| Ok(core.registry().agent_views()))
    }

    fn agent_tools(&self) -> Result<Vec<AgentToolView>, String> {
        Ok(self
            .commands
            .agent_tools()
            .into_iter()
            .map(|c| AgentToolView {
                id: c.name.clone(),
                group: c.group.clone(),
                brief: c.brief.clone(),
            })
            .collect())
    }

    fn pick_agents(&self, names: &[String]) -> Result<Vec<AgentView>, String> {
        let names = names.to_vec();
        self.call(move |core| core.registry().pick_agents(&names))
    }

    fn upsert_agent(
        &self,
        expected_version: u64,
        name: &str,
        modules: &[String],
        model: &str,
        note: &str,
        chara: &str,
        tools: &[String],
    ) -> Result<(), String> {
        self.upsert_agent_with_connections(
            expected_version,
            name,
            modules,
            &[],
            model,
            note,
            chara,
            tools,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_agent_with_connections(
        &self,
        expected_version: u64,
        name: &str,
        modules: &[String],
        connections: &[String],
        model: &str,
        note: &str,
        chara: &str,
        tools: &[String],
    ) -> Result<(), String> {
        let (name, modules, connections, model, note, chara, tools) = (
            name.to_string(),
            modules.to_vec(),
            connections.to_vec(),
            model.to_string(),
            note.to_string(),
            chara.to_string(),
            tools.to_vec(),
        );
        // 保留名、模块存在性与系统工具合法性都在 registry 的保存用例里；
        // 清单、保留名与 agent 工具目录三样事实由这里各取一份给它。
        self.call(move |core| {
            let roster = core.modules_handle().roster();
            let reserved = core.reserved_agents();
            let allowed_tools = core.commands_handle().agent_tool_ids();
            let allowed_connections: Vec<String> = core
                .residents
                .connections()?
                .into_iter()
                .map(|c| c.id)
                .collect();
            let draft = crate::units::pure::registry_model::api::AgentDraft {
                name,
                modules,
                connections,
                model,
                note,
                chara,
                tools,
            };
            core.registry_write(|r| {
                crate::units::business::catalog::registry::api::save_agent(
                    r,
                    expected_version,
                    &draft,
                    &roster,
                    &reserved,
                    &allowed_tools,
                    &allowed_connections,
                )
            })
        })
    }

    fn remove_agent(&self, expected_version: u64, name: &str) -> Result<bool, String> {
        let name = name.to_string();
        self.call(move |core| core.registry_mut().agent_remove(expected_version, &name))
    }

    fn settings(&self) -> Result<AppSettings, String> {
        self.call(|core| Ok(core.registry().app_settings()))
    }

    fn set_settings(&self, expected_version: u64, app: AppSettings) -> Result<(), String> {
        self.call(move |core| core.set_app_settings(expected_version, app))
    }

    fn discover_models(&self, provider_id: &str) -> Result<Vec<String>, String> {
        let provider_id = provider_id.to_string();
        self.call(move |core| core.registry().discover_models(&provider_id))
    }

    fn probe_model_tools(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<crate::units::business::llm::api::ProbeOutcome, String> {
        let id = id.to_string();
        self.call(move |core| core.registry_mut().probe_model_tools(expected_version, &id))
    }

    fn probe_request_shape(
        &self,
        id: &str,
    ) -> Result<crate::units::business::llm::api::ShapeReport, String> {
        let id = id.to_string();
        self.call(move |core| core.registry().probe_request_shape(&id))
    }

    fn version(&self) -> u64 {
        self.call(|core| Ok(core.registry().version())).unwrap_or(0)
    }

    fn load_error(&self) -> Option<String> {
        self.call(|core| Ok(core.registry().load_error()))
            .ok()
            .flatten()
    }

    fn state(
        &self,
    ) -> Result<crate::units::business::catalog::registry::api::RegistryStateView, String> {
        self.call(|core| Ok(core.registry().state_view()))
    }
}

impl crate::units::business::turn_state::api::HistoryOps for Handle {
    fn list(&self) -> Result<Vec<HistoryView>, String> {
        // 读盘在调用线程：历史列表不占核心命令队列。
        Ok(self.lifecycle.history_list())
    }

    fn snapshot(
        &self,
    ) -> Result<Arc<crate::units::business::session_model::api::HistorySnapshot>, String> {
        // 读盘在调用线程：快照一次取齐列表与损坏条目，不占核心命令队列。
        self.lifecycle.history_snapshot()
    }

    fn open(&self, name: &str) -> Result<(SessionMeta, Vec<serde_json::Value>), String> {
        // 读盘在调用线程：历史回放不占核心命令队列。
        self.lifecycle.history_open(name)
    }

    fn delete(&self, name: &str) -> Result<bool, String> {
        let name = name.to_string();
        let started = std::time::Instant::now();
        // 读盘（子树、guest 租约、目录清单）在调用方线程算：不进核心队列，也不堵别的请求。
        let plan = self.lifecycle.delete_plan(&name)?;
        let plan_ms = started.elapsed().as_millis();
        // 核心线程只做内存账：复核运行态 → 移出内存 → 忘掉裁决队。
        let on_core = plan.clone();
        let t = std::time::Instant::now();
        self.call(move |core| core.lifecycle.delete_detach(&mut core.turn, &on_core))?;
        for sid in plan.subtree() {
            self.bus.forget(sid);
        }
        let core_ms = t.elapsed().as_millis();
        // 常驻服务与围栏授权都是带锁的共享端口：不在核心线程上做。
        let t = std::time::Instant::now();
        self.lifecycle.delete_reap_residents(&plan);
        let reap_ms = t.elapsed().as_millis();
        // 墓碑：整个顶层会话目录改名进回收区，立刻从列表与按名读取里消失（不等收尾）。
        let t = std::time::Instant::now();
        let retired = self.lifecycle.retire_plan(&plan)?;
        let retire_ms = t.elapsed().as_millis();
        // 停 guest / 删目录 / 撤树在后台做：HTTP 立即回执，页面不再等它。
        let t = std::time::Instant::now();
        self.lifecycle
            .spawn_delete(self.lifecycle.delete_tail(plan, retired));
        let spawn_ms = t.elapsed().as_millis();
        self.log.info(
            "lifecycle::delete_timing",
            &format!(
                "删除会话 {}：plan={}ms 核心(含排队)={}ms reap={}ms retire={}ms 起收尾={}ms 共={}ms",
                name,
                plan_ms,
                core_ms,
                reap_ms,
                retire_ms,
                spawn_ms,
                started.elapsed().as_millis()
            ),
        );
        Ok(true)
    }
}

impl crate::units::business::catalog::modules::api::ModulesOps for Handle {
    fn roster(&self) -> Result<Roster, String> {
        self.call(|core| Ok(core.modules_handle().roster()))
    }

    fn roster_view(
        &self,
    ) -> Result<crate::units::business::catalog::modules::api::RosterView, String> {
        // 一次核心往返取齐清单与启停：高频的状态快照不再按模块 / 服务逐个排队。
        self.call(|core| Ok(core.modules_handle().roster_view()))
    }

    fn module_enabled(&self, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |core| Ok(core.module_enabled(&id)))
    }

    fn config_values(
        &self,
        id: &str,
    ) -> Result<std::collections::BTreeMap<String, serde_json::Value>, String> {
        let id = id.to_string();
        self.call(move |core| core.modules_handle().config_values(&id))
    }

    fn version(&self) -> u64 {
        self.call(|core| Ok(core.modules_handle().version()))
            .unwrap_or(0)
    }

    fn load_error(&self) -> Option<String> {
        self.call(|core| Ok(core.modules_handle().load_error()))
            .ok()
            .flatten()
    }

    fn state(
        &self,
    ) -> Result<crate::units::business::catalog::modules::api::ModulesStateView, String> {
        self.call(|core| Ok(core.modules_handle().state_view()))
    }
}

impl LogOps for Handle {
    fn info(&self, at: &str, msg: &str) {
        self.log.info(at, msg)
    }

    fn warn(&self, at: &str, msg: &str) {
        self.log.warn(at, msg)
    }

    fn error(&self, at: &str, msg: &str) {
        self.log.error(at, msg)
    }
}
