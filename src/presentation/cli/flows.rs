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
            &format!("[提示] {}；这次新建的工作区共享区放在产品内 work/", why),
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
    // 执行环境：命令行旗标说了算（--sandbox / --no-sandbox）；没给就在交互终端里就地选，不替用户挑档。
    let sandbox = match sandbox_choice(faces, opts) {
        Ok(Some(id)) => id,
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
    let bench = bench_choice(opts, &sandbox);
    let sid = match create_session_action(
        faces,
        SessionAsk {
            name: None,
            kind: "single",
            agents: &picked,
            task: None,
            sandbox,
            workspace: opts.workspace.as_deref(),
            bench,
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
    let sandbox = match sandbox_choice(faces, opts) {
        Ok(Some(id)) => id,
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
    let bench = bench_choice(opts, &sandbox);
    let sid = match create_session_action(
        faces,
        SessionAsk {
            name: None,
            kind: "proxy",
            agents: &[],
            task: None,
            sandbox,
            workspace: opts.workspace.as_deref(),
            bench,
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
    let sandbox = match sandbox_choice(faces, opts) {
        Ok(Some(id)) => id,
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
    let bench = bench_choice(opts, &sandbox);
    let sid = match create_session_action(
        faces,
        SessionAsk {
            name: None,
            kind: "collab",
            agents: &agents,
            task: Some(&task),
            sandbox,
            workspace: opts.workspace.as_deref(),
            bench,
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
pub(super) fn provider_flow(faces: &Faces, args: &Value, json: bool) -> i32 {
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
                println!("（无供应商）用 provider add <id> <base_url> --api-key <key> 添加");
            }
            for p in &views {
                println!("  {}", provider_line(p));
            }
            0
        }
        Some(action @ ("add" | "key")) => {
            let Some(id) = text(args, "id") else {
                println!(
                    "[用法] provider {} <id> [--base-url <地址>] [--api-key <密钥>]",
                    action
                );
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
                            "[错误] 无此供应商：{}（先 provider add {} <地址> --api-key <密钥>）",
                            id, id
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
                println!("[用法] provider rm <id>");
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
                println!("[用法] provider discover <id>");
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
            println!(
                "[提示] 未知子命令 {}（list | add | key | rm | discover）",
                other
            );
            2
        }
    }
}

/// 目的：模型登记：列清单（标出核心默认）、登记、移除——写操作一律落动作面。
pub(super) fn model_flow(faces: &Faces, args: &Value, json: bool) -> i32 {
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
                println!(
                    "（无模型）用 model add <id> <展示名> <实际模型串> <供应商id> [备注] 添加"
                );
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
                println!("[用法] model add <id> <展示名> <实际模型串> <供应商id> [备注]");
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
                println!("[用法] model rm <id>");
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
            println!("[提示] 未知子命令 {}（list | add | rm）", other);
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
/// 返回：Some(id) = 选定；None = 用户取消（不建会话，调用方保留已输入的文本）。
/// 错误：非交互终端没有旗标时如实拒绝；登记表读不到或为空也拒绝——策略表归后端，CLI 不复制一份。
fn sandbox_choice(faces: &Faces, opts: &shell::Opts) -> Result<Option<String>, String> {
    if let Some(id) = &opts.sandbox {
        return Ok(Some(id.clone()));
    }
    let choices = faces.work.sandbox_choices(opts.workspace.as_deref())?;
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
    term::line(&term::ink(
        theme::Ink::Dim,
        "[提示] 新建会话要选执行环境（没有全局默认；直接回车或 Ctrl+C 取消）",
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
        term::line(&format!(
            "  {}. {}{}（{}；{}）",
            i + 1,
            p.decl.name,
            hint,
            p.decl.id,
            state
        ));
    }
    loop {
        match term::ask("执行环境>") {
            term::Answer::Line(raw) => {
                let raw = raw.trim();
                if raw.is_empty() {
                    return Ok(None);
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

/// 目的：工作台：无沙箱只能不版本控制，--no-version-control 也换成 plain；其余交给后端缺省 versioned。
fn bench_choice(opts: &shell::Opts, sandbox: &str) -> Option<&'static str> {
    let none = sandbox == crate::units::business::sandbox::api::NONE_POLICY;
    (opts.no_version_control || none)
        .then_some(crate::units::business::workbench::api::PLAIN_POLICY)
}
