//! 目的：登记处类动作与探测回包：供应商 / 模型 / agent / 全局设置的读写都转登记处的用例。
//! 管：execute_registry、apply_settings、probe_json，以及探测结论到 JSON 的纯逻辑 probe_view。
//! 不管：登记处内部怎么校验（registry 能力）；探测怎么做（llm）。
//! 联动：execute_action 的登记处分支调它；probe_json 的结果原样回给前端。

use super::*;

impl Handle {
    /// 目的：登记处动作的执行体——供应商 / 密钥 / 模型 / agent / 设置，**只给人用**（`callers: [user]`）。
    /// 约束：`api_key` 只进登记处，不进动作目录、不进审计；`set_settings` 是部分更新（未提交字段保留现值）。
    pub(super) fn execute_registry(
        &self,
        id: &str,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let expected = || {
            args.get("expected_version")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "缺少 expected_version：请先读取登记处当前版本后重试".to_string())
        };
        match id {
            "upsert_provider" => {
                self.upsert_provider(expected()?, &s("id"), &s("base_url"), &s("api_key"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "remove_provider" => {
                let ok = self.remove_provider(expected()?, &s("id"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": ok })))
            }
            "discover_models" => {
                let models = self.discover_models(&s("id"))?;
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "models": models }),
                ))
            }
            "upsert_model" => {
                let context = args.get("context").and_then(|v| v.as_u64()).unwrap_or(0);
                // 思考强度：省略 = 保留原值（与 tools 同一条规则）；给了就整段替换。
                let thinking = match args.get("thinking") {
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|e| format!("思考强度非法：{}", e))?,
                    None => RegistryOps::models(self)?
                        .into_iter()
                        .find(|m| m.id == s("id"))
                        .map(|m| crate::units::pure::registry_model::api::ThinkingSpec {
                            default: m.thinking.default,
                            levels: m.thinking.levels,
                        })
                        .unwrap_or_default(),
                };
                // 工具调用形态：表单带 tools 就用它；没带 = 编辑保留原值，新建缺省（native）。
                let tools = match args.get("tools").and_then(|v| v.as_str()) {
                    Some(raw) => serde_json::from_value::<
                        crate::units::pure::registry_model::api::ToolMode,
                    >(serde_json::json!(raw))
                    .map_err(|_| format!("工具调用方式只认 native / envelope：{}", raw))?,
                    None => self
                        .models()?
                        .into_iter()
                        .find(|m| m.id == s("id"))
                        .map(|m| m.tools)
                        .unwrap_or_default(),
                };
                let draft = crate::units::pure::registry_model::api::ModelDraft {
                    id: s("id"),
                    name: s("name"),
                    api_model: s("api_model"),
                    provider: s("provider"),
                    note: s("note"),
                    tools,
                    context,
                    thinking,
                };
                self.upsert_model(expected()?, draft)?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "remove_model" => {
                let ok = self.remove_model(expected()?, &s("id"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": ok })))
            }
            "set_core_model" => {
                let ok = self.set_core_model(expected()?, &s("id"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": ok })))
            }
            "probe_model_tools" => {
                let outcome = self.probe_model_tools(expected()?, &s("id"))?;
                Ok(CommandResult::Done(self.probe_json(&s("id"), &outcome)))
            }
            "probe_request_shape" => {
                let report = self.probe_request_shape(&s("id"))?;
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "shapes": report.shapes }),
                ))
            }
            "upsert_agent" => {
                let modules: Vec<String> = args
                    .get("modules")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let tools: Vec<String> = args
                    .get("tools")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let connections: Vec<String> = args
                    .get("connections")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                self.upsert_agent_with_connections(
                    expected()?,
                    &s("name"),
                    &modules,
                    &connections,
                    &s("model"),
                    &s("note"),
                    &s("chara"),
                    &tools,
                )?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "remove_agent" => {
                let ok = self.remove_agent(expected()?, &s("name"))?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": ok })))
            }
            "set_settings" => {
                // 机器级围栏授权在核心线程里随设置一起切换：开授权后台预授，关授权丢在世会话；
                // 两者都不需要整体重启（restart 恒为 false，保留字段给既有前端）。
                self.apply_settings(args, expected()?)?;
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "restart": false }),
                ))
            }
            other => Err(format!("未知的登记处动作：{}", other)),
        }
    }

    /// 目的：设置的部分更新——未提交的字段保留现值；`sandbox` 整段替换（本机围栏的机器级授权）。
    /// 约束：沙箱段由登记处校验；本层不解释策略。
    pub(super) fn apply_settings(
        &self,
        args: &serde_json::Value,
        expected_version: u64,
    ) -> Result<(), String> {
        let current = self.settings()?;
        let num = |k: &str| args.get(k).and_then(|v| v.as_u64());
        // 外部工具的登记值：提交了就按提交的写（空串 = 清空登记，回到按项目内补齐自动发现）。
        let text = |k: &str, now: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| now.to_string())
        };
        let sandbox = match args.get("sandbox") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("settings.sandbox 配置非法：{}", e))?,
            None => current.sandbox.clone(),
        };
        let thinking = match args.get("thinking") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("settings.thinking 配置非法：{}", e))?,
            None => current.thinking.clone(),
        };
        let limits: LimitSettings = match args.get("limits") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("settings.limits 配置非法：{}", e))?,
            None => current.limits.clone(),
        };
        let storage: StorageSettings = match args.get("storage") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("settings.storage 配置非法：{}", e))?,
            None => current.storage.clone(),
        };
        let settings = AppSettings {
            streaming: args
                .get("streaming")
                .and_then(|v| v.as_bool())
                .unwrap_or(current.streaming),
            show_reasoning: args
                .get("show_reasoning")
                .and_then(|v| v.as_bool())
                .unwrap_or(current.show_reasoning),
            check_updates: args
                .get("check_updates")
                .and_then(|v| v.as_bool())
                .unwrap_or(current.check_updates),
            thinking,
            sandbox,
            qemu_path: text("qemu_path", &current.qemu_path),
            virtiofsd_path: text("virtiofsd_path", &current.virtiofsd_path),
            smbd_path: text("smbd_path", &current.smbd_path),
            max_guests: num("max_guests")
                .map(|v| v as u32)
                .unwrap_or(current.max_guests),
            limits,
            storage,
            llm_timeout_secs: num("llm_timeout_secs").unwrap_or(current.llm_timeout_secs),
            compact_at_percent: num("compact_at_percent")
                .map(|v| v as u8)
                .unwrap_or(current.compact_at_percent),
            compact_keep_percent: num("compact_keep_percent")
                .map(|v| v as u8)
                .unwrap_or(current.compact_keep_percent),
            compact_model: args
                .get("compact_model")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| current.compact_model.clone()),
            context_docs: match args.get("context_docs") {
                Some(v) => serde_json::from_value::<Vec<String>>(v.clone())
                    .map_err(|e| format!("settings.context_docs 配置非法：{}", e))?,
                None => current.context_docs.clone(),
            },
            prompt_history: match num("prompt_history") {
                Some(v) => u8::try_from(v).map_err(|_| {
                    format!(
                        "prompt_history 必须在 0..={}（现在是 {}）",
                        crate::units::business::llm::api::MAX_PROMPT_HISTORY,
                        v
                    )
                })?,
                None => current.prompt_history,
            },
            lang: {
                let lang = args
                    .get("lang")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| current.lang.clone());
                if !crate::units::business::i18n::api::is_available(&lang) {
                    return Err(format!(
                        "settings.lang 必须是可用语言之一（{}），收到 {}",
                        crate::units::business::i18n::api::available().join(" / "),
                        lang
                    ));
                }
                lang
            },
        };
        self.set_settings(expected_version, settings)
    }

    /// 目的：探测结论 → 响应 JSON；`mode` 取探测后登记处里的实际形态（结论只翻译、不解释）。
    pub(super) fn probe_json(
        &self,
        id: &str,
        outcome: &crate::units::business::llm::api::ProbeOutcome,
    ) -> serde_json::Value {
        let mode = RegistryOps::models(self)
            .ok()
            .and_then(|ms| ms.into_iter().find(|m| m.id == id))
            .map(|m| m.tools);
        probe_view(outcome, mode)
    }
}

/// 目的：探测结论 → 响应 JSON；`mode` 是探测后登记处里的**实际**形态（None = 取不到）。
/// 约束：结论只翻译、不解释——三种取值原样穿过，呈现层与前端不各自改写。
pub fn probe_view(outcome: &ProbeOutcome, mode: Option<ToolMode>) -> serde_json::Value {
    let (kind, detail) = match outcome {
        ProbeOutcome::Supported { detail } => ("supported", detail.clone()),
        ProbeOutcome::Unsupported { detail } => ("unsupported", detail.clone()),
        ProbeOutcome::Unknown { detail } => ("unknown", detail.clone()),
    };
    serde_json::json!({ "ok": true, "outcome": kind, "detail": detail, "mode": mode })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 三种结论**原样**穿过（不改写、不降级）；`mode` 取登记处的实际值，不由结论反推。
    #[test]
    fn probe_view_reports_every_verdict_verbatim() {
        let cases = [
            (
                ProbeOutcome::Supported {
                    detail: "真的调了".to_string(),
                },
                "supported",
                "真的调了",
            ),
            (
                ProbeOutcome::Unsupported {
                    detail: "供应商说 tools 不认识".to_string(),
                },
                "unsupported",
                "供应商说 tools 不认识",
            ),
            (
                ProbeOutcome::Unknown {
                    detail: "没发起调用".to_string(),
                },
                "unknown",
                "没发起调用",
            ),
        ];
        for (outcome, want, detail) in cases {
            let v = probe_view(&outcome, Some(ToolMode::Envelope));
            assert_eq!(v["outcome"], want);
            assert_eq!(v["detail"], detail);
            assert_eq!(v["mode"], "envelope", "形态取登记处现有值: {}", v);
        }
        let no_mode = probe_view(
            &ProbeOutcome::Unknown {
                detail: "x".to_string(),
            },
            None,
        );
        assert!(no_mode["mode"].is_null());
    }
}
