//! 目的：登记处资源的 CLI 一次性命令 flow：provider / agent / model / core 的列、看、写。
//! 管：四个 flow 的取参、只读入站面与动作面调用、人读 / JSON 输出。
//! 不管：命令声明与词法校验（各单元 commands.yaml）、动作面执行（runtime 主干）、渲染细节（view）。
//! 联动：cli_commands.rs 的 register_command_handlers 绑定这四个名字；本文件只经 CliCommandHost。

use super::api::{Caller, CommandCall};
use super::cli_commands::{CliCommandHost, act_and_print, text};
use crate::units::business::turn::turn::api::Output;
use serde_json::{Value, json};

/// 目的：供应商登记：列清单、登记（含只换密钥）、移除、按端点发现可用模型——写操作一律落动作面。
pub(super) fn provider_flow(
    ctx: &dyn CliCommandHost,
    args: &Value,
    json: bool,
    usage: &str,
) -> i32 {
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
            let mut payload = json!({
                "expected_version": ctx.registry_ops().version(),
                "id": id,
                "base_url": base_url
            });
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
                    args: json!({
                        "expected_version": ctx.registry_ops().version(),
                        "id": id
                    }),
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
pub(super) fn agent_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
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
                let tools = if a.tools.is_empty() {
                    "-".to_string()
                } else {
                    a.tools.join(",")
                };
                ctx.emit_line(&format!(
                    "  {} [{}] modules={} tools={} model={} {}",
                    a.name,
                    tag,
                    if a.modules.is_empty() {
                        "-".to_string()
                    } else {
                        a.modules.join(",")
                    },
                    tools,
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
                    if a.modules.is_empty() {
                        "-".to_string()
                    } else {
                        a.modules.join(",")
                    },
                    a.model.unwrap_or_else(|| "-".to_string()),
                    a.note,
                    if a.tools.is_empty() {
                        "-".to_string()
                    } else {
                        a.tools.join(",")
                    }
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
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let tools: Vec<String> = args
                .get("tools")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let connections: Vec<String> = args
                .get("connections")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let payload = json!({
                "expected_version": ctx.registry_ops().version(),
                "name": name,
                "modules": modules,
                "connections": connections,
                "tools": tools,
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
                    args: json!({
                        "expected_version": ctx.registry_ops().version(),
                        "name": name
                    }),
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
pub(super) fn model_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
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
                "expected_version": ctx.registry_ops().version(),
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
                    args: json!({
                        "expected_version": ctx.registry_ops().version(),
                        "id": id
                    }),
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
pub(super) fn core_flow(ctx: &dyn CliCommandHost, args: &Value, json: bool) -> i32 {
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
            args: json!({
                "expected_version": ctx.registry_ops().version(),
                "id": model
            }),
            caller: Caller::User,
            out: Output::Final,
        },
        json,
    )
}
