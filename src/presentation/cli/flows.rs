//! 目的：会话流：单 agent、代理、协作、供应商、模型与核心设置各一条交互流程。
//! 管：每条流程的接线与收尾；共用的小输入助手也在这里。
//! 不管：命令分发、事件渲染、裁决回合。
//! 联动：`cli/gate.rs`、`cli/view.rs`、`cli/commands.rs`

use super::shell::Outcome;
use super::*;
use crate::presentation::faces::Faces;
use crate::units::business::system::api::System;
use serde_json::{Value, json};

/// 目的：会话里的提示符：一行输入的归属只在这里判一次——`/` 开头是命令，其余都是发给这条会话的消息。
/// 参数：`cursor` 是事件台游标（跟读用）；`opts` 是同一个呈现选项（`/web` 之类要拿默认端口）。
/// 返回：离开这条会话的去向（Ctrl+C 两次回转录中心、`/web` 转界面、`/exit` 退出进程）。
/// 约束：空行不再结束会话（以前那是隐藏语义）；`//` 转义成字面的 `/`；
/// Ctrl+C 只是离开提示符，会话本身照跑（停活是另一回事）。
fn talk(
    faces: &Faces,
    system: &dyn System,
    sid: &str,
    cursor: &mut u64,
    opts: &shell::Opts,
) -> Outcome {
    loop {
        let raw = match term::ask_session("你>") {
            term::Answer::Line(raw) => raw,
            term::Answer::Interrupt => {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] 已离开这条会话（会话还在，没停）",
                ));
                return Outcome::Done(0);
            }
            term::Answer::Eof => {
                eof_stop(faces, sid);
                return Outcome::Done(0);
            }
        };
        let line = raw.trim();
        if line.is_empty() {
            term::line(&term::ink(
                theme::Ink::Dim,
                "[提示] 空行不发送任何东西：Ctrl+C 两次离开这条会话",
            ));
            continue;
        }
        if let Some(literal) = line.strip_prefix("//") {
            say(faces, sid, cursor, literal);
            continue;
        }
        if let Some(cmd) = line.strip_prefix('/') {
            let cmd = cmd.trim();
            if cmd.is_empty() {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] / 后面写命令（help 看全部命令）",
                ));
                continue;
            }
            match shell::run_line(faces, system, cmd, opts) {
                Outcome::Done(_) => continue,
                other => return other,
            }
        }
        say(faces, sid, cursor, line);
    }
}

/// 目的：共享区的一句话——绑了外部根就不说；没绑说原因，并交代共享区落在产品内（不塞进括号）。
fn workspace_note(opts: &shell::Opts) {
    if let Some(why) = &opts.workspace_skip {
        term::line(&term::ink(
            theme::Ink::Dim,
            &format!(
                "[提示] {}；这次会话落在产品内默认工作区（共享区在 work/）",
                why
            ),
        ));
    }
}

/// 目的：建完会话的第一行：会话名 + 这次新建工作区的共享区（绑了外部根才写路径；没绑由 `workspace_note` 说明）。
fn opened_line(what: &str, sid: &str, opts: &shell::Opts) -> String {
    match &opts.workspace {
        Some(root) => format!(
            "（{} {} —— 共享区 {}，输入消息，Ctrl+C 两次离开）",
            what,
            sid,
            root.display()
        ),
        None => format!("（{} {} —— 输入消息，Ctrl+C 两次离开）", what, sid),
    }
}

/// 目的：把一句话发给会话并跟读结果（终端只在最终结果上渲染）。
fn say(faces: &Faces, sid: &str, cursor: &mut u64, text: &str) {
    let say = text.to_string();
    match act_interactive(faces, sid, CliAction::Say(say), cursor, Output::Final) {
        Ok(acted) => follow(faces, sid, cursor, acted),
        Err(e) => println!("[错误] {}", e),
    }
}

/// 目的：单 agent 会话：点名的 agent 一起干同一件事，进转录提示符直到 Ctrl+C 两次或 `/exit`。
pub(super) fn single_flow(
    faces: &Faces,
    system: &dyn System,
    args: &Value,
    opts: &shell::Opts,
) -> Outcome {
    let views = match faces.registry.agents() {
        Ok(v) => v,
        Err(e) => {
            println!("[错误] {}", e);
            return Outcome::Done(1);
        }
    };
    if views.is_empty() {
        println!("[错误] {}（CLI 不再直接点模块）", NO_AGENTS);
        return Outcome::Done(1);
    }
    // 点名 1 个 = 直接用该 agent（模块数不限）；点名多个 / 无参 = 全部。
    // **「多个并成一个临时组合」的组合语义由核心在建工作时收口**（前端只交点名结果）。
    let names = text(args, "agents").unwrap_or_default();
    let picked: Vec<AgentMeta> = if names.trim().is_empty() {
        views
            .iter()
            .map(crate::units::pure::registry_model::api::agent_meta)
            .collect()
    } else {
        match pick_agents(faces, &split_names(&names)) {
            Ok(l) => l,
            Err(e) => {
                println!("[错误] {}", e);
                return Outcome::Done(1);
            }
        }
    };
    // 工作区与执行环境：先查复用、未命中问策略再选执行环境（纯问卷，取消整份丢弃）。
    let draft = match prepare_session(faces, opts) {
        Ok(Some(d)) => d,
        Ok(None) => {
            term::line(&term::ink(theme::Ink::Dim, "[提示] 已取消：没建成会话"));
            return Outcome::Done(0);
        }
        Err(e) => {
            term::line(&term::ink(theme::Ink::Dim, &format!("[错误] {}", e)));
            return Outcome::Done(1);
        }
    };
    // 订阅起点：命令回包只给头部序号，事实一律从事件台按 since 取。
    let mut cursor = faces.events.head();
    let Draft {
        workspace,
        root,
        bench,
        sandbox,
    } = draft;
    let sid = match create_session_action(
        faces,
        SessionAsk {
            name: None,
            kind: "single",
            agents: &picked,
            task: None,
            sandbox,
            workspace: workspace.as_deref(),
            root: root.as_deref(),
            bench: bench.as_deref(),
        },
    ) {
        Ok(sid) => sid,
        Err(e) => {
            println!("[错误] {}", e);
            return Outcome::Done(1);
        }
    };
    cursor = drain(faces, &sid, cursor);
    workspace_note(opts);
    println!("{}", opened_line("单 agent", &sid, opts));
    talk(faces, system, &sid, &mut cursor, opts)
}

/// 目的：把决定权整块交给核心：**没有名单**（核心自己挑人、建子工作），接着就是跟它对话。 选这一类型本身就是**授予全权**（`proxy` → `meta.delegation`）。
/// 参数：`seed` 是进来之前就打好的那句话（转录中心顶层直接敲消息时用），先发出去再进提示符。
pub(super) fn proxy_flow(
    faces: &Faces,
    system: &dyn System,
    seed: Option<String>,
    opts: &shell::Opts,
) -> Outcome {
    let draft = match prepare_session(faces, opts) {
        Ok(Some(d)) => d,
        Ok(None) => {
            if seed.is_some() {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] 已取消建会话；这句话还在输入历史里，按 ↑ 可找回。",
                ));
            } else {
                term::line(&term::ink(theme::Ink::Dim, "[提示] 已取消：没建成会话"));
            }
            return Outcome::Done(0);
        }
        Err(e) => {
            term::line(&term::ink(theme::Ink::Dim, &format!("[错误] {}", e)));
            if seed.is_some() {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] 这句话没有发送；要重发就先选执行环境（--sandbox <id> / --no-sandbox）。",
                ));
            }
            return Outcome::Done(1);
        }
    };
    // 订阅起点：命令回包只给头部序号，事实一律从事件台按 since 取。
    let mut cursor = faces.events.head();
    let Draft {
        workspace,
        root,
        bench,
        sandbox,
    } = draft;
    let sid = match create_session_action(
        faces,
        SessionAsk {
            name: None,
            kind: "proxy",
            agents: &[],
            task: None,
            sandbox,
            workspace: workspace.as_deref(),
            root: root.as_deref(),
            bench: bench.as_deref(),
        },
    ) {
        Ok(sid) => sid,
        Err(e) => {
            println!("[错误] {}", e);
            return Outcome::Done(1);
        }
    };
    cursor = drain(faces, &sid, cursor);
    workspace_note(opts);
    println!("{}", opened_line("核心代理", &sid, opts));
    if let Some(seed) = seed {
        say(faces, &sid, &mut cursor, &seed);
    }
    talk(faces, system, &sid, &mut cursor, opts)
}

/// 目的：协作会话：给需求、点名单（或让核心代拟），之后一律按裁决卡推进。
/// 约束：形状只由会话类型表定——`collab` 就是表里的那一条，命令没有现拼流程的参数。
pub(super) fn collab_flow(faces: &Faces, args: &Value, opts: &shell::Opts) {
    let names = text(args, "agents").unwrap_or_default();
    let trimmed = names.trim();
    let delegate = trimmed.is_empty() || trimmed == "?";
    let task = match term::ask("需求>") {
        term::Answer::Line(task) => task,
        // Ctrl+C = 这一步不答了：不建会话。输入到尽头仍按老规矩用空需求（脚本口径不变）。
        term::Answer::Interrupt => {
            term::line(&term::ink(theme::Ink::Dim, "[提示] 已取消：没建成会话"));
            return;
        }
        term::Answer::Eof => String::new(),
    };
    // 代拟（无参或 ?）= 核心拟名单；点名 = 用登记处里的那几个 agent。
    let agents: Vec<AgentMeta> = if delegate {
        Vec::new()
    } else {
        match pick_agents(faces, &split_names(trimmed)) {
            Ok(l) => l,
            Err(e) => {
                println!("[错误] {}", e);
                return;
            }
        }
    };
    let draft = match prepare_session(faces, opts) {
        Ok(Some(d)) => d,
        Ok(None) => {
            term::line(&term::ink(theme::Ink::Dim, "[提示] 已取消：没建成会话"));
            return;
        }
        Err(e) => {
            term::line(&term::ink(theme::Ink::Dim, &format!("[错误] {}", e)));
            return;
        }
    };
    let mut cursor = faces.events.head();
    // 代拟由形态派生（协作 + 没给名单 = 核心按需求拟名单）；CLI 只交点名结果。
    let Draft {
        workspace,
        root,
        bench,
        sandbox,
    } = draft;
    let sid = match create_session_action(
        faces,
        SessionAsk {
            name: None,
            kind: "collab",
            agents: &agents,
            task: Some(&task),
            sandbox,
            workspace: workspace.as_deref(),
            root: root.as_deref(),
            bench: bench.as_deref(),
        },
    ) {
        Ok(sid) => {
            cursor = drain(faces, &sid, cursor);
            workspace_note(opts);
            println!("{}", opened_line("协作会话", &sid, opts));
            sid
        }
        Err(e) => {
            println!("[错误] {}", e);
            return;
        }
    };

    // 裁决门：**按卡片上的选项作答**（名单确认 / 开始讨论 / 请教 / 方案待审 / 节点没过都走这里）。
    answer_gates(faces, &sid, &mut cursor);
}

/// 目的：供应商登记：列清单、登记（含只换密钥）、移除、按端点发现可用模型——写操作一律落动作面。
pub(super) fn provider_flow(faces: &Faces, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => {
            let views = match faces.registry.providers() {
                Ok(v) => v,
                Err(e) => {
                    println!("[错误] {}", e);
                    return 1;
                }
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "providers": views }))
                        .unwrap_or_default()
                );
                return 0;
            }
            if views.is_empty() {
                println!("（无供应商）用 provider add 添加（help provider 看写法）");
            }
            for p in &views {
                println!("  {}", provider_line(p));
            }
            0
        }
        Some(action @ ("add" | "key")) => {
            let Some(id) = text(args, "id") else {
                println!("[用法] {}（{} 需要 id）", usage, action);
                return 2;
            };
            // key = 只换密钥：端点沿用登记处里已有的那一条。
            let base_url = match text(args, "base_url") {
                Some(u) => u,
                None => match faces
                    .registry
                    .providers()
                    .ok()
                    .and_then(|v| v.into_iter().find(|p| p.id == id))
                {
                    Some(p) => p.base_url,
                    None => {
                        println!(
                            "[错误] 无此供应商：{}（先 provider add 添加，help provider 看写法）",
                            id
                        );
                        return 1;
                    }
                },
            };
            let mut payload = json!({ "id": id, "base_url": base_url });
            if let Some(key) = text(args, "api_key") {
                payload["api_key"] = Value::String(key);
            }
            act_and_print(
                faces,
                ActionCall {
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
                println!("[用法] {}（rm 需要 id）", usage);
                return 2;
            };
            act_and_print(
                faces,
                ActionCall {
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
                println!("[用法] {}（discover 需要 id）", usage);
                return 2;
            };
            act_and_print(
                faces,
                ActionCall {
                    id: "discover_models".to_string(),
                    args: json!({ "id": id }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            println!("[用法] {}（收到 {}）", usage, other);
            2
        }
    }
}

/// 目的：模型登记：列清单（标出核心默认）、登记、移除——写操作一律落动作面。
pub(super) fn model_flow(faces: &Faces, args: &Value, json: bool, usage: &str) -> i32 {
    match text(args, "action").as_deref() {
        None | Some("list") => {
            let views = match faces.registry.models() {
                Ok(v) => v,
                Err(e) => {
                    println!("[错误] {}", e);
                    return 1;
                }
            };
            let core = faces.registry.core_model().ok().flatten();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "models": views,
                        "core": core,
                    }))
                    .unwrap_or_default()
                );
                return 0;
            }
            if views.is_empty() {
                println!("（无模型）用 model add 添加（help model 看写法）");
            }
            for m in &views {
                println!("  {}", model_line(m, core.as_deref()));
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
                println!("[用法] {}", usage);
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
                faces,
                ActionCall {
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
                println!("[用法] {}（rm 需要 id）", usage);
                return 2;
            };
            act_and_print(
                faces,
                ActionCall {
                    id: "remove_model".to_string(),
                    args: json!({ "id": id }),
                    caller: Caller::User,
                    out: Output::Final,
                },
                json,
            )
        }
        Some(other) => {
            println!("[用法] {}（收到 {}）", usage, other);
            2
        }
    }
}

/// 目的：核心默认模型：不带参数看当前，带参数切过去（切换落动作面）。
pub(super) fn core_flow(faces: &Faces, args: &Value, json: bool) -> i32 {
    let Some(model) = text(args, "model") else {
        let cur = faces.registry.core_model().ok().flatten();
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "core": cur })).unwrap_or_default()
            );
        } else {
            println!(
                "核心默认模型：{}",
                cur.unwrap_or_else(|| "（未设定）".to_string())
            );
        }
        return 0;
    };
    act_and_print(
        faces,
        ActionCall {
            id: "set_core_model".to_string(),
            args: json!({ "id": model }),
            caller: Caller::User,
            out: Output::Final,
        },
        json,
    )
}

/// 目的：CLI 读输入读到尽头（EOF）时，把挂着的裁决按**停止 = 拒绝**收场——前端负责解开等待方。
/// 返回：真的停下了这条（整棵）会话。
/// 约束：停止 = 拒绝（整队作废）；没人答就是失败（没有默认项）——把它当放行等于替用户做决定。
pub(crate) fn eof_stop(faces: &Faces, sid: &str) -> bool {
    println!("[提示] 输入已到尽头：挂着的裁决按「停止 = 拒绝」收场，这一趟不继续。");
    !faces.runtime.stop(sid).is_empty()
}

/// 目的：读一行输入；**没读到行就给 `None`**——Ctrl+C 是「这一问不答了」，EOF 是「没人在键盘前」，
///   两者收场不同，由调用方各自决定，这里只把「没拿到行」传出去。
pub(super) fn prompt_opt(text: &str) -> Option<String> {
    match term::ask(text) {
        term::Answer::Line(line) => Some(line),
        term::Answer::Eof | term::Answer::Interrupt => None,
    }
}

pub(super) fn prompt(text: &str) -> String {
    prompt_opt(text).unwrap_or_default()
}

pub(super) fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

/// 目的：这次启动用哪个执行环境：--sandbox <id> / --no-sandbox 先定；没给就在交互终端里就地选。
/// 参数：`bench` 是这次工作区的工作台策略（复用=工作区定的；新建=刚选的）——后端按它的围栏需求过滤可用档。
/// 返回：Some(id) = 选定；None = 用户取消（不建会话，调用方保留已输入的文本）。
/// 约束：预选第一个可用档，回车接受；不合配的档列出原因（不隐藏）；零可用档如实拒绝，不静默降级。
/// 错误：非交互终端没有旗标时如实拒绝；登记表读不到或为空也拒绝——策略表归后端，CLI 不复制一份。
fn sandbox_choice(
    faces: &Faces,
    opts: &shell::Opts,
    bench: Option<&str>,
) -> Result<Option<String>, String> {
    if let Some(id) = &opts.sandbox {
        return Ok(Some(id.clone()));
    }
    let choices = faces
        .work
        .sandbox_choices(opts.workspace.as_deref(), bench)?;
    let ids = choices
        .policies
        .iter()
        .map(|p| p.decl.id.clone())
        .collect::<Vec<_>>()
        .join("、");
    let refused = || {
        format!(
            "创建会话必须选择执行环境：用 --sandbox <id> 指定（可用：{}），不套沙箱用 --no-sandbox",
            ids
        )
    };
    if choices.policies.is_empty() {
        return Err(format!("{}（登记处没有可选策略）", refused()));
    }
    // 非交互输入（管道 / 脚本）不能就地选：继续用旗标，避免悄悄吃掉下一行输入。
    if !term::can_prompt() {
        return Err(refused());
    }
    // 预选第一个可用档（后端已按工作台围栏需求过滤）；一个都没有就如实拒绝，不替用户降级。
    let preselect = match choices.policies.iter().find(|p| p.available) {
        Some(p) => p,
        None => {
            for (i, p) in choices.policies.iter().enumerate() {
                term::line(&format!(
                    "  {}. {}（{}；不可用：{}）",
                    i + 1,
                    p.decl.name,
                    p.decl.id,
                    p.refusal
                ));
            }
            return Err(format!(
                "{}（没有可用的执行环境：上面列了每一档为什么不可用）",
                refused()
            ));
        }
    };
    term::line(&term::ink(
        theme::Ink::Dim,
        &format!(
            "[提示] 新建会话要选执行环境（回车接受预选「{}」，Ctrl+C 取消）",
            preselect.decl.name
        ),
    ));
    for (i, p) in choices.policies.iter().enumerate() {
        let hint = if p.decl.hint.is_empty() {
            String::new()
        } else {
            format!(" — {}", p.decl.hint)
        };
        let state = if p.available {
            "可用".to_string()
        } else if p.refusal.is_empty() {
            "不可用".to_string()
        } else {
            format!("不可用：{}", p.refusal)
        };
        let mark = if p.decl.id == preselect.decl.id {
            "（预选）"
        } else {
            ""
        };
        term::line(&format!(
            "  {}. {}{}（{}；{}）{}",
            i + 1,
            p.decl.name,
            hint,
            p.decl.id,
            state,
            mark
        ));
    }
    loop {
        match term::ask("执行环境>") {
            term::Answer::Line(raw) => {
                let raw = raw.trim();
                if raw.is_empty() {
                    return Ok(Some(preselect.decl.id.clone()));
                }
                let picked = if let Ok(n) = raw.parse::<usize>() {
                    n.checked_sub(1).and_then(|i| choices.policies.get(i))
                } else {
                    choices.policies.iter().find(|p| p.decl.id == raw)
                };
                match picked {
                    Some(p) if p.available => return Ok(Some(p.decl.id.clone())),
                    Some(p) => {
                        let why = if p.refusal.is_empty() {
                            "现在不可用"
                        } else {
                            &p.refusal
                        };
                        term::line(&term::ink(
                            theme::Ink::Dim,
                            &format!("[提示] {}：{}", p.decl.name, why),
                        ));
                    }
                    None => term::line(&term::ink(
                        theme::Ink::Dim,
                        "[提示] 没有这个执行环境：输入编号或 id",
                    )),
                }
            }
            term::Answer::Interrupt => return Ok(None),
            term::Answer::Eof if term::tty() => return Ok(None),
            term::Answer::Eof => return Err(refused()),
        }
    }
}

/// 目的：新建工作区时定工作台策略：--no-version-control 给 plain；给了执行环境旗标就随之派生；
///   否则交互终端里问一次（预选缺省）。复用已有工作区时不走这里（策略由工作区定）。
/// 返回：Some(id) = 选定；None = 用户取消。
fn new_workspace_bench(faces: &Faces, opts: &shell::Opts) -> Result<Option<String>, String> {
    let plain = crate::units::business::workbench::api::PLAIN_POLICY;
    let none = crate::units::business::sandbox::api::NONE_POLICY;
    if opts.no_version_control {
        return Ok(Some(plain.to_string()));
    }
    let choices = faces.work.bench_choices()?;
    if let Some(sb) = &opts.sandbox {
        // 执行环境旗标已定：无沙箱只能不版本控制，其余用缺省策略，不再问。
        let id = if sb == none {
            plain.to_string()
        } else {
            choices.default.clone()
        };
        return Ok(Some(id));
    }
    if !term::can_prompt() {
        return Ok(Some(choices.default.clone()));
    }
    bench_ask(&choices)
}

/// 目的：交互选工作台策略：列出登记表里的策略，预选缺省，回车接受；Ctrl+C 取消。
fn bench_ask(
    choices: &crate::units::business::workbench::api::BenchChoices,
) -> Result<Option<String>, String> {
    let preselect = choices
        .policies
        .iter()
        .find(|p| p.id == choices.default)
        .or_else(|| choices.policies.first());
    let Some(pre) = preselect else {
        return Err("登记处没有可选的工作台策略".to_string());
    };
    term::line(&term::ink(
        theme::Ink::Dim,
        &format!(
            "[提示] 新建工作区要选工作台策略（回车接受预选「{}」，Ctrl+C 取消）",
            pre.name
        ),
    ));
    for (i, p) in choices.policies.iter().enumerate() {
        let hint = if p.hint.is_empty() {
            String::new()
        } else {
            format!(" — {}", p.hint)
        };
        let mark = if p.id == pre.id { "（预选）" } else { "" };
        term::line(&format!(
            "  {}. {}{}（{}）{}",
            i + 1,
            p.name,
            hint,
            p.id,
            mark
        ));
    }
    loop {
        match term::ask("工作台策略>") {
            term::Answer::Line(raw) => {
                let raw = raw.trim();
                if raw.is_empty() {
                    return Ok(Some(pre.id.clone()));
                }
                let picked = if let Ok(n) = raw.parse::<usize>() {
                    n.checked_sub(1).and_then(|i| choices.policies.get(i))
                } else {
                    choices.policies.iter().find(|p| p.id == raw)
                };
                match picked {
                    Some(p) => return Ok(Some(p.id.clone())),
                    None => term::line(&term::ink(
                        theme::Ink::Dim,
                        "[提示] 没有这个工作台策略：输入编号或 id",
                    )),
                }
            }
            term::Answer::Interrupt => return Ok(None),
            term::Answer::Eof if term::tty() => return Ok(None),
            term::Answer::Eof => {
                return Err(
                    "新建工作区要选工作台策略：用 --no-version-control 选无版本控制".to_string(),
                );
            }
        }
    }
}

/// 目的：一次建会话的工作区与执行环境草稿（纯问卷，零副作用）：取消就整份丢弃，提交才落 create_session。
struct Draft {
    /// 复用已有工作区的 id（与 root 互斥）。
    workspace: Option<String>,
    /// 新建工作区的外部根（None = 产品内默认工作区）。
    root: Option<std::path::PathBuf>,
    /// 新建工作区的工作台策略（复用时 None，由工作区定）。
    bench: Option<String>,
    sandbox: String,
}

/// 目的：建会话前的问卷：先按启动根查工作区——命中就复用（明示），未命中就问一次工作台策略再新建；
///   然后按工作区的围栏需求选执行环境（预选第一个可用档）。
/// 返回：Some(草稿) = 问卷答完，可提交；None = 用户取消（什么都没建，调用方保留已输入的文本）。
/// 约束：问卷阶段零副作用——不建工作区、不建会话；提交是一次 create_session，失败由后端整体回滚。
fn prepare_session(faces: &Faces, opts: &shell::Opts) -> Result<Option<Draft>, String> {
    // 先查启动目录是否已登记为工作区；未登记先问一次信任，才允许以它为外部根建工作区。
    // 答否 / 非交互：回退产品内默认工作区（不建记录、不绑定外部目录）。
    let mut root = opts.workspace.clone();
    let mut existing = faces.work.workspace_at(root.as_deref())?;
    if existing.is_none()
        && let Some(dir) = root.as_deref()
    {
        match trust_workspace(dir)? {
            Some(true) => {}
            Some(false) => {
                root = None;
                existing = faces.work.workspace_at(None)?;
            }
            None => return Ok(None),
        }
    }
    let (ws_id, bench_id) = match existing {
        Some(view) => {
            term::line(&term::ink(
                theme::Ink::Dim,
                &format!(
                    "[提示] 复用工作区「{}」（工作台：{}）",
                    view.name, view.policy_label
                ),
            ));
            (Some(view.id), view.policy)
        }
        None => {
            let Some(b) = new_workspace_bench(faces, opts)? else {
                return Ok(None);
            };
            (None, b)
        }
    };
    let Some(sandbox) = sandbox_choice(faces, opts, Some(bench_id.as_str()))? else {
        return Ok(None);
    };
    let reuse = ws_id.is_some();
    Ok(Some(Draft {
        workspace: ws_id,
        root: if reuse { None } else { root },
        bench: if reuse { None } else { Some(bench_id) },
        sandbox,
    }))
}

/// 目的：把启动目录登记为工作区前的信任问：共享区会变成这个目录，agent 的改动会落在这里。
/// 返回：Some(true) = 创建；Some(false) = 不创建并回退产品内默认工作区；None = 用户取消整份问卷。
/// 约束：非交互（不能提问）一律不自动绑定；用户只回 y/yes/是 才算信任，默认（回车）是否决。
pub(super) fn trust_workspace(dir: &std::path::Path) -> Result<Option<bool>, String> {
    term::line(&term::ink(
        theme::Ink::Dim,
        &format!("[提示] 当前目录还不是工作区：{}", dir.display()),
    ));
    term::line(&term::ink(
        theme::Ink::Dim,
        "把它创建为工作区后，共享区就是这个目录（agent 的改动会落在这里；版本库与私沙仍在产品内）",
    ));
    if !term::can_prompt() {
        term::line(&term::ink(
            theme::Ink::Dim,
            "[提示] 非交互模式不自动把启动目录建成工作区：这次落产品内默认工作区（要绑定请显式创建工作区）",
        ));
        return Ok(Some(false));
    }
    loop {
        match term::ask("信任并创建为工作区？[y/N]") {
            term::Answer::Line(raw) => match raw.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" | "是" => return Ok(Some(true)),
                "" | "n" | "no" | "否" => return Ok(Some(false)),
                _ => term::line(&term::ink(theme::Ink::Dim, "[提示] 回答 y 或 n")),
            },
            // Ctrl+C / 输入到尽头：都不创建（也不吞掉已经输入的那句话）。
            term::Answer::Interrupt => return Ok(None),
            term::Answer::Eof => return Ok(Some(false)),
        }
    }
}
