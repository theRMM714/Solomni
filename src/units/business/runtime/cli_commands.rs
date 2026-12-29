//! 目的：runtime 单元拥有的 CLI 一次性命令 handler：诊断、密钥、常驻、配置、工作区等，跑完即回。
//! 管：命令各自的取参（JSON，来自声明）、调用入站面与就地打印。
//! 不管：词法与校验（声明派生，见 cli/shell.rs）、交互回合（`gate`）、会话流（`flows`）、渲染细节（`view`）。
//! 联动：`cli/shell.rs` 的分派、`view` 的打印原语

use super::api::{
    Caller, CliActionHost, CommandCall, CommandResult, action_and_print, cli_action_handler,
};
use super::cli_packages::{runtime_install_cmd, runtime_list_cmd, runtime_remove_cmd};
use crate::units::business::catalog::modules::api::ModulesOps;
use crate::units::business::catalog::registry::api::RegistryOps;
use crate::units::business::catalog::secrets::api::{SecretOps, SecretOwner};
use crate::units::business::residents::api::ResidentOps;
use crate::units::business::session_ops::api::SessionOps;
use crate::units::business::tools::api::Op;
use crate::units::business::turn::turn::api::Output;
use serde_json::{Value, json};
use solomni_cli::{Outcome, usage_named};

/// 目的：CLI 一次性命令 handler 的宿主：在通用动作面之外，还要的只是各单元只读入站面、解释行与终端行。
pub trait CliCommandHost: CliActionHost {
    fn module_ops(&self) -> &dyn ModulesOps;
    fn secret_ops(&self) -> &dyn SecretOps;
    fn resident_ops(&self) -> &dyn ResidentOps;
    fn session_ops(&self) -> &dyn SessionOps;
    /// 目的：运行包管理面（`runtime list|install|remove` 的用例）。
    fn runtime_package_ops(&self) -> &dyn crate::units::business::runtime::api::RuntimePackageOps;
    /// 目的：工具面解释的非 JSON 行（呈现层 `view::explain_lines` 的原文）。
    fn explain_lines(&self, report: &Value) -> Vec<String>;
    /// 目的：终端行原语（解释报告用）。
    fn terminal_line(&self, line: &str);
    fn registry_ops(&self) -> &dyn RegistryOps;
    /// 目的：供应商 / 模型的一行呈现（格式化留在 view，runtime 只调用）。
    fn provider_line(&self, p: &crate::units::pure::registry_model::api::ProviderView) -> String;
    fn model_line(
        &self,
        m: &crate::units::pure::registry_model::api::ModelView,
        core: Option<&str>,
    ) -> String;
    /// 目的：是否在转录中心里跑（workspace 命令的交互行为用它）。
    fn interactive(&self) -> bool;
    /// 目的：就地收一行回答（工作区删除确认）；终端实现归呈现层。
    fn prompt(&self, text: &str) -> String;
}

/// 目的：从已校验的参数里取一个字符串（缺省 = None）。
pub(super) fn text(args: &Value, name: &str) -> Option<String> {
    args.get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 目的：从已校验的参数里取一个无符号整数（缺省 = None）。
pub(super) fn num(args: &Value, name: &str) -> Option<u64> {
    args.get(name).and_then(Value::as_u64)
}

/// 目的：只读诊断一条虚拟机档会话的 guest：输出结构化 JSON（进程 / CPU / 内存 / 负载 / 挂载）。
pub(super) fn diagnose_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    let Some(sid) = text(args, "session") else {
        ctx.emit_line(&format!("[用法] {}", usage));
        return 2;
    };
    match ctx.action_commands().execute(CommandCall {
        id: "guest_diagnose".to_string(),
        args: json!({ "session_id": sid }),
        caller: Caller::User,
        out: Output::Final,
    }) {
        Ok(CommandResult::Done(v)) => {
            if json {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&v)
                        .unwrap_or_default()
                        .to_string(),
                );
            } else {
                match serde_json::to_string_pretty(&v) {
                    Ok(text) => ctx.emit_line(&text.to_string()),
                    Err(e) => ctx.emit_line(&format!("[错误] 诊断结果序列化失败：{}", e)),
                }
            }
            0
        }
        Ok(_) => {
            ctx.emit_line("[完成]");
            0
        }
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            1
        }
    }
}

/// 目的：解释一条会话的工具面：每个 id 从哪个来源来、授权判定与理由、面里的孤儿 id。
/// 参数：`ctx` = 入站面；`args` = 已校验的命令参数（`session` 必填，`agent` / `loop` / `role` 可选）；`json` = 打原始 JSON。
/// 返回：进程退出码（0 成功，1 出错，2 用法不对）。
pub(super) fn explain_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    let Some(sid) = text(args, "session") else {
        ctx.emit_line(&format!("[用法] {}", usage));
        return 2;
    };
    let mut payload = json!({ "session_id": sid });
    for key in ["agent", "loop", "role"] {
        if let Some(v) = text(args, key) {
            payload[key] = Value::String(v);
        }
    }
    match ctx.action_commands().execute(CommandCall {
        id: "explain_tools".to_string(),
        args: payload,
        caller: Caller::User,
        out: Output::Final,
    }) {
        Ok(CommandResult::Done(v)) => {
            if json {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&v)
                        .unwrap_or_default()
                        .to_string(),
                );
            } else {
                for line in ctx.explain_lines(&v) {
                    ctx.terminal_line(&line);
                }
            }
            0
        }
        Ok(_) => {
            ctx.emit_line("[完成]");
            0
        }
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            1
        }
    }
}

/// 目的：列出 / 查看实际发给供应商的请求结构（全局记录；序号省略 = 列表）。
/// 参数：`ctx` = 入站面；`args` = 已校验的命令参数（`seq` 可选）；`json` = 打原始 JSON（两种输出都是同一份结构）。
pub(super) fn prompts_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool) -> i32 {
    let seq = num(args, "seq");
    let mut payload = json!({});
    if let Some(seq) = seq {
        payload["seq"] = json!(seq);
    }
    match ctx.action_commands().execute(CommandCall {
        id: "prompt_history".to_string(),
        args: payload,
        caller: Caller::User,
        out: Output::Final,
    }) {
        Ok(CommandResult::Done(v)) => {
            if json || seq.is_some() {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&v)
                        .unwrap_or_default()
                        .to_string(),
                );
                return 0;
            }
            let limit = v.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
            if limit == 0 {
                ctx.emit_line("请求记录已关闭（设置 prompt_history 可打开）");
                return 0;
            }
            let reqs = v
                .get("requests")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            ctx.emit_line(&format!(
                "保留最近 {} 条实际发给供应商的请求（现有 {} 条）",
                limit,
                reqs.len()
            ));
            for r in &reqs {
                let seq = r.get("seq").and_then(Value::as_u64).unwrap_or(0);
                let at = r.get("at").and_then(Value::as_i64).unwrap_or(0);
                let source = r.get("source").and_then(Value::as_str).unwrap_or("?");
                let module = r.get("module").and_then(Value::as_str).unwrap_or("");
                let model = r
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("（未记录）");
                let truncated = r.get("truncated").and_then(Value::as_bool).unwrap_or(false);
                let source_label = match source {
                    "core" => "核心编排".to_string(),
                    "member" if module.is_empty() => "成员会话".to_string(),
                    "member" => format!("成员会话 · {}", module),
                    other => other.to_string(),
                };
                ctx.emit_line(&format!(
                    "  #{:<4} {:<12} {:<20} {}{}",
                    seq,
                    time_label(at),
                    source_label,
                    model,
                    if truncated { "  [已截断]" } else { "" }
                ));
            }
            ctx.emit_line("（用 prompts <序号> 看完整结构）");
            0
        }
        Ok(_) => {
            ctx.emit_line("[完成]");
            0
        }
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            1
        }
    }
}

/// 目的：列模块声明的隐秘字段；置值与清除都走统一动作面（值不回显）。
pub(super) fn secret_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => secret_list(ctx, json),
        Some(action @ ("set" | "clear")) => {
            let (Some(module), Some(name)) = (text(args, "module"), text(args, "name")) else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let mut payload = json!({ "module": module, "name": name });
            if action == "set" {
                let Some(value) = text(args, "value") else {
                    ctx.emit_line("[提示] 值要在具名旗上给：--value <值>（shell 历史里会留痕）");
                    return 2;
                };
                payload["value"] = Value::String(value);
            }
            let id = if action == "set" {
                "set_secret"
            } else {
                "clear_secret"
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: id.to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("status") => act_and_print(
            ctx,
            CommandCall {
                id: "secrets_status".to_string(),
                args: json!({}),
                caller: Caller::User,
                out: Output::Final,
            },
            json,
        ),
        Some(action @ ("init" | "unlock" | "recovery")) => {
            let Some(passphrase) = text(args, "passphrase") else {
                ctx.emit_line(
                    "[提示] 恢复口令要在具名旗上给：--passphrase <口令>（shell 历史里会留痕）",
                );
                return 2;
            };
            let id = match action {
                "init" => "init_secrets",
                "unlock" => "unlock_secrets",
                _ => "set_secret_recovery",
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: id.to_string(),
                    args: json!({ "passphrase": passphrase }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("clear-recovery") => act_and_print(
            ctx,
            CommandCall {
                id: "clear_secret_recovery".to_string(),
                args: json!({}),
                caller: Caller::User,
                out: Output::Final,
            },
            json,
        ),
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：密钥声明的清单（值不回显，只看得到是否已配置）。
fn secret_list(ctx: &dyn CliCommandHost, json: bool) -> i32 {
    let list = match ctx.secret_ops().declared() {
        Ok(list) => list,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    if json {
        let rows: Vec<Value> = list
            .iter()
            .map(|s| {
                json!({
                    "owner": { "kind": s.owner.kind(), "id": s.owner.id() },
                    "name": s.name,
                    "env": s.env,
                    "label": s.label,
                    "configured": s.configured,
                    "desc": s.desc,
                })
            })
            .collect();
        ctx.emit_line(
            &serde_json::to_string_pretty(&json!({ "secrets": rows }))
                .unwrap_or_default()
                .to_string(),
        );
        return 0;
    }
    if list.is_empty() {
        ctx.emit_line("（没有声明任何隐秘字段）");
        return 0;
    }
    for s in &list {
        ctx.emit_line(&format!(
            "  {:<24} {:<16} {:<8} {}",
            format!("{}.{}", s.owner.id(), s.name),
            s.env.as_deref().unwrap_or("-"),
            if s.configured {
                "已配置"
            } else {
                "未配置"
            },
            s.desc
        ));
    }
    0
}

/// 目的：常驻服务面板——列服务与状态，启停 / 开关，调用已启动服务的操作（都走统一动作面）。
pub(super) fn resident_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => resident_list(ctx, json),
        Some(action @ ("start" | "stop" | "enable" | "disable")) => {
            let (Some(module), Some(service)) = (text(args, "module"), text(args, "service"))
            else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let code = act_and_print(
                ctx,
                CommandCall {
                    id: "control_resident".to_string(),
                    args: json!({
                        "module": module,
                        "name": service,
                        "action": action,
                        "lease": "",
                    }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            );
            // 启停之后顺手刷新清单：状态是用户最想看的。
            if !json {
                resident_list(ctx, false);
            }
            code
        }
        Some("call") => {
            let (Some(module), Some(service), Some(op)) = (
                text(args, "module"),
                text(args, "service"),
                text(args, "op"),
            ) else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let raw = text(args, "payload").unwrap_or_default();
            let params: Value = if raw.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => {
                        ctx.emit_line(&format!("[错误] 参数不是合法 JSON：{}", e));
                        return 2;
                    }
                }
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: format!("module.{}.{}.{}", module, service, op),
                    args: params,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：列出常驻服务（模块 / 服务 / 适配器 / 状态；失败态带如实原因）。
pub(super) fn resident_list(ctx: &dyn CliCommandHost, json: bool) -> i32 {
    let list = match ctx.resident_ops().services() {
        Ok(list) => list,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    if json {
        let rows: Vec<Value> = list
            .iter()
            .map(|s| {
                json!({
                    "module": s.module,
                    "name": s.name,
                    "adapter": s.adapter,
                    "state": s.state.label(),
                    "reason": s.reason,
                    "operations": s.operations.iter().map(|o| o.name.clone()).collect::<Vec<_>>(),
                    "sandbox": "none",
                })
            })
            .collect();
        ctx.emit_line(
            &serde_json::to_string_pretty(&json!({ "services": rows }))
                .unwrap_or_default()
                .to_string(),
        );
        return 0;
    }
    if list.is_empty() {
        ctx.emit_line("（没有声明任何常驻服务）");
        return 0;
    }
    for s in &list {
        let note = if s.reason.is_empty() {
            String::new()
        } else {
            format!("（{}）", s.reason)
        };
        let tail = format!("{} · 无沙箱（系统任务）", note);
        ctx.emit_line(&format!(
            "  {:<24} {:<12} {}{}",
            format!("{}.{}", s.module, s.name),
            s.adapter,
            s.state.label(),
            tail
        ));
    }
    0
}

/// 目的：执行一次用户动作并按 CLI 习惯输出；语言/输出 sink 都经 host（runtime 自己实现）。
fn act_and_print(ctx: &dyn CliCommandHost, call: CommandCall, json: bool) -> i32 {
    action_and_print(
        ctx.action_commands(),
        ctx.receipt_lang(),
        json,
        call,
        &mut |line| ctx.emit_line(line),
    )
}

/// 目的：提交时间的人读标签：最近用相对时间，较老直接给时间戳（终端不引第三方日期库）。
pub(super) fn time_label(ts: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now.saturating_sub(ts);
    match diff {
        d if d < 60 => "刚刚".to_string(),
        d if d < 3600 => format!("{} 分钟前", d / 60),
        d if d < 86_400 => format!("{} 小时前", d / 3600),
        d if d < 30 * 86_400 => format!("{} 天前", d / 86_400),
        _ => format!("{}", ts),
    }
}

/// 目的：模块配置命令：看声明与值（show）、改一个字段（set）、清回缺省（reset）。
///   秘密字段只写不回显；set 与 reset 都走统一动作面，校验与分流只有一处。
pub(super) fn config_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("show") => config_show(ctx, text(args, "module"), json),
        Some("set") => {
            let (Some(module), Some(field), Some(raw)) = (
                text(args, "module"),
                text(args, "field"),
                text(args, "value"),
            ) else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let roster = match ctx.module_ops().roster() {
                Ok(r) => r,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            let Some(m) = roster.modules.iter().find(|m| m.manifest.id == module) else {
                ctx.emit_line(&format!("[错误] 清单里没有模块 {}", module));
                return 1;
            };
            let Some(decl) = m.manifest.config.as_ref() else {
                ctx.emit_line(&format!("[错误] 模块 {} 没有声明配置", module));
                return 1;
            };
            let Some(f) = decl.field(&field) else {
                ctx.emit_line(&format!("[错误] 配置里没有声明字段 {}", field));
                return 1;
            };
            let value = match config_value(f, &raw) {
                Ok(v) => v,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            let payload = if f.secret {
                json!({ "module": module, "secrets": { field: value } })
            } else {
                json!({ "module": module, "values": { field: value } })
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "set_module_config".to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("reset") => {
            let Some(module) = text(args, "module") else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "reset_module_config".to_string(),
                    args: json!({ "module": module }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：看模块配置：省略模块 = 列出所有声明了配置的模块；给模块 = 声明 + 有效值 + 秘密字段状态。
fn config_show(ctx: &dyn CliCommandHost, module: Option<String>, json: bool) -> i32 {
    let roster = match ctx.module_ops().roster() {
        Ok(r) => r,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    let Some(module) = module else {
        let rows: Vec<Value> = roster
            .modules
            .iter()
            .filter(|m| m.manifest.config.is_some())
            .map(|m| {
                let count = m.manifest.config_fields().count();
                json!({ "module": m.manifest.id, "fields": count })
            })
            .collect();
        if json {
            ctx.emit_line(
                &serde_json::to_string_pretty(&json!({ "modules": rows }))
                    .unwrap_or_default()
                    .to_string(),
            );
        } else if rows.is_empty() {
            ctx.emit_line("（没有模块声明配置）");
        } else {
            for row in &rows {
                ctx.emit_line(&format!(
                    "  {:<24} {} 个字段",
                    row["module"].as_str().unwrap_or("?"),
                    row["fields"]
                ));
            }
        }
        return 0;
    };
    let Some(m) = roster.modules.iter().find(|m| m.manifest.id == module) else {
        ctx.emit_line(&format!("[错误] 清单里没有模块 {}", module));
        return 1;
    };
    let Some(decl) = m.manifest.config.as_ref() else {
        ctx.emit_line(&format!("[错误] 模块 {} 没有声明配置", module));
        return 1;
    };
    let values = match ctx.module_ops().config_values(&module) {
        Ok(v) => v,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    let secrets = match ctx.secret_ops().declared() {
        Ok(list) => list,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    if json {
        let secret_map: serde_json::Map<String, Value> = secrets
            .into_iter()
            .filter(|s| matches!(&s.owner, SecretOwner::Module(id) if id == &module))
            .map(|s| {
                (
                    s.name,
                    json!({ "configured": s.configured, "label": s.label, "desc": s.desc }),
                )
            })
            .collect();
        ctx.emit_line(
            &serde_json::to_string_pretty(&json!({
                "module": module,
                "version": decl.version,
                "groups": decl.groups,
                "values": values,
                "secrets": secret_map,
            }))
            .unwrap_or_default()
            .to_string(),
        );
        return 0;
    }
    ctx.emit_line(&format!("模块 {} 的配置（v{}）", module, decl.version));
    for group in &decl.groups {
        if !group.desc.is_empty() {
            ctx.emit_line(&format!("[{}] {}", group.label, group.desc));
        } else {
            ctx.emit_line(&format!("[{}]", group.label));
        }
        for f in &group.fields {
            let shown = if f.secret {
                let configured = secrets.iter().any(|s| {
                    matches!(&s.owner, SecretOwner::Module(id) if id == &module)
                        && s.name == f.key
                        && s.configured
                });
                if configured {
                    "已配置（值不回显）"
                } else {
                    "未配置"
                }
                .to_string()
            } else {
                match values.get(&f.key) {
                    Some(v) => match v.as_str() {
                        Some("") => "（空）".to_string(),
                        Some(s) => s.to_string(),
                        None => v.to_string(),
                    },
                    None => "（未设置）".to_string(),
                }
            };
            let cond = if f.show_if.is_some() {
                "（条件显示）"
            } else {
                ""
            };
            ctx.emit_line(&format!(
                "  {:<16} {:<24} {}{}",
                f.key, f.label, shown, cond
            ));
        }
    }
    0
}

/// 目的：工作区命令：列清单 / 显式创建（可绑外部根）/ 显式删除。
/// 约束：工作区的删除只有显式入口——这条命令与动作 `delete_workspace`；删会话不回收工作区。
pub(super) fn workspace_cmd(
    ctx: &dyn CliCommandHost,
    args: &Value,
    json: bool,
    interactive: bool,
    usage: &str,
) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => workspace_list(ctx, json),
        Some("create") => {
            let root = text(args, "root").map(std::path::PathBuf::from);
            let name = text(args, "name");
            if root.is_none() && name.is_none() {
                ctx.emit_line("[提示] 产品内工作区要 --name（绑外部根时省略 = 目录名）");
                return 2;
            }
            let mut payload = json!({});
            if let Some(n) = name {
                payload["name"] = json!(n);
            }
            if let Some(r) = &root {
                payload["root"] = json!(r.display().to_string());
                // 这条命令本身就是用户的显式操作：把信任随动作交给后端。
                payload["confirm"] = json!(true);
            }
            act_and_print(
                ctx,
                CommandCall {
                    id: "create_workspace".to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("delete") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}（delete 要工作区 id）", usage));
                return 2;
            };
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            if !force {
                if !interactive {
                    ctx.emit_line(
                        "[提示] 非交互删除工作区要 --force（会连同它下面所有会话一起删）",
                    );
                    return 2;
                }
                let yes = ctx.prompt(&format!(
                    "删除工作区「{}」连同它下面所有会话？输入 yes：",
                    id
                ));
                if yes != "yes" {
                    ctx.emit_line("[取消] 没有删除工作区");
                    return 0;
                }
            }
            act_and_print(
                ctx,
                CommandCall {
                    id: "delete_workspace".to_string(),
                    args: json!({ "workspace": id }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：工作区清单的人读排版（id / 名字 / 策略 / 树数 / 共享区落点）；--json 打原样视图。
fn workspace_list(ctx: &dyn CliCommandHost, json: bool) -> i32 {
    let list = match ctx.session_ops().workspaces() {
        Ok(v) => v,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    if json {
        ctx.emit_line(
            &serde_json::to_string_pretty(&json!({ "workspaces": list }))
                .unwrap_or_default()
                .to_string(),
        );
        return 0;
    }
    if list.is_empty() {
        ctx.emit_line("（没有工作区）");
        return 0;
    }
    for w in &list {
        ctx.emit_line(&format!(
            "  {:<24} {:<16} {:<6} {}",
            w.id,
            w.name,
            w.trees.len(),
            w.root.as_deref().unwrap_or("产品内")
        ));
    }
    0
}

/// 目的：把命令行文本按字段类型转成 JSON；数组接受 JSON 数组或逗号分隔。
fn config_value(
    field: &crate::units::business::catalog::modules::api::ConfigField,
    raw: &str,
) -> Result<Value, String> {
    use crate::units::business::catalog::modules::api::ConfigType;
    match field.ty {
        ConfigType::String => Ok(json!(raw)),
        ConfigType::Integer => raw
            .trim()
            .parse::<i64>()
            .map(|n| json!(n))
            .map_err(|_| format!("字段 {} 需要一个整数，收到：{}", field.key, raw)),
        ConfigType::Number => raw
            .trim()
            .parse::<f64>()
            .map(|n| json!(n))
            .map_err(|_| format!("字段 {} 需要一个数字，收到：{}", field.key, raw)),
        ConfigType::Boolean => match raw.trim() {
            "true" => Ok(json!(true)),
            "false" => Ok(json!(false)),
            _ => Err(format!(
                "字段 {} 需要一个布尔（true / false），收到：{}",
                field.key, raw
            )),
        },
        ConfigType::Enum if field.multiple => Ok(json!(config_list(raw)?)),
        ConfigType::Enum => Ok(json!(raw)),
        ConfigType::List => Ok(json!(config_list(raw)?)),
    }
}

/// 目的：数组输入：以 [ 开头按 JSON 数组解析，否则按逗号分隔（去空白、去空项）。
fn config_list(raw: &str) -> Result<Vec<String>, String> {
    let raw = raw.trim();
    if raw.starts_with('[') {
        return serde_json::from_str::<Vec<String>>(raw)
            .map_err(|e| format!("数组不是 JSON 字符串数组：{}", e));
    }
    Ok(raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

/// 目的：供应商登记：列清单、登记（含只换密钥）、移除、按端点发现可用模型——写操作一律落动作面。
fn provider_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => {
            let views = match ctx.registry_ops().providers() {
                Ok(v) => v,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            if json {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&json!({ "providers": views }))
                        .unwrap_or_default()
                        .to_string(),
                );
                return 0;
            }
            if views.is_empty() {
                ctx.emit_line("（无供应商）用 provider add 添加（help provider 看写法）");
            }
            for p in &views {
                ctx.emit_line(&format!("  {}", ctx.provider_line(p)));
            }
            0
        }
        Some(action @ ("add" | "key")) => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}（{} 需要 id）", usage, action));
                return 2;
            };
            // key = 只换密钥：端点沿用登记处里已有的那一条。
            let base_url = match text(args, "base_url") {
                Some(u) => u,
                None => match ctx
                    .registry_ops()
                    .providers()
                    .ok()
                    .and_then(|v| v.into_iter().find(|p| p.id == id))
                {
                    Some(p) => p.base_url,
                    None => {
                        ctx.emit_line(&format!(
                            "[错误] 无此供应商：{}（先 provider add 添加，help provider 看写法）",
                            id
                        ));
                        return 1;
                    }
                },
            };
            let mut payload = json!({ "id": id, "base_url": base_url });
            if let Some(key) = text(args, "api_key") {
                payload["api_key"] = Value::String(key);
            }
            act_and_print(
                ctx,
                CommandCall {
                    id: "upsert_provider".to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("rm") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}（rm 需要 id）", usage));
                return 2;
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "remove_provider".to_string(),
                    args: json!({ "id": id }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("discover") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}（discover 需要 id）", usage));
                return 2;
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "discover_models".to_string(),
                    args: json!({ "id": id }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：agent 资源：列/看/建/删用户 agent（内置预设只读，写操作一律落动作面）。
fn agent_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    let action = text(args, "action").unwrap_or_else(|| "list".to_string());
    match action.as_str() {
        "list" => {
            let views = match ctx.registry_ops().agents() {
                Ok(v) => v,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            if json {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&json!({ "agents": views }))
                        .unwrap_or_default()
                        .to_string(),
                );
                return 0;
            }
            if views.is_empty() {
                ctx.emit_line("（无 agent）");
            }
            for a in &views {
                let tag = if a.builtin { "内置" } else { "用户" };
                ctx.emit_line(&format!(
                    "  {} [{}] modules={} model={} {}",
                    a.name,
                    tag,
                    if a.modules.is_empty() { "-".to_string() } else { a.modules.join(",") },
                    a.model.clone().unwrap_or_else(|| "-".to_string()),
                    a.note
                ));
            }
            0
        }
        "show" => {
            let Some(name) = text(args, "name") else {
                ctx.emit_line(&format!("[用法] {}（show 需要 agent 名）", usage));
                return 2;
            };
            let views = match ctx.registry_ops().agents() {
                Ok(v) => v,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            let Some(a) = views.into_iter().find(|a| a.name == name) else {
                ctx.emit_line(&format!("[错误] 无此 agent：{}", name));
                return 1;
            };
            if json {
                ctx.emit_line(&serde_json::to_string_pretty(&a).unwrap_or_default());
            } else {
                ctx.emit_line(&format!(
                    "{} [{}] modules={} model={} note={} tools={}",
                    a.name,
                    if a.builtin { "内置" } else { "用户" },
                    if a.modules.is_empty() { "-".to_string() } else { a.modules.join(",") },
                    a.model.unwrap_or_else(|| "-".to_string()),
                    a.note,
                    if a.tools.is_empty() { "-".to_string() } else { a.tools.join(",") }
                ));
                if !a.chara.is_empty() {
                    ctx.emit_line(&format!("人设：{}", a.chara));
                }
            }
            0
        }
        "create" => {
            let Some(name) = text(args, "name") else {
                ctx.emit_line(&format!("[用法] {}（create 需要 agent 名）", usage));
                return 2;
            };
            let modules: Vec<String> = args
                .get("modules")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let payload = json!({
                "name": name,
                "modules": modules,
                "model": text(args, "model").unwrap_or_default(),
                "note": text(args, "note").unwrap_or_default(),
                "chara": text(args, "chara").unwrap_or_default(),
            });
            act_and_print(
                ctx,
                CommandCall {
                    id: "upsert_agent".to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        "remove" => {
            let Some(name) = text(args, "name") else {
                ctx.emit_line(&format!("[用法] {}（remove 需要 agent 名）", usage));
                return 2;
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "remove_agent".to_string(),
                    args: json!({ "name": name }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        other => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：模型登记：列清单（标出核心默认）、登记、移除——写操作一律落动作面。
fn model_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => {
            let views = match ctx.registry_ops().models() {
                Ok(v) => v,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            let core = ctx.registry_ops().core_model().ok().flatten();
            if json {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&json!({
                        "models": views,
                        "core": core,
                    }))
                    .unwrap_or_default()
                    .to_string(),
                );
                return 0;
            }
            if views.is_empty() {
                ctx.emit_line("（无模型）用 model add 添加（help model 看写法）");
            }
            for m in &views {
                ctx.emit_line(&format!("  {}", ctx.model_line(m, core.as_deref())));
            }
            0
        }
        Some("add") => {
            let (Some(id), Some(name), Some(api_model), Some(provider)) = (
                text(args, "id"),
                text(args, "name"),
                text(args, "api_model"),
                text(args, "provider"),
            ) else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let mut payload = json!({
                "id": id,
                "name": name,
                "api_model": api_model,
                "provider": provider,
            });
            if let Some(note) = text(args, "note") {
                payload["note"] = Value::String(note);
            }
            act_and_print(
                ctx,
                CommandCall {
                    id: "upsert_model".to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("rm") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}（rm 需要 id）", usage));
                return 2;
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "remove_model".to_string(),
                    args: json!({ "id": id }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：核心默认模型：不带参数看当前，带参数切过去（切换落动作面）。
fn core_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool) -> i32 {
    let Some(model) = text(args, "model") else {
        let cur = ctx.registry_ops().core_model().ok().flatten();
        if json {
            ctx.emit_line(
                &serde_json::to_string_pretty(&json!({ "core": cur }))
                    .unwrap_or_default()
                    .to_string(),
            );
        } else {
            ctx.emit_line(&format!(
                "核心默认模型：{}",
                cur.unwrap_or_else(|| "（未设定）".to_string())
            ));
        }
        return 0;
    };
    act_and_print(
        ctx,
        CommandCall {
            id: "set_core_model".to_string(),
            args: json!({ "id": model }),
            caller: Caller::User,
            out: Output::Final,
        },
        json,
    )
}

/// 目的：把这十个 CLI 一次性命令的 handler 注册进固定表（handler 实现与命令 id 都归 runtime 单元）。
/// 返回：重名/空 id 的注册错误（由组合根当装配失败处理）。
pub fn register_command_handlers<C, A>(
    registry: &mut solomni_cli::HandlerRegistry<C, A>,
) -> Result<(), String>
where
    C: CliCommandHost,
    A: ?Sized,
{
    fn usage(op: &Op) -> String {
        usage_named(op, &op.cli.join(" "))
    }
    registry.bind("provider", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(provider_flow(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("agent_resource", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(agent_flow(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("model", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(model_flow(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("core", |ctx: &C, _aux: &A, _op: &Op, args: &Value| {
        Outcome::Done(core_flow(ctx, args, ctx.json_output()))
    })?;
    registry.bind("session_create", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        cli_action_handler(ctx, op, args)
    })?;
    registry.bind("diagnose", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(diagnose_cmd(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("explain", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(explain_cmd(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("prompts", |ctx: &C, _aux: &A, _op: &Op, args: &Value| {
        Outcome::Done(prompts_cmd(ctx, args, ctx.json_output()))
    })?;
    registry.bind("secret", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(secret_cmd(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("resident", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(resident_cmd(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("config", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(config_cmd(ctx, args, ctx.json_output(), &usage(op)))
    })?;
    registry.bind("workspace", |ctx: &C, _aux: &A, op: &Op, args: &Value| {
        Outcome::Done(workspace_cmd(
            ctx,
            args,
            ctx.json_output(),
            ctx.interactive(),
            &usage(op),
        ))
    })?;
    registry.bind(
        "runtime_list",
        |ctx: &C, _aux: &A, _op: &Op, _args: &Value| {
            Outcome::Done(runtime_list_cmd(ctx, ctx.json_output()))
        },
    )?;
    registry.bind(
        "runtime_install",
        |ctx: &C, _aux: &A, _op: &Op, args: &Value| {
            Outcome::Done(runtime_install_cmd(ctx, args, ctx.json_output()))
        },
    )?;
    registry.bind(
        "runtime_remove",
        |ctx: &C, _aux: &A, _op: &Op, args: &Value| {
            Outcome::Done(runtime_remove_cmd(ctx, args, ctx.json_output()))
        },
    )?;
    Ok(())
}

/// 目的：把所有声明为 `tool: true` 且暂无专门 handler 的命令接到 runtime 通用动作 handler。
/// 参数：`book` 由组合根在装配期交来（runtime 不自己去读呈现层的命令目录）。
pub fn register_action_handlers<C, A>(
    registry: &mut solomni_cli::HandlerRegistry<C, A>,
    book: &solomni_cli::CommandBook,
) -> Result<(), String>
where
    C: CliActionHost,
    A: ?Sized,
{
    for cmd in book.commands() {
        if cmd.tool && !registry.contains(&cmd.name) {
            registry.bind(
                cmd.name.clone(),
                |ctx: &C, _aux: &A, op: &Op, args: &Value| cli_action_handler(ctx, op, args),
            )?;
        }
    }
    Ok(())
}