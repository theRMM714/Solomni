//! 目的：动作分发：一张动作表 → 参数校验 → 授权 → 执行 → 审计，全部只在这里发生一次。
//! 管：base64 解码、授权与审计、execute_action 的总分发，以及建会话用例的准备与提交。
//! 不管：登记处动作的字段怎么落（registry 能力）、模块工具怎么跑（tools）、建会话的用例本体（work）。
//! 联动：会话类动作转 session 子模块，模块工具类转 module 子模块，登记处类转 registry 子模块。

use super::*;
use crate::kernel::api::clock;
use crate::units::business::catalog::secrets::api::SecretOwner;
use crate::units::business::versions::api::{
    DiffRequest, DiffScope, commit_id_arg, render_add, render_commit, render_diff, render_ignore,
    render_log, render_pull, render_push, render_restore, render_show, render_show_file,
    render_status, render_sync, str_list,
};
use crate::units::pure::registry_model::api::AgentMeta;

// 三个子模块各管一类动作：建会话 / 模块工具 / 登记处。
mod local_cli;
mod module;
mod registry;
mod session;

/// 目的：版本动作的 session_id 必填（人的入口按会话寻址；会话内工具面由上下文给，不走这里）。
fn version_sid(args: &serde_json::Value) -> Result<String, String> {
    let sid = args
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if sid.is_empty() {
        return Err("这个动作要给 session_id（看 / 操作哪条会话）".to_string());
    }
    Ok(sid)
}

/// 目的：取可选字符串参数（缺省 / 空串 = None）。
fn str_arg_opt(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 极简 base64 解码（上传动作的参数是 base64；标准字母表，容忍换行与缺失填充）。
fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err("base64 含非法字符".to_string()),
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// 目的：绑定外部根是用户的信任决定：动作面要求显式 confirm=true（TUI 的信任门 / Web 选目录对话框负责问）。
fn root_trust(args: &serde_json::Value) -> Result<(), String> {
    let root = args
        .get("root")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if root.is_empty()
        || args
            .get("confirm")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    {
        return Ok(());
    }
    Err("绑定外部目录要显式确认：args.confirm=true（把这个目录登记为工作区）".to_string())
}

/// 目的：人的写版本动作的核心侧占位：Drop 时把 `sids` 从核心回合状态里释放。
/// 约束：占位成功后调用线程才做版本 IO；生成准入在占位期间拒绝这些会话。
struct WorkWriteHold {
    handle: Handle,
    sids: Vec<String>,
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

impl Handle {
    /// 目的：人的写版本动作的核心短段：先核对子树无生成、再占住；版本 IO 在调用线程执行。
    fn hold_work_write(&self, sids: Vec<String>) -> Result<WorkWriteHold, String> {
        let on_core = sids.clone();
        self.call(move |core| core.turn.begin_work_write(&on_core))?;
        Ok(WorkWriteHold {
            handle: self.clone(),
            sids,
        })
    }

    /// 目的：授权不再按调用者身份分叉：命令可见性由开放配置与工具面决定，分发器只记录审计。
    fn authorize_action(&self, _id: &str, _caller: &Caller) -> Result<(), String> {
        Ok(())
    }

    /// 目的：一次动作的审计记录（同一处产出）：谁、调了什么、成没成。模型侧另有工具行。
    fn audit_action(&self, caller: &Caller, id: &str, ok: bool, detail: &str) {
        let who = match caller {
            Caller::User => "user".to_string(),
            Caller::Role { role, work, agent } => format!("{}（{}/{}）", role, work, agent),
        };
        self.log.info(
            "action",
            &crate::units::pure::exec_model::api::action_audit(&who, id, ok, detail),
        );
    }

    /// 目的：一次动作的执行体（授权与参数校验已在 `act` 里做完）。
    pub(super) fn execute_action(
        &self,
        id: &str,
        caller: &Caller,
        args: &serde_json::Value,
        out: Output,
    ) -> Result<CommandResult, String> {
        // 模块工具动作（动态，来自清单）先于静态表分派。
        if id.starts_with("module.") {
            // 静态模块工具优先（保持既有语义）；不是静态工具时，看它是不是已启动常驻服务的操作。
            if self.module_action(id).is_err()
                && let Some((module, service, op)) = self.service_action(id)?
            {
                self.authorize_module(caller)?;
                let receipt = self.residents.call(&module, &service, &op, args)?;
                return Ok(CommandResult::Done(
                    serde_json::json!({ "ok": receipt.ok, "output": receipt.output }),
                ));
            }
            return self.run_module_action(caller, id, args);
        }
        if let Some(result) = local_cli::try_run(id, caller, args) {
            return result;
        }
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        match id {
            "session_create" | "create_session" => {
                root_trust(args)?;
                let spec = self.build_new_session(args)?;
                let created = self.create_session_call(caller, &spec)?;
                Ok(CommandResult::Done(
                    serde_json::json!({ "sid": created.session, "agents": created.agents }),
                ))
            }
            "session_tree" | "session_list" | "list_sessions" => {
                self.read_session_view_action(id, caller, args)
            }
            "fork_session" => {
                let sid = s("session_id");
                let line = args
                    .get("line")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "fork_session 需要 line（消息行 id）".to_string())?;
                let (meta, _anchor) = self.call({
                    let sid = sid.clone();
                    move |core| core.session_ops.fork_source(&sid, line)
                })?;
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{}-fork", meta.name));
                let spec = d::NewSession {
                    agent: None,
                    tools: Some(meta.spec.tools.clone()),
                    agents: meta.agents.clone(),
                    task: String::new(),
                    request_id: String::new(),
                    name: Some(name),
                    sandbox: Some(meta.sandbox.clone()),
                    parent: None,
                    permission: meta
                        .permission
                        .ceiling
                        .as_ref()
                        .and_then(|layer| layer.profile),
                    workspace: Some(meta.workspace.id.clone()),
                    root: None,
                    worktree: meta.worktree,
                    context_docs: Some(meta.context_docs.clone()),
                };
                let created = self.create_session_call(caller, &spec)?;
                let new_sid = created.session.clone();
                let events = self.call({
                    let new_sid = new_sid.clone();
                    let sid = sid.clone();
                    move |core| core.session_ops.finish_fork(&new_sid, &sid, line)
                })?;
                self.bus.push_snapshot(&new_sid, events);
                Ok(CommandResult::Done(
                    serde_json::json!({ "sid": new_sid, "agents": created.agents }),
                ))
            }
            "create_workspace" => {
                // 工作区先于会话：这里只落工作区（显示名 / 策略 / 可选外部根），不建任何会话。
                // 外部根给了就是默认显示名的来源（目录名），name 可覆盖显示名；识别与复用按根，由 work 用例规范化并复核。
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string);
                let root = args
                    .get("root")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map(std::path::PathBuf::from);
                root_trust(args)?;
                let spec = crate::units::business::workspace::api::WorkspaceSpec { name, root };
                let view = self.call(move |core| core.create_workspace(spec))?;
                Ok(CommandResult::Done(serde_json::json!(view)))
            }
            "delete_workspace" => {
                // 删工作区是破坏性动作：连它下面的所有会话（含归档）一起删，外部根里的文件不动。
                let id = s("workspace");
                let out = self.delete_workspace_off_core(&id)?;
                Ok(CommandResult::Done(out))
            }
            "rename_workspace" => {
                // 只改显示名：id 是内部存储键不动，会话按 id 的引用不受影响；显示名允许重名。
                let id = s("workspace");
                let name = s("name");
                let view = self.call(move |core| core.rename_workspace(&id, &name))?;
                Ok(CommandResult::Done(serde_json::json!(view)))
            }
            "rebind_workspace_root" => {
                // 换外部根：落点身份相同无缝换绑；身份不同须 confirm 显式确认（真的是另一个目录）。
                let id = s("workspace");
                let root = std::path::PathBuf::from(s("root"));
                let confirm = args
                    .get("confirm")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let view =
                    self.call(move |core| core.rebind_workspace_root(&id, &root, confirm))?;
                Ok(CommandResult::Done(serde_json::json!(view)))
            }
            "reveal_workspace_root" => {
                // 在文件夹显示：fire-and-forget 拉起宿主文件管理器；外部根失联如实报错。
                let id = s("workspace");
                let root = self.call(move |core| core.reveal_workspace_root(&id))?;
                Ok(CommandResult::Done(serde_json::json!({ "root": root })))
            }
            "work_history_squash" => {
                let work = s("work");
                let message = s("message");
                let req = crate::units::business::versions::api::HistorySquashRequest {
                    range: crate::units::business::versions::api::HistorySquashRange::All,
                    message,
                    author: "user".to_string(),
                    time: crate::kernel::api::procs::unix_seconds(),
                };
                let sids = self.work_ops.work_subtree_sids(&work);
                let _hold = self.hold_work_write(sids)?;
                let report = self.work_ops.work_history_squash(&work, &req)?;
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "report": report }),
                ))
            }
            "send_message" => {
                // 整段输入恰好是 `/compact`：命令走动作，不把命令本身发给模型。
                // 服务端收口，Web 旧缓存 / CLI 直接输入也能触发。
                if s("text").trim() == "/compact" {
                    return TurnOps::compact(self, &s("session_id")).map(CommandResult::Advanced);
                }
                TurnOps::say(self, &s("session_id"), &s("text"), out).map(CommandResult::Advanced)
            }
            "multi_node" => {
                let Caller::Role { work, .. } = caller else {
                    return Err("multi_node 只能在会话的工具调用里使用".to_string());
                };
                let out =
                    crate::units::business::turn::turn::api::multi_node_start(self, work, args)?;
                Ok(CommandResult::Done(out))
            }
            "submit_report" => {
                let schema = self.book.get("submit_report");
                let outcome = crate::units::business::turn::turn::api::report_outcome(
                    schema,
                    &serde_json::to_string(args).unwrap_or_default(),
                );
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": outcome.ok,
                    "output": outcome.output,
                })))
            }
            "set_module_enabled" => {
                let id = s("module");
                let on = args
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.modules.set_module_enabled(&id, on)?;
                // 模块下线 → 它的常驻服务全部停掉（服务不能再跑在一个已下线的模块上）。
                if !on {
                    let roster = self.modules.roster();
                    if let Some(m) = roster.modules.iter().find(|m| m.manifest.id == id) {
                        for name in m.manifest.services.keys() {
                            let _ = self.residents.stop(&id, name);
                        }
                    }
                }
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "trust_module" => {
                self.modules.trust_module(&s("module"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "untrust_module" => {
                let id = s("module");
                // 先收集它的常驻服务：撤销之后清单里就看不到这个模块了。
                let roster = self.modules.roster();
                let services: Vec<String> = roster
                    .modules
                    .iter()
                    .find(|m| m.manifest.id == id)
                    .map(|m| m.manifest.services.keys().cloned().collect())
                    .unwrap_or_default();
                self.modules.untrust_module(&id)?;
                for name in services {
                    let _ = self.residents.stop(&id, &name);
                }
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "control_resident" => {
                let module = s("module");
                let name = s("name");
                let lease = s("lease");
                match s("action").as_str() {
                    "start" => {
                        let list = self.residents.start(&module, &name, &lease)?;
                        let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                        Ok(CommandResult::Done(
                            serde_json::json!({ "ok": true, "operations": names }),
                        ))
                    }
                    "stop" => {
                        self.residents.stop(&module, &name)?;
                        Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
                    }
                    "enable" => {
                        self.modules.set_service_enabled(&module, &name, true)?;
                        let list = self.residents.start(&module, &name, &lease)?;
                        let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                        Ok(CommandResult::Done(
                            serde_json::json!({ "ok": true, "operations": names }),
                        ))
                    }
                    "disable" => {
                        self.residents.stop(&module, &name)?;
                        self.modules.set_service_enabled(&module, &name, false)?;
                        Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
                    }
                    other => Err(format!(
                        "control_resident 不支持的动作：{}（可用：start / stop / enable / disable）",
                        other
                    )),
                }
            }
            "activate_session" => {
                let view = RuntimeOps::activate(self, &s("session_id"))?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "session": view,
                })))
            }
            // 只读诊断：准备（定位租约）在核心线程，采样（guest 里两轮 /proc）在调用方线程。
            "guest_diagnose" => {
                let sid = s("session_id");
                let job = self.call(move |core| core.prepare_guest_diagnose(&sid))?;
                let report = job.run()?;
                let value = serde_json::to_value(&report)
                    .map_err(|e| format!("诊断结果序列化失败：{}", e))?;
                Ok(CommandResult::Done(value))
            }
            // 工具面诊断：按会话 meta 与开放配置重算一席的面，说清判定与孤儿 id（只读，不动会话）。
            "explain_tools" => {
                let sid = s("session_id");
                let agent = s("agent");
                let report = self.call(move |core| core.explain_tools(&sid, &agent))?;
                let value = serde_json::to_value(&report)
                    .map_err(|e| format!("工具面报告序列化失败：{}", e))?;
                Ok(CommandResult::Done(value))
            }
            "control_session" => {
                let action = d::ControlAction::parse(&s("action"))?;
                let reason = s("reason");
                let state = self.control_session_call(caller, &s("session_id"), action, &reason)?;
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "state": state }),
                ))
            }
            // **唯一的回答口**：带卡片 id + 选项 id（+ 附言），校验属于当时那张卡的选项集。
            "answer_card" => self
                .answer_card(&s("session_id"), &s("card"), &s("option"), &s("note"))
                .map(CommandResult::Advanced),
            "compact" => TurnOps::compact(self, &s("session_id")).map(CommandResult::Advanced),
            "set_permission_profile" => {
                let sid = s("session_id");
                let profile = crate::units::pure::permission::api::ProfileId::parse(&s("profile"))?;
                self.call(move |core| core.set_permission_profile(&sid, profile))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "set_thinking" => {
                let sid = s("session_id");
                let level = s("level");
                self.call(move |core| core.set_thinking(&sid, &level))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "set_context_docs" => {
                let sid = s("session_id");
                // 名单是整份替换（不是增删一条）：界面提交的就是"用户最终勾中的那些"，顺序即注入顺序。
                let docs: Vec<String> = args
                    .get("docs")
                    .map(|v| serde_json::from_value::<Vec<String>>(v.clone()))
                    .transpose()
                    .map_err(|e| format!("docs 要是字符串数组（工作根下的相对路径）：{}", e))?
                    .ok_or_else(|| {
                        "缺少 docs：要一份字符串数组（空数组 = 不再跟踪）".to_string()
                    })?;
                self.call(move |core| core.set_context_docs(&sid, docs))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "edit_session" => {
                // 动作信封的 session_id 不属于编辑体：先摘掉再按严格 DTO 反序列化。
                let mut body = args.clone();
                if let Some(obj) = body.as_object_mut() {
                    obj.remove("session_id");
                }
                let edit: SessionEdit =
                    serde_json::from_value(body).map_err(|e| format!("编辑内容非法：{}", e))?;
                self.edit(&s("session_id"), edit)?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "upload_begin" => {
                let sid = s("session_id");
                let name = s("name");
                let size = args
                    .get("size")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "upload_begin 要给 size（文件字节数）".to_string())?;
                let overwrite = args
                    .get("overwrite")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                match self.upload_begin(&sid, &name, size, overwrite)? {
                    Some(t) => Ok(CommandResult::Done(serde_json::json!({
                        "ok": true,
                        "upload_id": t.upload_id,
                        "received": t.received,
                        "size": t.size,
                        "chunk_bytes": crate::units::business::versions::api::CHUNK_BYTES,
                    }))),
                    None => Ok(CommandResult::Done(serde_json::json!({
                        "ok": true,
                        "uploaded": false
                    }))),
                }
            }
            "upload_chunk" => {
                let upload_id = s("upload_id");
                let offset = args
                    .get("offset")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "upload_chunk 要给 offset（下一个字节的位置）".to_string())?;
                let data = s("data_base64");
                let cap = crate::units::business::versions::api::CHUNK_BYTES;
                let max_encoded = cap.div_ceil(3) * 4;
                if data.len() as u64 > max_encoded {
                    return Err(format!(
                        "上传分片过大（单片上限 {} MiB）",
                        cap / 1024 / 1024
                    ));
                }
                let bytes = base64_decode(&data)?;
                let t = self.upload_chunk(&upload_id, offset, &bytes)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "upload_id": t.upload_id,
                    "received": t.received,
                    "size": t.size
                })))
            }
            "upload_status" => {
                let t = self.upload_status(&s("upload_id"))?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "upload_id": t.upload_id,
                    "received": t.received,
                    "size": t.size
                })))
            }
            "upload_finish" => {
                let upload_id = s("upload_id");
                let name = str_arg_opt(args, "name");
                let overwrite = args
                    .get("overwrite")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let uploaded = self.upload_finish(&upload_id, name.as_deref(), overwrite)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "uploaded": uploaded
                })))
            }
            "upload_abort" => {
                self.upload_abort(&s("upload_id"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            // —— 共享区版本工具：与会话内工具面同一份声明、同一份用例、同一份回执（两个适配器，事实同源）。 ——
            "work_status" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let r = self.work_ops.work_status(&sid, agent.as_deref())?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_status(&r), "status": r
                })))
            }
            "work_log" => {
                let sid = version_sid(args)?;
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let before = commit_id_arg(args, "before")?;
                let r = self.work_ops.work_log(&sid, limit, before)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_log(&r), "log": r
                })))
            }
            "work_history_targets" => {
                let sid = version_sid(args)?;
                let r = self.work_ops.work_history_targets(&sid)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "targets": r
                })))
            }
            "work_history_page" => {
                let sid = version_sid(args)?;
                let worktree = s("worktree");
                if worktree.is_empty() {
                    return Err(
                        "work_history_page 要先给 worktree（从 work_history_targets 选择）"
                            .to_string(),
                    );
                }
                let page = args.get("page").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
                let page_size =
                    args.get("page_size").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let view = str_arg_opt(args, "view");
                let r = self.work_ops.work_history_page(
                    &sid,
                    &worktree,
                    page,
                    page_size,
                    view.as_deref(),
                )?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "history": r
                })))
            }
            "work_show" => {
                let sid = version_sid(args)?;
                let commit = commit_id_arg(args, "commit")?
                    .ok_or_else(|| "work_show 要给 commit（提交号）".to_string())?;
                let mut v = match str_arg_opt(args, "path") {
                    Some(p) => {
                        let r = self.work_ops.work_commit_file(&sid, commit, &p)?;
                        serde_json::json!({ "output": render_show_file(&r), "file": r })
                    }
                    None => {
                        let r = self.work_ops.work_commit_view(&sid, commit)?;
                        serde_json::json!({ "output": render_show(&r), "commit": r })
                    }
                };
                v["ok"] = serde_json::json!(true);
                Ok(CommandResult::Done(v))
            }
            "work_diff" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let scope = DiffScope::parse(
                    args.get("scope")
                        .and_then(|v| v.as_str())
                        .unwrap_or("working"),
                )?;
                let req = DiffRequest {
                    scope,
                    paths: str_list(args, "paths")?,
                    commit: commit_id_arg(args, "commit")?,
                };
                let r = self.work_ops.work_diff(&sid, agent.as_deref(), &req)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_diff(&r), "diff": r
                })))
            }
            "work_pull" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let target = self.work_ops.work_write_target(&sid, agent.as_deref())?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_pull(&target)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_pull(&r), "pull": r
                })))
            }
            "work_sync" => {
                let sid = version_sid(args)?;
                let paths = str_list(args, "paths")?;
                let target = self.work_ops.work_write_target(&sid, None)?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_sync(&target, &paths)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_sync(&r), "sync": r
                })))
            }
            "work_restore" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let paths = str_list(args, "paths")?;
                let target = self.work_ops.work_write_target(&sid, agent.as_deref())?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_restore(&target, &paths)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_restore(&r), "restore": r
                })))
            }
            "work_add" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let paths = str_list(args, "paths")?;
                let target = self.work_ops.work_write_target(&sid, agent.as_deref())?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_add(&target, &paths)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_add(&r)
                })))
            }
            "work_commit" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let message = str_arg_opt(args, "message").unwrap_or_default();
                let target = self.work_ops.work_write_target(&sid, agent.as_deref())?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_commit_staged(&target, &message)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_commit(&r)
                })))
            }
            "work_push" => {
                let sid = version_sid(args)?;
                let agent = str_arg_opt(args, "agent");
                let accept = str_list(args, "accept_main_loss")?;
                let target = self.work_ops.work_write_target(&sid, agent.as_deref())?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_push_branch(&target, &accept)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_push(&r)
                })))
            }
            "work_ignore" => {
                let sid = version_sid(args)?;
                let op = str_arg_opt(args, "op").unwrap_or_else(|| "list".to_string());
                let patterns = str_list(args, "patterns")?;
                let target = self.work_ops.work_write_target(&sid, None)?;
                let _hold = self.hold_work_write(target.sids.clone())?;
                let r = self.work_ops.work_ignore(&target, &op, &patterns)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true, "output": render_ignore(&r)
                })))
            }
            // 隐秘字段：值只进去、永不回显；不放模块工具面（agent 不需要写值）。
            "set_secret" => {
                let owner = SecretOwner::Module(s("module"));
                self.secrets.set(&owner, &s("name"), &s("value"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "clear_secret" => {
                let owner = SecretOwner::Module(s("module"));
                self.secrets.clear(&owner, &s("name"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "secrets_status" => Ok(CommandResult::Done(
                serde_json::json!({ "status": self.secrets.status() }),
            )),
            "init_secrets" => {
                self.secrets.init_with_passphrase(&s("passphrase"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "unlock_secrets" => {
                self.secrets.unlock(&s("passphrase"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "set_secret_recovery" => {
                self.secrets.set_recovery(&s("passphrase"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "clear_secret_recovery" => {
                self.secrets.clear_recovery()?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            // 模块配置表单：非秘密值落私有区 config.json；秘密值走隐秘字段通道（只写、不回显）。
            "set_module_config" => {
                let module = s("module");
                let roster = self.modules.roster();
                let m = roster
                    .modules
                    .iter()
                    .find(|m| m.manifest.id == module)
                    .ok_or_else(|| format!("清单里没有模块 {}", module))?;
                let decl = m
                    .manifest
                    .config
                    .as_ref()
                    .ok_or_else(|| format!("模块 {} 没有声明配置", module))?;
                let mut writes: Vec<(String, String)> = Vec::new();
                if let Some(raw) = args.get("secrets") {
                    let Some(obj) = raw.as_object() else {
                        return Err("set_module_config 的 secrets 必须是对象".to_string());
                    };
                    for (name, value) in obj {
                        let field = config_secret_field(decl, name)?;
                        writes.push((name.clone(), secret_text(field, value)?));
                    }
                }
                let mut clears: Vec<String> = Vec::new();
                if let Some(raw) = args.get("clear") {
                    let Some(arr) = raw.as_array() else {
                        return Err("set_module_config 的 clear 必须是数组".to_string());
                    };
                    for value in arr {
                        let Some(name) = value.as_str() else {
                            return Err("set_module_config 的 clear 只能含字符串".to_string());
                        };
                        config_secret_field(decl, name)?;
                        clears.push(name.to_string());
                    }
                }
                let mut values: std::collections::BTreeMap<String, serde_json::Value> =
                    std::collections::BTreeMap::new();
                if let Some(raw) = args.get("values") {
                    let Some(obj) = raw.as_object() else {
                        return Err("set_module_config 的 values 必须是对象".to_string());
                    };
                    for (name, value) in obj {
                        match decl.field(name) {
                            Some(field) if field.secret => {
                                return Err(format!(
                                    "字段 {} 是秘密字段：请放在 secrets 里，不要写进 values",
                                    name
                                ));
                            }
                            Some(_) => {
                                values.insert(name.clone(), value.clone());
                            }
                            None => return Err(format!("配置里没有声明字段 {}", name)),
                        }
                    }
                }
                self.modules.save_config(&module, &values)?;
                let owner = SecretOwner::Module(module.clone());
                for name in clears {
                    self.secrets.clear(&owner, &name)?;
                }
                for (name, value) in writes {
                    if value.is_empty() {
                        self.secrets.clear(&owner, &name)?;
                    } else {
                        self.secrets.set(&owner, &name, &value)?;
                    }
                }
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "reset_module_config" => {
                let module = s("module");
                let roster = self.modules.roster();
                let m = roster
                    .modules
                    .iter()
                    .find(|m| m.manifest.id == module)
                    .ok_or_else(|| format!("清单里没有模块 {}", module))?;
                let Some(decl) = m.manifest.config.as_ref() else {
                    return Err(format!("模块 {} 没有声明配置", module));
                };
                let names: Vec<String> = decl.secret_fields().map(|f| f.key.clone()).collect();
                self.modules.reset_config(&module)?;
                let owner = SecretOwner::Module(module.clone());
                for name in names {
                    self.secrets.clear(&owner, &name)?;
                }
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            // 请求记录：只读、只给人看；不按会话过滤（记录本身就是全局的）。
            "prompt_history" => {
                let seq = args.get("seq").and_then(|v| v.as_u64());
                let out = self.call(move |core| match seq {
                    Some(seq) => core
                        .llm
                        .prompt_history_get(seq)
                        .map(|r| serde_json::json!(r))
                        .ok_or_else(|| format!("没有这条请求记录：{}", seq)),
                    None => Ok(serde_json::json!(core.llm.prompt_history())),
                })?;
                Ok(CommandResult::Done(out))
            }
            // 文件域 / 协作动词 / 核心操作这些动作由成员工具循环执行，不经分发器。
            // 登记处动作（供应商 / 密钥 / 模型 / agent / 设置）：产品级资源，只给人用。
            "upsert_provider"
            | "remove_provider"
            | "discover_models"
            | "upsert_model"
            | "remove_model"
            | "set_core_model"
            | "probe_model_tools"
            | "probe_request_shape"
            | "upsert_agent"
            | "remove_agent"
            | "set_settings" => self.execute_registry(id, args),
            other => Err(format!("这个动作不由分发器执行：{}", other)),
        }
    }
}

impl CommandOps for Handle {
    /// 目录：只列**人的命令面**，并给出此刻可不可用（人经呈现层按它渲染，不写第二份清单）。
    fn list(&self, _caller: &Caller, _sid: Option<&str>) -> Result<Vec<CommandView>, String> {
        let mut out = Vec::new();
        // 静态目录直接来自唯一命令目录：CLI、TUI、Web 与 Agent 看的是同一份声明。
        for cmd in self.commands.commands() {
            if cmd.visibility != "user" {
                continue;
            }
            let desc = cmd.desc.clone().unwrap_or_else(|| cmd.brief.clone());
            out.push(CommandView {
                id: cmd.name.clone(),
                desc,
                params: cmd
                    .params
                    .iter()
                    .flatten()
                    .map(|(name, p)| CommandParamView::of(name, p))
                    .collect(),
                available: true,
                reason: String::new(),
            });
        }
        // 模块工具动作（动态，来自清单）：模块声明的每个工具都是一条动作，人可直接跑。
        // 会话里的模块工具由成员循环执行——那是同一个声明、同一个执行面的另一个适配器。
        if let Ok(roster) = self.call(|core| Ok(core.modules_handle().roster())) {
            let missing = self.unavailable_modules();
            for m in &roster.modules {
                for (tool, decl) in &m.manifest.tools {
                    let mut params: Vec<CommandParamView> = match decl.schema() {
                        Some(schema) => schema
                            .params
                            .iter()
                            .flatten()
                            .map(|(name, p)| CommandParamView::of(name, p))
                            .collect(),
                        None => Vec::new(),
                    };
                    params.push(CommandParamView {
                        name: "workspace".to_string(),
                        ty: "string".to_string(),
                        required: false,
                        desc: "工作目录（绝对路径）；省略 = 模块自己的 userdata/".to_string(),
                        default: None,
                        min: None,
                        max: None,
                        values: None,
                        positional: None,
                    });
                    let (available, reason) = match missing.get(&m.manifest.id) {
                        Some(caps) => (false, format!("缺运行能力：{}", caps.join("、"))),
                        None => (true, String::new()),
                    };
                    out.push(CommandView {
                        id: format!("module.{}.{}", m.manifest.id, tool),
                        desc: decl.desc.clone(),
                        params,
                        available,
                        reason,
                    });
                }
            }
            // 已就绪常驻服务的操作：也是一条动态模块动作（id = module.<模块>.<服务>.<操作>）。
            // 未启动的服务不出现（操作是跑起来才发现的）；呈现层因此不必另建一份清单。
            for view in self.residents.services().unwrap_or_default() {
                if view.state != crate::units::business::residents::api::ServiceState::Ready {
                    continue;
                }
                for op in &view.operations {
                    out.push(CommandView {
                        id: format!("module.{}.{}.{}", view.module, view.name, op.name),
                        desc: op.description.clone(),
                        params: Vec::new(),
                        available: true,
                        reason: String::new(),
                    });
                }
            }
        }
        Ok(out)
    }

    /// 一次动作：只认人的命令面 → 参数按声明校验 → 按调用者身份授权 → 执行 → 审计。CLI 与 Web 共用这一份。
    fn execute(&self, call: CommandCall) -> Result<CommandResult, String> {
        let id = call.id.clone();
        let caller = call.caller.clone();
        // 模块工具动作是**动态动作**（来自清单，不在静态表里）：授权与参数校验都在它自己的实现里。
        let r = if id.starts_with("module.") {
            self.execute_action(&id, &caller, &call.args, call.out)
        } else {
            let schema = self.book.get(&id).cloned().or_else(|| {
                self.commands
                    .commands()
                    .iter()
                    .find(|c| c.name == id)
                    .map(|c| solomni_cli::ToolSchema {
                        desc: c.desc.clone().unwrap_or_else(|| c.brief.clone()),
                        params: c.params.clone(),
                        parallel: c.parallel,
                    })
            });
            match schema {
                None => Err(format!("未知动作：{}", id)),
                Some(schema) => {
                    let mut args = call.args;
                    // `compact` 在册子里是**压缩回合的模型工具**（必填 summary）；用户动作只带信封里的
                    // session_id，不能拿工具参数来校验动作。授权按调用者身份，不按这张表的字段。
                    let checked = if id == "compact" {
                        Ok(())
                    } else {
                        schema
                            .check(&args)
                            .map_err(|fault| solomni_cli::fault_text(&id, &schema, &fault))
                    };
                    match checked {
                        Err(e) => Err(e),
                        Ok(()) => {
                            schema.apply_defaults(&mut args);
                            self.authorize_action(&id, &caller)
                                .and_then(|_| self.execute_action(&id, &caller, &args, call.out))
                        }
                    }
                }
            }
        };
        match &r {
            Ok(_) => self.audit_action(&caller, &id, true, ""),
            Err(e) => self.audit_action(&caller, &id, false, e),
        }
        r
    }
}

/// 目的：建会话的缺省名——顶层 `{agent 名}-{本地到分钟}`，子会话 `{父}--{agent 名}`。
/// 约束：名字从载荷里取，不把预设名硬编码进代码；时间戳到分钟，重名由 `unique_work_name` 加尾号解决。
pub(crate) fn derived_session_name(spec: &d::NewSession) -> String {
    let label = spec
        .agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            spec.agents
                .first()
                .map(|a| a.name.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            let request = spec.request_id.trim();
            if request.is_empty() {
                "work".to_string()
            } else {
                format!("w-{}", request)
            }
        });
    match &spec.parent {
        Some(parent) => format!("{}--{}", parent, label),
        None => format!("{}-{}", label, clock::local_stamp()),
    }
}

/// 目的：一次建会话的准备结果（两段之间的交接物）。
pub(crate) struct PreparedSession {
    work: crate::units::business::session_ops::api::PreparedSession,
}

impl Core {
    /// 目的：规整一次建会话的**执行环境**：有父沿用父会话的声明，顶层必须由人给出策略 id。
    /// 参数：`spec` = 规整后的载荷。
    /// 返回：执行环境声明（策略 id + 定版表 + 参数）。
    /// 错误：策略没登记、或父会话的声明读不出来。
    /// 约束：与准备段同一份判据（准备段也调它）——创建前的补编因此按同一个执行环境编。
    pub(crate) fn resolve_env(&self, spec: &d::NewSession) -> Result<SandboxDecl, String> {
        if let Some(p) = spec.parent.as_deref() {
            return Ok(self.history.meta(p)?.sandbox.clone());
        }
        match &spec.sandbox {
            // 人给的声明原样用：策略 id、参数（如虚拟根）与定版都在里面，核心不再二次拼装。
            Some(d) => Ok(d.clone()),
            // 执行环境是创建会话的必选项：没有全局默认值可回落。
            None => Err(
                "创建会话必须选择执行环境（sandbox）；可用策略见 GET /api/state 的 sandbox_choices"
                    .to_string(),
            ),
        }
    }

    /// 目的：建会话的第一段（核心，毫秒级）——规整载荷、占名、备好工作区与计划。
    /// 返回：准备结果 + 可选的那段"要等 guest"的活（虚拟机档才有）。
    pub(crate) fn prepare_session(
        &mut self,
        spec: &d::NewSession,
    ) -> Result<(PreparedSession, Option<GuestBoot>), String> {
        let parent = spec.parent.clone();
        let agents: Vec<AgentMeta> = spec
            .agents
            .iter()
            .map(|a| {
                AgentMeta::normalized(
                    a.name.clone(),
                    a.modules.clone(),
                    a.model.clone(),
                    a.chara.clone(),
                    a.transient,
                )
            })
            .collect();
        // 名字：点名就用它（撞名加尾号），否则派生（子会话按父 + agent 名，顶层按预设 id + 本地到分钟）。
        let derived = derived_session_name(spec);
        let name = match spec
            .name
            .as_ref()
            .map(|n| n.trim())
            .filter(|n| !n.is_empty())
        {
            Some(n) => self.unique_work_name(n, &derived),
            None => self.unique_work_name(&derived, "work"),
        };
        // 环境属于主会话：有父就整段沿用父会话的 TargetSpec（档位 / 虚拟根 / 网络 / 定版），
        // 不给子会话留任何单独覆盖的入口。顶层仍由人经呈现层给档位与虚拟根。
        let sandbox = self.resolve_env(spec)?;
        // 本次需求：给了就带上（有流程的会话必须有，判定在 work 的准备段）。
        let task = spec.task.trim();
        let task = (!task.is_empty()).then(|| task.to_string());
        let work = SessionSpec {
            name,
            agent: spec.agent.clone(),
            tools: spec.tools.clone(),
            agents,
            task,
            sandbox,
            permission: spec.permission,
            // 工作区是**已有实体**的 id：会话挂进去，不在这里造目录。
            workspace: spec
                .workspace
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            // 外部根是**工作区**的属性：只有新建工作区时才有意义（加进已有工作区时由它决定）。
            root: spec.root.clone(),
            worktree: spec.worktree,
            context_docs: spec.context_docs.clone(),
        };
        // 有父 = 子工作（`create_work_inner` 直接给 parent）；没有父 = 顶层会话，走同一个入口包装。
        let prepared = match parent.as_deref() {
            Some(p) => self.prepare_work(work, Some(p))?,
            None => self.prepare_work(work, None)?,
        };
        Ok((PreparedSession { work: prepared.0 }, prepared.1))
    }

    /// 目的：建会话的第二段（核心）——装配会话对象、落盘身份、开场事实。
    pub(crate) fn commit_session(
        &mut self,
        prepared: PreparedSession,
    ) -> Result<(d::Created, Vec<SessionEvent>), String> {
        let opened = self.commit_work(prepared.work)?;
        Ok((
            d::Created {
                session: opened.sid,
                agents: opened.agents,
            },
            opened.facts,
        ))
    }

    /// 目的：建会话失败时撤销准备段（占名与空工作区目录）。
    pub(crate) fn abort_session(&mut self, prepared: PreparedSession) {
        self.abort_work(prepared.work);
    }
}

#[cfg(test)]
impl Core {
    /// 目的：**建会话的唯一实现**——父会话由 `spec.parent` 给出（None = 顶层会话，人经呈现层建的）。
    /// 参数：`spec` 是规整后的载荷（名字 / 档位 / 名单 / 本次需求）。
    /// 返回：建出的会话与名单 + 开场事实（事实由 api 层发布到事件台）。
    /// 错误：形态、名字、档位或名单不成立时如实拒绝，不留半成品。
    #[cfg(test)]
    pub(crate) fn create_session(
        &mut self,
        spec: &d::NewSession,
    ) -> Result<(d::Created, Vec<SessionEvent>), String> {
        let (prepared, boot) = self.prepare_session(spec)?;
        if let Some(boot) = boot
            && let Err(e) = boot.run()
        {
            self.abort_session(prepared);
            return Err(e);
        }
        self.commit_session(prepared)
    }
}

/// 目的：配置动作里的秘密字段定位：必须是本模块声明的秘密字段。
fn config_secret_field<'a>(
    decl: &'a crate::units::business::catalog::modules::api::ConfigDecl,
    name: &str,
) -> Result<&'a crate::units::business::catalog::modules::api::ConfigField, String> {
    let Some(field) = decl.field(name) else {
        return Err(format!("配置里没有声明字段 {}", name));
    };
    if !field.secret {
        return Err(format!("字段 {} 不是秘密字段：请放在 values 里", name));
    }
    Ok(field)
}

/// 目的：把一个秘密字段的输入压成注入值：字符串原样；字符串数组编码成 JSON 数组（一个 env 承载多 key）。
///   空串 / 空数组 = 清掉该字段（调用方按空值清）。
fn secret_text(
    field: &crate::units::business::catalog::modules::api::ConfigField,
    value: &serde_json::Value,
) -> Result<String, String> {
    use crate::units::business::catalog::modules::api::ConfigType;
    match field.ty {
        ConfigType::String => value
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| format!("秘密字段 {} 需要一个字符串", field.key)),
        ConfigType::List => {
            let Some(arr) = value.as_array() else {
                return Err(format!("秘密字段 {} 需要一个字符串数组", field.key));
            };
            if let Some(max) = field.max_items
                && arr.len() > max
            {
                return Err(format!(
                    "秘密字段 {} 最多 {} 项，收到 {}",
                    field.key,
                    max,
                    arr.len()
                ));
            }
            for item in arr {
                let Some(s) = item.as_str() else {
                    return Err(format!("秘密字段 {} 的数组含非字符串", field.key));
                };
                if s.trim().is_empty() {
                    return Err(format!("秘密字段 {} 的数组含空项", field.key));
                }
            }
            if arr.is_empty() {
                return Ok(String::new());
            }
            serde_json::to_string(arr)
                .map_err(|e| format!("秘密字段 {} 编码失败：{}", field.key, e))
        }
        _ => Err(format!(
            "秘密字段 {} 只支持 string / list，收到 {:?}",
            field.key, field.ty
        )),
    }
}
