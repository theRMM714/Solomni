//! 目的：建会话与控会话的动作：解析参数、补编模块、跑两段式、派发第一轮。
//! 管：create_session_call（建会话 + 派发）、control_session_call（停 / 继续 / 关闭）、build_new_session（参数解析）、read_session_view_action（会话树 / 主会话清单 / list_sessions 三个只读视图动作）。
//! 不管：会话怎么建（work）、guest 怎么拉（activation）、怎么派发（turn）。
//! 联动：execute_action 的建会话与控会话分支调它；调用者身份由动作表给出。

use super::*;

/// 目的：人的写版本动作的核心侧占位：Drop 时把 `sids` 从核心回合状态里释放。
/// 约束：占位成功后调用线程才做版本 IO；生成准入在占位期间拒绝这些会话。
pub(super) struct WorkWriteHold {
    pub(super) handle: Handle,
    pub(super) sids: Vec<String>,
}

impl Drop for WorkWriteHold {
    fn drop(&mut self) {
        if self.sids.is_empty() {
            return;
        }
        let sids = std::mem::take(&mut self.sids);
        let _ = self.handle.call(move |core| {
            core.turn.end_work_write(&sids);
            Ok(())
        });
    }
}

use crate::units::pure::registry_model::api::AgentMeta;

impl Handle {
    /// 目的：建会话的**唯一实现**——人经呈现层（没有父）与核心代理（有父）都走这条。
    /// 参数：`caller` 是调用者身份；`spec` 是规整后的载荷（父会话由机制填）。
    /// 返回：建出的会话与名单；开场事实已推上事件台。
    /// 错误：名字 / 档位 / 名单不成立时如实拒绝，不留半成品。
    pub(crate) fn create_session_call(
        &self,
        caller: &Caller,
        spec: &d::NewSession,
    ) -> Result<d::Created, String> {
        // agent 的 create_session 只有内联临时 agent 一种表面：权限、执行环境、工作区与工作树全部继承调用者会话，
        // 核心在这里拒绝任何越权字段；人类表面在 `build_new_session` 里可以给这些字段。
        if matches!(caller, Caller::Role { .. }) {
            let forbidden = spec.agent.is_some()
                || spec.tools.is_some()
                || spec.sandbox.is_some()
                || spec.permission.is_some()
                || spec.workspace.is_some()
                || spec.root.is_some()
                || spec.worktree
                || spec.context_docs.is_some();
            if forbidden {
                return Err(
                    "agent 的 create_session 只能内联标准预设 + 模块的临时 agent：不能设置持久 agent、权限、执行环境、工作区或工作树"
                        .to_string(),
                );
            }
            if spec.agents.len() != 1 {
                return Err("agent 的 create_session 只内联一个临时 agent".to_string());
            }
        }
        // 先补编：名单里声明了 `build:` 的模块若在目标环境还没有入口，就在这一段（调用方线程）编好——
        // 核心线程不陪着等编译器；编不成如实拒绝，不进入准备段（什么都不留下）。
        let sandbox = self.call({
            let spec = spec.clone();
            move |core| core.resolve_env(&spec)
        })?;
        let mut ids: Vec<String> = Vec::new();
        for a in &spec.agents {
            for m in &a.modules {
                if !ids.contains(m) {
                    ids.push(m.clone());
                }
            }
        }
        self.ensure_built(&ids, &sandbox)?;
        // **两段**：核心只做校验 / 占名 / 出计划（毫秒级）；起 guest 要等几十秒到几分钟，
        // 在这一段（调用方线程）上跑——核心线程因此不被占住，别的请求照常响应。
        let (prepared, boot) = self.call({
            let spec = spec.clone();
            move |core| core.prepare_session(&spec)
        })?;
        if let Some(boot) = boot
            && let Err(e) = boot.run()
        {
            let _ = self.call(move |core| {
                core.abort_session(prepared);
                Ok(())
            });
            return Err(e);
        }
        let (created, facts) = self.call(move |core| core.commit_session(prepared))?;
        self.publish(&created.session, facts);
        // 有父 = 核心代理建的子工作：**建好就开工**（没有流程以 task 为第一句；有流程开始跑流程）。
        if spec.parent.is_some() {
            self.record_notice(
                &created.session,
                SessionEvent::Notice(d::relay_note(d::MessageKind::Task)),
            );
            crate::units::business::turn::turn::api::spawn_detached_node(
                self,
                &created.session,
                &spec.task,
            );
        }
        let _ = caller;
        Ok(created)
    }

    /// 目的：控制会话的**唯一实现**——interrupt / stop / continue / archive / restore，
    ///   人经呈现层与核心代理都走这条。
    /// 返回：这一下的实际状态（如 `stopped:2` / `active` / `archived`），
    ///   不假装"停止了一个没在跑的会话"。
    pub(crate) fn control_session_call(
        &self,
        caller: &Caller,
        sid: &str,
        action: d::ControlAction,
        reason: &str,
    ) -> Result<String, String> {
        let why = if reason.trim().is_empty() {
            "（未填理由）"
        } else {
            reason
        };
        let note = d::control_note(action, why);
        // 「继续」在真正跑模型之前先把动作记下来：否则整轮生成结束前转录里没有任何痕迹，
        // 用户看到的只是"点了一下、什么都没发生"。停止/关闭仍按实际操作结果记。
        if action == d::ControlAction::Continue {
            self.record_notice(sid, SessionEvent::Notice(note.clone()));
        }
        let state = match action {
            d::ControlAction::Interrupt => {
                // 中断只取消在跑的生成：运行态不动，派发与唤醒照常（回执给实际停下的会话数）。
                let stopped = RuntimeOps::interrupt(self, sid);
                format!("interrupted:{}", stopped.len())
            }
            d::ControlAction::Stop => {
                // 走会话单元的停止：冻结整棵子树 + 级联中断在跑的生成（回执给实际停下的会话数）。
                let stopped = RuntimeOps::stop(self, sid);
                format!("stopped:{}", stopped.len())
            }
            d::ControlAction::Continue => match caller {
                // 人经呈现层：接着走的那一轮按常规生成跑完（与历史行为一致）。
                Caller::User => {
                    let _ = TurnOps::continue_flow(self, sid, Output::Final)?;
                    "active".to_string()
                }
                // 核心代理：解冻后**脱离调用方点火**——它不等子会话跑完，靠 observe / messages 回头看。
                Caller::Role { .. } => {
                    let resumed = self.call({
                        let s = sid.to_string();
                        move |core| core.turn.resume_subtree(&s)
                    })?;
                    if resumed {
                        crate::units::business::turn::turn::api::spawn_detached_continue(self, sid);
                    }
                    "active".to_string()
                }
            },
            d::ControlAction::Archive | d::ControlAction::Restore => {
                // meta 读写与子树枚举在调用线程；核心只做生成态占位（占位期间拒绝开始生成）。
                let sids = self.lifecycle.history_subtree(sid);
                let _hold = self.hold_work_write(sids)?;
                match action {
                    d::ControlAction::Archive => {
                        for s in self.lifecycle.history_subtree(sid) {
                            let mut m = self.lifecycle.history_meta(&s)?;
                            if m.run != RunState::Archived {
                                m.run = RunState::Archived;
                                self.lifecycle.history_save_meta(&m)?;
                            }
                        }
                        "archived".to_string()
                    }
                    d::ControlAction::Restore => {
                        for s in self.lifecycle.history_subtree(sid) {
                            let mut m = self.lifecycle.history_meta(&s)?;
                            if m.run != RunState::Active {
                                m.run = RunState::Active;
                                self.lifecycle.history_save_meta(&m)?;
                            }
                        }
                        "active".to_string()
                    }
                    _ => unreachable!("只处理归档 / 恢复"),
                }
            }
        };
        if action != d::ControlAction::Continue {
            self.record_notice(sid, SessionEvent::Notice(note));
        }
        Ok(state)
    }

    /// 目的：把呈现层给的参数规整成建会话载荷（持久 agent 用 `agent`，人类内联临时 agent 用 `agents`，可带完整系统工具清单）。
    pub(super) fn build_new_session(
        &self,
        args: &serde_json::Value,
    ) -> Result<d::NewSession, String> {
        let agent = args
            .get("agent")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let mut agents: Vec<crate::units::pure::registry_model::api::AgentMeta> = Vec::new();
        let mut inline_tools: Vec<String> = Vec::new();
        let allowed_tools = self.commands.agent_tool_ids();
        if let Some(arr) = args.get("agents").and_then(|v| v.as_array()) {
            for (i, a) in arr.iter().enumerate() {
                let obj = a
                    .as_object()
                    .ok_or_else(|| format!("agents[{}] 必须是对象", i))?;
                if obj.contains_key("ref") {
                    return Err(format!(
                        "agents[{}] 不接受 ref：用 --agent / agent 字段选已存 agent，或内联临时 agent",
                        i
                    ));
                }
                let name = obj
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if name.is_empty() {
                    return Err(format!("agents[{}] 缺少 name", i));
                }
                let modules = obj
                    .get("modules")
                    .and_then(|v| v.as_array())
                    .map(|m| {
                        m.iter()
                            .filter_map(|s| s.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let model = obj
                    .get("model")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string());
                let chara = obj
                    .get("chara")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if let Some(value) = obj.get("tools") {
                    let list = value
                        .as_array()
                        .ok_or_else(|| format!("agents[{}].tools 必须是系统工具 id 数组", i))?;
                    for item in list {
                        let tool = item
                            .as_str()
                            .ok_or_else(|| format!("agents[{}].tools 只能包含字符串", i))?;
                        if !allowed_tools.iter().any(|a| a == tool) {
                            return Err(format!(
                                "无此系统工具：{}（可选：{}）",
                                tool,
                                allowed_tools.join(" · ")
                            ));
                        }
                        if !inline_tools.iter().any(|t| t == tool) {
                            inline_tools.push(tool.to_string());
                        }
                    }
                }
                agents.push(AgentMeta::normalized(name, modules, model, chara, true));
            }
        }
        if agent.is_none() && agents.is_empty() {
            return Err(
                "至少要选一个已存 agent（agent）或内联一个临时 agent（agents）".to_string(),
            );
        }
        if agent.is_some() && !agents.is_empty() {
            return Err("agent 与内联 agents 只能二选一".to_string());
        }
        Ok(d::NewSession {
            agent,
            // 人类内联临时 agent 的工具面就是用户给的完整清单（空 = 不开放系统工具）；
            // 持久 agent 的清单从登记处视图取；agent 侧 create_session 由标准基座解析。
            tools: if agents.is_empty() {
                None
            } else {
                Some(inline_tools)
            },
            agents,
            task: args
                .get("task")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            request_id: args
                .get("request_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            name: args
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            sandbox: match args.get("sandbox") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| {
                    format!(
                        "sandbox 要是执行环境声明 {{policy, params, pins, acknowledge}}：{}",
                        e
                    )
                })?),
            },
            parent: None,
            permission: args
                .get("permission")
                .and_then(|v| v.as_str())
                .map(crate::units::pure::permission::api::ProfileId::parse)
                .transpose()?,
            workspace: args
                .get("workspace")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
            root: args
                .get("root")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(std::path::PathBuf::from),
            worktree: args
                .get("worktree")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            context_docs: match args.get("context_docs") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value::<Vec<String>>(v.clone()).map_err(|e| {
                        format!("context_docs 要是字符串数组（工作根下的相对路径）：{}", e)
                    })?,
                ),
            },
        })
    }
}

impl Handle {
    /// 目的：三个只读视图动作的唯一实现：`session_tree` / `session_list` 只给人，`list_sessions` 只给会话内的 agent（只回调用者所在树）。
    /// 约束：不改任何状态、不读转录正文；跨调用者表面的拒绝在这里统一给出。
    pub(super) fn read_session_view_action(
        &self,
        id: &str,
        caller: &Caller,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        match id {
            "session_tree" => {
                if matches!(caller, Caller::Role { .. }) {
                    return Err("session_tree 只给人用，不进入 agent 工具面".to_string());
                }
                let sid = args
                    .get("session")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let view = self.call({
                    let sid = sid.clone();
                    move |core| core.session_tree(&sid)
                })?;
                Ok(CommandResult::Done(
                    serde_json::to_value(view).map_err(|e| e.to_string())?,
                ))
            }
            "session_list" => {
                if matches!(caller, Caller::Role { .. }) {
                    return Err("session_list 只给人用，不进入 agent 工具面".to_string());
                }
                let view = self.call(|core| core.session_list())?;
                Ok(CommandResult::Done(
                    serde_json::to_value(view).map_err(|e| e.to_string())?,
                ))
            }
            "list_sessions" => {
                let Caller::Role { work, .. } = caller else {
                    return Err("list_sessions 只在会话内给 agent 用".to_string());
                };
                let work = work.clone();
                let view = self.call(move |core| core.session_tree(&work))?;
                Ok(CommandResult::Done(
                    serde_json::to_value(view).map_err(|e| e.to_string())?,
                ))
            }
            other => Err(format!("不是只读会话视图动作：{other}")),
        }
    }
}
