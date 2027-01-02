//! 目的：runtime 的常驻服务 CLI 面板——列服务、启停 / 开关、查看定义、确认 / 保留旧清单、调用操作。
//! 管：resident 命令的取参、完整定义 / 差异打印与清单打印。
//! 不管：命令分发与参数校验（在父模块 / 动作面）；常驻服务状态与批准本身（在 residents）。
//! 联动：父模块 cli_commands.rs 的 register_command_handlers 调用 resident_cmd；共享 text / act_and_print。

use super::*;

/// 目的：常驻服务面板——列服务与状态，启停 / 开关，调用已启动服务的操作（都走统一动作面）。
pub(super) fn resident_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => resident_list(ctx, json),
        Some("view") => {
            let (Some(module), Some(service)) = (text(args, "module"), text(args, "service"))
            else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            resident_detail(ctx, &module, &service, json)
        }
        Some(action @ ("start" | "stop" | "enable" | "disable" | "approve" | "keep_old")) => {
            let (Some(module), Some(service)) = (text(args, "module"), text(args, "service"))
            else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let mut call_args = json!({
                "module": module,
                "name": service,
                "action": action,
                "lease": "",
            });
            if matches!(action, "enable" | "disable" | "approve" | "keep_old") {
                let expected = num(args, "expected_version").unwrap_or_else(|| {
                    if matches!(action, "enable" | "disable") {
                        ctx.module_ops().version()
                    } else {
                        ctx.resident_ops().residents_version()
                    }
                });
                call_args["expected_version"] = json!(expected);
            }
            let code = act_and_print(
                ctx,
                CommandCall {
                    id: "control_resident".to_string(),
                    args: call_args,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            );
            // 确认 / 保留旧清单之后看详情（完整定义与差异）；启停之后看清单（状态是用户最想看的）。
            if !json && matches!(action, "approve" | "keep_old") {
                resident_detail(ctx, &module, &service, false);
            } else if !json {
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

/// 目的：显示一个常驻服务的完整操作定义 / 差异 / 批准状态（人经 CLI 查看完整定义；未批准定义不进模型提示词）。
pub(super) fn resident_detail(
    ctx: &dyn CliCommandHost,
    module: &str,
    service: &str,
    json: bool,
) -> i32 {
    let detail = match ctx.resident_ops().service_detail(module, service) {
        Ok(d) => d,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    if json {
        ctx.emit_line(
            &serde_json::to_string_pretty(&serde_json::json!({ "service": detail.to_json() }))
                .unwrap_or_default()
                .to_string(),
        );
        return 0;
    }
    ctx.emit_line(&format!(
        "常驻服务 {}.{}（{}）· {} · {}",
        detail.module,
        detail.name,
        detail.adapter,
        detail.state.label(),
        detail.approval.label()
    ));
    if !detail.reason.is_empty() {
        ctx.emit_line(&format!("  [说明] {}", detail.reason));
    }
    if let Some(problem) = &detail.refresh_problem {
        ctx.emit_line(&format!("  [刷新验证失败] {}", problem));
    }
    if detail.approved.is_empty() {
        ctx.emit_line("  已批准基线：无");
    } else {
        ctx.emit_line(&format!("  已批准基线（{} 项）：", detail.approved.len()));
        for rec in &detail.approved {
            print_operation(ctx, &rec.operation, &rec.digest);
        }
    }
    if let Some(digest) = &detail.candidate_digest {
        ctx.emit_line(&format!(
            "  当前发现（{} 项，候选摘要 {}）：",
            detail.discovered.len(),
            digest
        ));
        for rec in &detail.discovered {
            print_operation(ctx, &rec.operation, &rec.digest);
        }
    }
    if !detail.changes.is_empty() {
        ctx.emit_line("  差异：");
        for change in &detail.changes {
            let mut why: Vec<&str> = Vec::new();
            if change.description_changed {
                why.push("说明变了");
            }
            if change.parameters_changed {
                why.push("参数变了");
            }
            let tail = if why.is_empty() {
                String::new()
            } else {
                format!("（{}）", why.join("、"))
            };
            ctx.emit_line(&format!(
                "    {} {}{}",
                change.kind.label(),
                change.name,
                tail
            ));
        }
    }
    if !detail.rejected.is_empty() {
        ctx.emit_line(&format!(
            "  已保留旧清单的候选：{}",
            detail.rejected.join("、")
        ));
    }
    if detail.approval.pending() {
        ctx.emit_line("  下一步：resident approve <模块> <服务> 确认当前定义；resident keep_old <模块> <服务> 保留旧清单。");
    }
    ctx.emit_line("  说明：已建立会话保留创建时的操作说明快照；批准只改变可用性，新说明在新建或重建会话后生效。");
    0
}

/// 目的：打印一个操作的完整定义与摘要（CLI 详情用）。
fn print_operation(
    ctx: &dyn CliCommandHost,
    op: &crate::units::business::residents::api::Operation,
    digest: &str,
) {
    let desc = if op.description.trim().is_empty() {
        "（空）"
    } else {
        op.description.as_str()
    };
    let params = match &op.parameters {
        Some(v) => serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string()),
        None => "（未声明）".to_string(),
    };
    let short: String = digest.chars().take(12).collect();
    ctx.emit_line(&format!("    - {} [{}]", op.name, short));
    ctx.emit_line(&format!("      说明：{}", desc));
    ctx.emit_line(&format!("      参数：{}", params));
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
                    "approval": s.approval.label(),
                    "approval_code": s.approval.code(),
                    "pending": s.approval.pending(),
                    "refresh_problem": s.refresh_problem,
                    "sandbox": if s.run == "full" { "none" } else { "fenced" },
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
        let sandbox = if s.run == "full" {
            "无沙箱（run: full）"
        } else {
            "围栏运行（fenced）"
        };
        let tail = format!("{} · {} · {}", note, sandbox, s.approval.label());
        ctx.emit_line(&format!(
            "  {:<24} {:<12} {}{}",
            format!("{}.{}", s.module, s.name),
            s.adapter,
            s.state.label(),
            tail,
        ));
    }
    0
}

/// 目的：核心级 MCP 连接面板——列清单、增删改、启停 / 开关、查看 / 确认定义、人类调用工具（都走统一入站面 / 动作面）。
pub(super) fn mcp_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => {
            let list = match ctx.resident_ops().connections() {
                Ok(v) => v,
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    return 1;
                }
            };
            if json {
                ctx.emit_line(
                    &serde_json::to_string_pretty(&json!({
                        "connections": list.iter().map(|c| c.to_json()).collect::<Vec<_>>(),
                    }))
                    .unwrap_or_default()
                    .to_string(),
                );
                return 0;
            }
            if list.is_empty() {
                ctx.emit_line("（没有 MCP 连接）用 mcp add 添加（help mcp 看写法）");
            }
            for c in &list {
                ctx.emit_line(&format!(
                    "  {} · {} · {} · {} · {} · 密钥{} · 工具：{}",
                    c.id,
                    c.transport,
                    c.target,
                    c.state.label(),
                    c.approval.label(),
                    if c.key_configured {
                        "已配置"
                    } else {
                        "未配置"
                    },
                    if c.operations.is_empty() {
                        "（无已批准基线）".to_string()
                    } else {
                        c.operations
                            .iter()
                            .map(|o| o.name.clone())
                            .collect::<Vec<_>>()
                            .join("、")
                    }
                ));
            }
            0
        }
        Some("view") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            mcp_detail(ctx, &id, json)
        }
        Some("add") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let mut payload = json!({
                "id": id,
                "transport": text(args, "transport").unwrap_or_default(),
                "url": text(args, "url").unwrap_or_default(),
                "command": text(args, "command").unwrap_or_default(),
                "auth": text(args, "auth").unwrap_or_else(|| "none".to_string()),
                "header": text(args, "header").unwrap_or_default(),
                "api_key": text(args, "api_key").unwrap_or_default(),
            });
            if let Some(timeout) = num(args, "timeout") {
                payload["timeout_secs"] = json!(timeout);
            }
            if let Some(enabled) = args.get("enabled").and_then(Value::as_bool) {
                payload["enabled"] = json!(enabled);
            }
            let expected = num(args, "expected_version")
                .unwrap_or_else(|| ctx.resident_ops().residents_version());
            payload["expected_version"] = json!(expected);
            let code = act_and_print(
                ctx,
                CommandCall {
                    id: "upsert_mcp_connection".to_string(),
                    args: payload,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            );
            if code == 0 && !json {
                let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                if enabled {
                    ctx.emit_line(&format!(
                        "下一步：mcp start {} 启动并发现工具，mcp view {} 查看定义，mcp approve {} 确认当前定义（首次基线必须由你显式确认，未确认前模型看不到该连接的工具；已建立会话需新建 / 重建后才能使用）。",
                        id, id, id
                    ));
                } else {
                    ctx.emit_line(&format!(
                        "提示：连接 {} 未启用 / 未启动，工具定义待确认；mcp enable {} 启用并启动后再执行 mcp approve {}（未确认前模型看不到该连接的工具）。",
                        id, id, id
                    ));
                }
            }
            code
        }
        Some("rm") => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            act_and_print(
                ctx,
                CommandCall {
                    id: "remove_mcp_connection".to_string(),
                    args: json!({
                        "id": id,
                        "expected_version": num(args, "expected_version").unwrap_or_else(|| ctx.resident_ops().residents_version())
                    }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some("call") => {
            let (Some(id), Some(tool)) = (text(args, "id"), text(args, "tool")) else {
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
            match ctx
                .resident_ops()
                .connection_call(&id, &tool, &params, None)
            {
                Ok(receipt) => {
                    if json {
                        ctx.emit_line(
                            &json!({ "ok": receipt.ok, "output": receipt.output }).to_string(),
                        );
                    } else {
                        ctx.emit_line(&receipt.output);
                    }
                    if receipt.ok { 0 } else { 1 }
                }
                Err(e) => {
                    ctx.emit_line(&format!("[错误] {}", e));
                    1
                }
            }
        }
        Some(action @ ("start" | "stop" | "enable" | "disable" | "approve" | "keep_old")) => {
            let Some(id) = text(args, "id") else {
                ctx.emit_line(&format!("[用法] {}", usage));
                return 2;
            };
            let mut call_args = json!({
                "id": id,
                "action": action,
                "lease": "",
            });
            if matches!(action, "enable" | "disable" | "approve" | "keep_old") {
                call_args["expected_version"] = json!(
                    num(args, "expected_version")
                        .unwrap_or_else(|| ctx.resident_ops().residents_version())
                );
            }
            let code = act_and_print(
                ctx,
                CommandCall {
                    id: "control_mcp_connection".to_string(),
                    args: call_args,
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            );
            if !json && matches!(action, "approve" | "keep_old") {
                mcp_detail(ctx, &id, false);
            } else if !json {
                return mcp_cmd(ctx, &json!({ "action": "list" }), false, usage);
            }
            code
        }
        Some(other) => {
            ctx.emit_line(&format!("[用法] {}（收到 {}）", usage, other));
            2
        }
    }
}

/// 目的：显示一条核心级 MCP 连接的完整操作定义 / 差异 / 批准状态（人经 CLI 查看；发现但未批准的定义不进模型提示词）。
pub(super) fn mcp_detail(ctx: &dyn CliCommandHost, id: &str, json: bool) -> i32 {
    let detail = match ctx.resident_ops().connection_detail(id) {
        Ok(d) => d,
        Err(e) => {
            ctx.emit_line(&format!("[错误] {}", e));
            return 1;
        }
    };
    if json {
        ctx.emit_line(
            &serde_json::to_string_pretty(&json!({ "connection": detail.to_json() }))
                .unwrap_or_default()
                .to_string(),
        );
        return 0;
    }
    ctx.emit_line(&format!(
        "MCP 连接 {}（{} {}）· {} · {} · 密钥{}",
        detail.id,
        detail.transport,
        detail.target,
        detail.state.label(),
        detail.approval.label(),
        if detail.key_configured {
            "已配置"
        } else {
            "未配置"
        }
    ));
    if !detail.reason.is_empty() {
        ctx.emit_line(&format!("  [说明] {}", detail.reason));
    }
    if let Some(problem) = &detail.refresh_problem {
        ctx.emit_line(&format!("  [刷新失败] {}", problem));
    }
    ctx.emit_line(&format!("  已批准：{} 项", detail.approved.len()));
    for op in &detail.approved {
        ctx.emit_line(&format!(
            "    - {}：{}",
            op.operation.name, op.operation.description
        ));
    }
    if !detail.changes.is_empty() {
        ctx.emit_line("  差异：");
        for c in &detail.changes {
            ctx.emit_line(&format!("    - {} [{}]", c.name, c.kind.label()));
        }
    }
    if detail.approval.pending() {
        ctx.emit_line(&format!(
            "  下一步：mcp approve {} 确认当前定义；mcp keep_old {} 保留旧清单（未确认前模型看不到该连接的工具）。",
            detail.id, detail.id
        ));
    }
    ctx.emit_line(
        "  说明：已建立会话保留创建时的工具面快照；确认后需新建 / 重建会话才会出现新工具。",
    );
    0
}
