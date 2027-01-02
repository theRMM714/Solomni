//! 目的：常驻服务的动作面入口——控制生命周期、确认 / 保留操作定义（human-only）。
//! 管：control_resident 的 action 分发与结果形状。
//! 不管：常驻服务的状态与批准逻辑（在 residents）；其他动作（在 action.rs 与同目录子模块）。
//! 联动：父模块 action.rs 的 execute_action 调用 control_resident_action；常驻服务入站面在 residents::api。

use super::*;

impl Handle {
    /// 目的：untrust_module 动作：先权威预检常驻服务定义，再撤销模块信任、停止服务并清理批准记录（冲突有界重试）。
    pub(super) fn untrust_module_action(
        &self,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let id = s("module");
        let expected = args
            .get("expected_version")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "缺少 expected_version：请先读取模块当前版本后重试".to_string())?;
        // 先权威预检常驻服务定义（外部变化刷新版本 / 文件非法则拒绝），避免模块已不可信但信任记录清不掉。
        let mut residents_version = self.residents.prepare_module_cleanup()?;
        // 先收集它的常驻服务：撤销之后清单里就看不到这个模块了。
        let roster = self.modules.roster();
        let services: Vec<String> = roster
            .modules
            .iter()
            .find(|m| m.manifest.id == id)
            .map(|m| m.manifest.services.keys().cloned().collect())
            .unwrap_or_default();
        self.modules.untrust_module(expected, &id)?;
        for name in services {
            let _ = self.residents.stop(&id, &name);
        }
        // 撤销模块信任后它的常驻服务批准记录一起清掉：重新信任时要重新确认操作定义。
        let mut cleaned = false;
        for _ in 0..3 {
            match self.residents.forget_module(residents_version, &id) {
                Ok(()) => {
                    cleaned = true;
                    break;
                }
                Err(e)
                    if crate::units::business::catalog::modules::api::version_conflict_message(
                        &e,
                    )
                    .is_some() =>
                {
                    let next = self.residents.residents_version();
                    if next == residents_version {
                        return Err(e);
                    }
                    residents_version = next;
                }
                Err(e) => return Err(e),
            }
        }
        if !cleaned {
            return Err("常驻服务批准记录清理未收敛：请刷新后重试".to_string());
        }
        Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
    }

    /// 目的：control_resident 动作：start / stop / enable / disable / approve / keep_old。
    /// 错误：动作名不在表内、服务未运行 / 刷新验证失败 / 落盘失败等（来自 residents 的如实原因）。
    pub(super) fn control_resident_action(
        &self,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let module = s("module");
        let name = s("name");
        let lease = s("lease");
        let expected = || {
            args.get("expected_version")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| {
                    "缺少 expected_version：请先读取常驻服务定义当前版本后重试".to_string()
                })
        };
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
                let expected = args
                    .get("expected_version")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| {
                        "缺少 expected_version：请先读取模块当前版本后重试".to_string()
                    })?;
                // 先把版本/服务声明校验放在拉起进程之前：过期版本、未知服务都不得产生启动副作用。
                let snapshot = self.modules.state_view();
                if snapshot.version != expected {
                    return Err(
                        crate::units::business::catalog::modules::api::version_conflict(format!(
                            "模块版本已变化（当前 {}，调用方 {}）：请刷新后重试",
                            snapshot.version, expected
                        )),
                    );
                }
                let Some(declared) = snapshot
                    .roster
                    .modules
                    .iter()
                    .find(|m| m.manifest.id == module)
                else {
                    return Err(format!("清单里没有模块 {}", module));
                };
                if !declared.manifest.services.contains_key(&name) {
                    return Err(format!("模块 {} 没有声明服务 {}", module, name));
                }
                // 先原子提交启用状态（同时校验版本与服务声明），再拉起进程；start 要求服务已启用。
                self.modules
                    .set_service_enabled(expected, &module, &name, true)?;
                let list = match self.residents.start(&module, &name, &lease) {
                    Ok(list) => list,
                    Err(e) => {
                        // 拉起失败不要留下「已启用但没起来」的假状态：尽力回滚启用位。
                        let current = self.modules.state_view().version;
                        let _ = self
                            .modules
                            .set_service_enabled(current, &module, &name, false);
                        return Err(e);
                    }
                };
                let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "operations": names }),
                ))
            }
            "disable" => {
                let expected = args
                    .get("expected_version")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| {
                        "缺少 expected_version：请先读取模块当前版本后重试".to_string()
                    })?;
                // 先原子提交停用状态（版本校验与落盘），成功后才停服务；过期版本 / 非法状态不会先停服。
                self.modules
                    .set_service_enabled(expected, &module, &name, false)?;
                if let Err(e) = self.residents.stop(&module, &name) {
                    return Err(format!("服务已标记停用，但停止运行实例失败：{}", e));
                }
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "approve" => {
                let detail = self
                    .residents
                    .approve_operations(expected()?, &module, &name)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "service": detail.to_json(),
                })))
            }
            "keep_old" => {
                let detail = self
                    .residents
                    .keep_old_operations(expected()?, &module, &name)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "service": detail.to_json(),
                })))
            }
            other => Err(format!(
                "control_resident 不支持的动作：{}（可用：start / stop / enable / disable / approve / keep_old）",
                other
            )),
        }
    }

    /// 目的：新建 / 更新一条核心级 MCP 连接（密钥留空 = 保留原值）。
    pub(super) fn upsert_mcp_connection_action(
        &self,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let auth = {
            let a = s("auth");
            if a.is_empty() { "none".to_string() } else { a }
        };
        let draft = crate::units::business::residents::api::ConnectionDraft {
            id: s("id"),
            transport: s("transport"),
            url: s("url"),
            command: s("command"),
            auth,
            header: s("header"),
            timeout_secs: args.get("timeout_secs").and_then(|v| v.as_u64()),
            enabled: args.get("enabled").and_then(|v| v.as_bool()),
            api_key: s("api_key"),
        };
        let expected_version = args
            .get("expected_version")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| {
                "缺少 expected_version：请先读取常驻服务定义当前版本后重试".to_string()
            })?;
        self.residents.upsert_connection(expected_version, draft)?;
        Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
    }

    /// 目的：删除一条核心级 MCP 连接（被 agent 引用时由 residents 拒绝并列出引用者）。
    pub(super) fn remove_mcp_connection_action(
        &self,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let expected_version = args
            .get("expected_version")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| {
                "缺少 expected_version：请先读取常驻服务定义当前版本后重试".to_string()
            })?;
        let removed = self.residents.remove_connection(expected_version, id)?;
        Ok(CommandResult::Done(serde_json::json!({ "ok": removed })))
    }

    /// 目的：控制一条核心级 MCP 连接：start / stop / enable / disable / approve / keep_old。
    pub(super) fn control_mcp_connection_action(
        &self,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let id = s("id");
        let lease = s("lease");
        let expected = || {
            args.get("expected_version")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| {
                    "缺少 expected_version：请先读取常驻服务定义当前版本后重试".to_string()
                })
        };
        match s("action").as_str() {
            "start" => {
                let list = self.residents.connection_start(&id, &lease)?;
                let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "operations": names }),
                ))
            }
            "stop" => {
                self.residents.connection_stop(&id)?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "enable" => {
                self.residents
                    .set_connection_enabled(expected()?, &id, true)?;
                let list = self.residents.connection_start(&id, &lease)?;
                let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "operations": names }),
                ))
            }
            "disable" => {
                self.residents
                    .set_connection_enabled(expected()?, &id, false)?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "approve" => {
                let detail = self
                    .residents
                    .connection_approve_operations(expected()?, &id)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "connection": detail.to_json(),
                })))
            }
            "keep_old" => {
                let detail = self
                    .residents
                    .connection_keep_old_operations(expected()?, &id)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "connection": detail.to_json(),
                })))
            }
            other => Err(format!(
                "control_mcp_connection 不支持的动作：{}（可用：start / stop / enable / disable / approve / keep_old）",
                other
            )),
        }
    }
}
