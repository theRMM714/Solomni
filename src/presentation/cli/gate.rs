//! 目的：交互回合：跟随事件流、投降裁决卡、等安静与动作回显。
//! 管：跟读游标、裁决卡的问与答、动作后的续读。
//! 不管：生成本身（在 `runtime`）、渲染原语（`view`）。
//! 联动：`cli/view.rs`、`cli/flows.rs`、`units/business/runtime`

use super::*;
use crate::presentation::faces::Faces;

/// 目的：**订阅事件台**：把 `from` 之后属于这条会话的批次渲染出来，返回新的游标；命令回包只给头部序号——事实一条不落都在事件台上，CLI 与 Web 前端读的是同一份。
pub(super) fn drain(faces: &Faces, sid: &str, from: u64) -> u64 {
    let (lines, head, _oldest) = faces.events.snapshot(Some(sid), from);
    for l in &lines {
        render(&l.events);
    }
    head
}

/// 目的：一次命令之后的订阅：把游标推到命令产生的新事实之后。
pub(super) fn follow(faces: &Faces, sid: &str, cursor: &mut u64, _acted: CommandResult) {
    *cursor = drain(faces, sid, *cursor);
}

/// 目的：CLI 侧的动作（拥有字符串）：生成要放后台线程，所以不能借用调用栈上的 `&str`。
pub(super) enum CliAction {
    Say(String),
    /// 回答一张裁决卡：卡号 + 选项 id + 附言（与 Web 回答的是同一条命令）。
    Answer {
        card: String,
        option: String,
        note: String,
    },
}

impl CliAction {
    /// 目的：把 CLI 的动作变成一次**动作调用**（与 Web 同一条分发、同一份声明）。
    fn call(&self, sid: &str, out: Output) -> CommandCall {
        match self {
            CliAction::Say(t) => CommandCall {
                id: "send_message".to_string(),
                args: serde_json::json!({ "session_id": sid, "text": t }),
                caller: Caller::User,
                out,
            },
            CliAction::Answer { card, option, note } => CommandCall {
                id: "answer_card".to_string(),
                args: serde_json::json!({
                    "session_id": sid,
                    "card": card,
                    "option": option,
                    "note": note,
                }),
                caller: Caller::User,
                out,
            },
        }
    }
}

/// 目的：队首之后还在等的那几张，一行一张（谁在等、问的什么、前面还排着几条）。
/// 约束：**文本构造与打印分开**——文本可判，打印只是把它写出去。
pub(crate) fn waiting_lines(waiting: &[DecisionWaiter]) -> Vec<String> {
    if waiting.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!(
        "  后面还排着 {} 张（先答上面那张）：",
        waiting.len()
    )];
    for (i, w) in waiting.iter().enumerate() {
        out.push(format!(
            "    {}) {} 在等：{}",
            i + 1,
            w.envelope.name,
            w.title
        ));
    }
    out
}

/// 目的：把还在等的那几张如实打出来（**只有队首能答**）。
pub(super) fn print_waiting(waiting: &[DecisionWaiter]) {
    for line in waiting_lines(waiting) {
        term::say(&line);
    }
}

/// 目的：把一张裁决卡按它的四个字段打出来（信封 / 消息 / 选项）：CLI 不认识业务含义，只认这几格。
pub(super) fn print_card(card: &DecisionCard) {
    if term::tty() {
        print_card_rich(card);
        return;
    }
    term::say(&format!(
        "[裁决] {}（{}）",
        card.message.title, card.envelope.name
    ));
    if !card.message.body.trim().is_empty() {
        term::say(&format!("  {}", card.message.body));
    }
    if !card.message.detail.trim().is_empty() {
        term::say(&format!("  {}", card.message.detail));
    }
    for (i, o) in card.options.iter().enumerate() {
        term::say(&format!("  {}) {}（{}）", i + 1, o.label, o.id));
    }
}

fn print_card_rich(card: &DecisionCard) {
    let cols = term::cols().clamp(40, 96);
    let inner = cols.saturating_sub(4);
    let title = format!("◈ {}（{}）", card.message.title, card.envelope.name);
    let title = width::cut(&title, cols.saturating_sub(3));
    let fill = cols.saturating_sub(width::cols(&title) + 3);
    term::say(&term::ink(
        theme::Ink::Amber,
        &format!("╭─ {} {}", title, "─".repeat(fill)),
    ));
    if !card.message.body.trim().is_empty() {
        card_row(inner, card.message.body.trim(), false);
    }
    if !card.message.detail.trim().is_empty() {
        card_row(inner, card.message.detail.trim(), true);
    }
    term::say(&term::ink(
        theme::Ink::Amber,
        &format!("├{}┤", "─".repeat(cols - 2)),
    ));
    for (i, o) in card.options.iter().enumerate() {
        let lead = format!("{}. {}", i + 1, o.label);
        let id = format!("· {}", o.id);
        let gap = inner.saturating_sub(width::cols(&lead) + width::cols(&id) + 1);
        term::say(&format!(
            "{} {}{}{} {}",
            term::ink(theme::Ink::Amber, "│"),
            term::bold(theme::Ink::Fg2, &lead),
            " ".repeat(gap.max(1)),
            term::ink(theme::Ink::Dim, &id),
            term::ink(theme::Ink::Amber, "│")
        ));
    }
    term::say(&term::ink(
        theme::Ink::Amber,
        &format!("╰{}╯", "─".repeat(cols - 2)),
    ));
}

fn card_row(inner: usize, text: &str, dim: bool) {
    for part in width::wrap(text, inner) {
        let pad = inner.saturating_sub(width::cols(&part));
        let body = if dim {
            term::ink(theme::Ink::Dim, &part)
        } else {
            part
        };
        term::say(&format!(
            "{} {}{} {}",
            term::ink(theme::Ink::Amber, "│"),
            body,
            " ".repeat(pad),
            term::ink(theme::Ink::Amber, "│")
        ));
    }
}

/// 目的：生成态的轮子（10 帧，tick 100ms）；`--no-anim` 与降级时停在静态帧。
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn spin(tick: usize) -> &'static str {
    spin_frames(tick, term::anim())
}

/// 目的：按「是否允许动画」取帧：允许时轮转 10 帧，不允许时固定静态帧（测试与降级共用）。
pub(crate) fn spin_frames(tick: usize, anim: bool) -> &'static str {
    if anim {
        SPINNER[tick % SPINNER.len()]
    } else {
        "⠿"
    }
}

/// 目的：选中的选项 id：先按序号、再按 id 原文认——两者都是那张卡上**用户看得见**的东西。
pub(crate) fn pick_option(card: &DecisionCard, ans: &str) -> Option<String> {
    if let Ok(n) = ans.parse::<usize>()
        && n >= 1
        && n <= card.options.len()
    {
        return Some(card.options[n - 1].id.clone());
    }
    card.options
        .iter()
        .find(|o| o.id == ans)
        .map(|o| o.id.clone())
}

/// 目的：裁决门：**按卡片上的选项作答**（回答回的是选项 id + 附言，不是自由文本）。 不点不继续：空输入 = 先不答（会话仍在等）。
pub(super) fn answer_gates(faces: &Faces, sid: &str, cursor: &mut u64) {
    loop {
        let queue = match faces.turn.open_queue(sid) {
            Ok(Some(q)) => q,
            Ok(None) => return,
            Err(e) => {
                term::say(&format!("[提示] 取裁决卡失败：{}", e));
                return;
            }
        };
        let card = &queue.card;
        print_card(card);
        // 队首之后还在等的那几张：如实列出来（"谁在等、前面还排着几条"），但它们还不能答。
        print_waiting(&queue.waiting);
        let ans = match term::ask("选哪一项（序号 / 选项 id；回车 = 先不答）>") {
            term::Answer::Line(ans) => ans,
            // Ctrl+C = 撤回答：等同空行「先不答」，卡留着、会话照等。
            term::Answer::Interrupt => return,
            // 输入到尽头 = 前端答不了了：按**停止**（= 拒绝）收场，绝不把等待方永远吊在这里。
            term::Answer::Eof => {
                eof_stop(faces, sid);
                return;
            }
        };
        let ans = ans.trim();
        if ans.is_empty() {
            return;
        }
        let Some(option) = pick_option(card, ans) else {
            term::say("  这张卡上没有这一项，请按上面的序号或 id 作答。");
            continue;
        };
        let note = match term::ask("附言（可空；请教那一关必填）>") {
            term::Answer::Line(note) => note,
            // 附言这一步也能 Ctrl+C 撤回答：整次作答作废，卡还在。
            term::Answer::Interrupt => return,
            term::Answer::Eof => String::new(),
        };
        let action = CliAction::Answer {
            card: card.id.clone(),
            option,
            note,
        };
        match act_interactive(faces, sid, action, cursor, Output::Final) {
            Ok(acted) => {
                follow(faces, sid, cursor, acted);
                wait_quiet(faces, sid, cursor);
            }
            Err(e) => {
                term::say(&format!("[错误] {}", e));
                return;
            }
        }
    }
}

/// 目的：回答之后**跟到这一段收尾**再回提示符：回答是直路（先落定、处置脱离调用方跑）， 不跟的话终端会在讨论还在跑的时候就回到提示符——用户既看不到后续，也等不到下一张卡。 判据：这条会话不在跑，且事件台连着几拍没有再长（等的是"脱离调用方那一段"，不是某一次生成）。
pub(super) fn wait_quiet(faces: &Faces, sid: &str, cursor: &mut u64) {
    wait_quiet_with(faces, sid, cursor, std::thread::sleep);
}

/// 目的：`wait_quiet` 的可注入轮询间隔版本——生产传 sleep，测试传计数闭包，避免用例靠真实时间猜拍数。
fn wait_quiet_with(
    faces: &Faces,
    sid: &str,
    cursor: &mut u64,
    mut pause: impl FnMut(std::time::Duration),
) {
    let mut last = u64::MAX;
    let mut quiet = 0u32;
    let started = std::time::Instant::now();
    let mut tick = 0usize;
    loop {
        if crate::presentation::signal::take() {
            term::live_clear();
            stop_work(faces, sid);
            return;
        }
        *cursor = drain(faces, sid, *cursor);
        let head = faces.events.head();
        if !faces.turn.is_running(sid) && head == last {
            quiet += 1;
            if quiet >= 3 {
                term::live_clear();
                return;
            }
        } else {
            quiet = 0;
        }
        last = head;
        if term::tty() {
            tick += 1;
            term::live(&format!(
                "{} 收尾中 · {}s",
                spin(tick),
                started.elapsed().as_secs()
            ));
        }
        pause(std::time::Duration::from_millis(100));
    }
}

/// 目的：用户在干活期间按了 Ctrl+C：**停掉这一轮在跑的东西，但不结束会话**。
/// 参数：`sid` 是这条会话的 id（整棵子树一起停）。
/// 约束：用的是 `interrupt`（撤回答 + 作废等待中的裁决），不是 `stop`——运行态不动，用户还能接着说话。
fn stop_work(faces: &Faces, sid: &str) {
    let undone = faces.runtime.interrupt(sid);
    let what = if undone.is_empty() {
        "本来就没在跑".to_string()
    } else {
        format!("停下了 {}", undone.join("、"))
    };
    term::line(&term::ink(
        theme::Ink::Dim,
        &format!(
            "[提示] 已按 Ctrl+C 停止这一轮：{}；会话仍在（/exit 才退出产品）",
            what
        ),
    ));
}

/// 目的：一次生成放**后台线程**；主线程一边渲染事件、一边就地按卡作答（工具级确认等在工作线程上）。 为什么：回答要在生成进行中读键盘，同步调用会把主线程堵在生成里，读不到输入。
pub(super) fn act_interactive(
    faces: &Faces,
    sid: &str,
    action: CliAction,
    cursor: &mut u64,
    out: Output,
) -> Result<CommandResult, String> {
    act_interactive_with(faces, sid, action, cursor, out, std::thread::sleep)
}

/// 目的：`act_interactive` 的可注入轮询间隔版本——生产传 sleep，测试传让出调度的闭包，避免真实等待。
fn act_interactive_with(
    faces: &Faces,
    sid: &str,
    action: CliAction,
    cursor: &mut u64,
    out: Output,
    mut pause: impl FnMut(std::time::Duration),
) -> Result<CommandResult, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (gen_ops, gen_sid) = (faces.clone(), sid.to_string());
    std::thread::spawn(move || {
        let r = gen_ops.commands.execute(action.call(&gen_sid, out));
        let _ = tx.send(r);
    });
    let started = std::time::Instant::now();
    let mut working: Option<String> = None;
    let mut tick = 0usize;
    loop {
        if crate::presentation::signal::take() {
            term::live_clear();
            stop_work(faces, sid);
            let r = match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(r) => r,
                // 生成线程收尾慢：如实说这一轮是被停下的，不假装它自己结束了。
                Err(_) => Err("已停止这一轮（生成线程还没收尾）".to_string()),
            };
            term::live_clear();
            return r;
        }
        let (lines, head, _oldest) = faces.events.snapshot(Some(sid), *cursor);
        // 这一批里出现了裁决卡就就地作答（工具级确认发生在生成中，不能等这一次生成收尾）。
        let mut carded = false;
        for l in &lines {
            for ev in &l.events {
                if let SessionEvent::Working { agent } = ev {
                    working = agent.clone();
                }
            }
            render(&l.events);
            carded |= l
                .events
                .iter()
                .any(|e| matches!(e, SessionEvent::DecisionCard { .. }));
        }
        *cursor = head;
        if carded {
            term::live_clear();
            answer_gates(faces, sid, cursor);
        }
        match rx.try_recv() {
            Ok(r) => {
                term::live_clear();
                return r;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if term::tty() {
                    tick += 1;
                    let who = working.clone().unwrap_or_else(|| "生成中".to_string());
                    term::live(&format!(
                        "{} {} · {}s · Ctrl+C 停止这一轮",
                        spin(tick),
                        who,
                        started.elapsed().as_secs()
                    ));
                }
                pause(std::time::Duration::from_millis(50))
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                term::live_clear();
                return Err("生成线程异常结束".to_string());
            }
        }
    }
}

/// 目的：登记处为空时的引导文案（**CLI 的说法**：它不再直接点模块）。
pub(crate) const NO_AGENTS: &str = "登记处还没有 agent：请先到 Web 界面「设置 → agent 管理」建一个";

/// 目的：把用户输入的名字串切成名字列表（逗号 / 中文逗号 / 空白分隔）。 这是**传输侧**的解析（argv 怎么分隔是 CLI 的事），不是业务规则。
#[cfg(test)]
pub(crate) fn split_names(arg: &str) -> Vec<String> {
    arg.split(|c: char| c == ',' || c == '，' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

/// 目的：点名：按名字取登记处存档 → 用例输入；空登记处给引导（文案见 `NO_AGENTS`）。
pub(crate) fn pick_agents(faces: &Faces, names: &[String]) -> Result<Vec<AgentMeta>, String> {
    if faces.registry.agents()?.is_empty() {
        return Err(NO_AGENTS.to_string());
    }
    let views = faces.registry.pick_agents(names)?;
    Ok(views
        .iter()
        .map(crate::units::pure::registry_model::api::agent_meta)
        .collect())
}

/// 目的：虚拟机档的虚拟根怎么选——本机只有一个装齐的就自动用它；多个（或一个都没装齐）返回 None，由调用方如实说明。
pub(super) fn pick_guest(
    guests: &[crate::units::business::provision::api::GuestBase],
) -> Option<String> {
    let ready: Vec<&crate::units::business::provision::api::GuestBase> =
        guests.iter().filter(|g| g.ready).collect();
    match ready.as_slice() {
        [one] => Some(one.guest.clone()),
        many if many.len() > 1 => {
            let names: Vec<&str> = many.iter().map(|g| g.guest.as_str()).collect();
            term::say(&format!(
                "[提示] 本机有多个虚拟根可选（{}）：这里先用第一个",
                names.join("、")
            ));
            Some(names[0].to_string())
        }
        _ => None,
    }
}

/// 目的：一次建会话要交给动作表的决定（CLI 的交互结果 → `session_create` 的参数）。
/// 约束：`name` 只在用户点名时给（缺省名归后端）；`agent` 与 `agents` 二选一；
///   `workspace`（加入已有工作区的 id）与 `root`（新建工作区的外部根）互斥：复用给 id，新建给 root；
///   两者都 None = 新建/复用产品内默认工作区。
pub(crate) struct SessionAsk<'a> {
    pub(crate) name: Option<&'a str>,
    /// 目的：按名字选一个已存/内置 agent；None = 用内联 agents。
    pub(crate) agent: Option<&'a str>,
    pub(crate) agents: &'a [AgentMeta],
    pub(crate) task: Option<&'a str>,
    pub(crate) sandbox: String,
    /// 目的：复用已有工作区时给它的 id（不再给 root）。
    pub(crate) workspace: Option<&'a str>,
    /// 目的：新建工作区的外部根（None = 产品内默认工作区）；与 workspace 互斥。
    pub(crate) root: Option<&'a std::path::Path>,
    /// 目的：本会话是否使用独立工作树。
    pub(crate) worktree: bool,
}

/// 目的：建会话走**动作表**——与 Web / agent 同一份声明、同一处授权，CLI 只把用户的选择变成参数。
pub(crate) fn create_session_action(faces: &Faces, ask: SessionAsk<'_>) -> Result<String, String> {
    if let Some(agent) = ask.agent {
        let _ = pick_agents(faces, &[agent.to_string()])?;
    }
    let SessionAsk {
        name,
        agent,
        agents,
        task,
        sandbox,
        workspace,
        root,
        worktree,
    } = ask;
    let agents: Vec<serde_json::Value> = agents
        .iter()
        .map(|a| {
            serde_json::json!({
                "name": a.name,
                "transient": a.transient,
                "modules": a.modules,
                "model": a.model,
                "chara": a.chara,
            })
        })
        .collect();
    // 执行环境按声明对象给（策略 id + 参数 + 定版）：CLI 不拼平铺字段，与 Web / 代理走同一个形状。
    let mut decl = crate::units::business::sandbox::api::SandboxDecl::of(&sandbox);
    // 无沙箱要一行人话确认：命令行上 --no-sandbox / --sandbox none 本身就是这个确认。
    let none = sandbox == crate::units::business::sandbox::api::NONE_POLICY;
    if none {
        decl.acknowledge = true;
    }
    // guest 侧要选一个虚拟根（人默认是设置里的执行环境）：本机只有一个就自动用它，
    // 多个就如实说清有哪些（CLI 不代人挑），一个都没装就交给后端给"怎么补"。
    if sandbox == crate::units::business::sandbox::api::VM_POLICY {
        // 读不到清单（比如补齐面没接入）时不给 guest：交给后端按同一份清单如实拒绝。
        if let Ok(t) = faces.session_ops.sandbox_choices(root, Some(worktree)) {
            match pick_guest(&t.guests) {
                Some(g) => decl.params = serde_json::json!({ "guest": g }),
                None => {
                    return Err(
                        "虚拟机档要选一个虚拟根：跑 solomni --provision --ensure --yes 装好之后会列出可选的那些"
                            .to_string(),
                    )
                }
            }
        }
    }
    let mut args = serde_json::json!({
        "sandbox": decl,
    });
    if let Some(a) = agent {
        args["agent"] = serde_json::json!(a);
    } else {
        args["agents"] = serde_json::json!(agents);
    }
    // 没点名就不带 name：缺省名归后端（同一处派生，Web / 代理建子会话也走它）。
    if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
        args["name"] = serde_json::json!(n);
    }
    if let Some(t) = task {
        args["task"] = serde_json::json!(t);
    }
    // 是否独立工作树是会话属性：复用或新建工作区都随本次会话带上。
    args["worktree"] = serde_json::json!(worktree);
    // 复用已有工作区：只给 id，共享区都由工作区定（后端 resolve_place 认 workspace）。
    // 新建工作区：给外部根（没有就落产品内默认工作区）；绑定与校验都在后端。
    if let Some(id) = workspace {
        args["workspace"] = serde_json::json!(id);
    } else {
        if let Some(r) = root {
            args["root"] = serde_json::json!(r.to_string_lossy());
            // 用户在信任门里已经点头：把这次信任随动作交给后端（后端对绑外部根要求 confirm）。
            args["confirm"] = serde_json::json!(true);
        }
    }
    match faces.commands.execute(CommandCall {
        id: "session_create".to_string(),
        args,
        caller: Caller::User,
        out: Output::Final,
    })? {
        CommandResult::Done(v) => v
            .get("sid")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "建会话回包缺 sid".to_string()),
        _ => Err("建会话该给结构化结果".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::api::types::Ask;
    use crate::units::business::transcript::api::{DecisionCard, card_of, waiter_of};

    /// 目的：用生产那一条派生造卡（三段话与选项原样来自发起方，卡号由队列发）。
    fn card(title: &str, body: &str, detail: &str, options: &[(&str, &str)]) -> DecisionCard {
        let ask = Ask {
            role: "tools".to_string(),
            name: "甲".to_string(),
            title: title.to_string(),
            body: body.to_string(),
            detail: detail.to_string(),
            options: options
                .iter()
                .map(|(id, label)| (id.to_string(), label.to_string()))
                .collect(),
            kind: "ask".to_string(),
            payload: serde_json::json!({}),
            notes: Vec::new(),
        };
        card_of(&ask, "card-1")
    }

    fn test_ask(name: &str, title: &str) -> Ask {
        Ask {
            role: "tools".to_string(),
            name: name.to_string(),
            title: title.to_string(),
            body: String::new(),
            detail: String::new(),
            options: vec![
                ("allow".to_string(), "允许".to_string()),
                ("deny".to_string(), "拒绝".to_string()),
            ],
            kind: "policy".to_string(),
            payload: serde_json::json!({}),
            notes: Vec::new(),
        }
    }

    /// 目的：非 TTY 逐行原样：标题 / 正文 / 详情 / 选项各一行，空段不占行。
    #[test]
    fn card_without_tty_prints_four_plain_sections() {
        term::test_ui(false, 80, 24, false, false, theme::Level::None);
        let (_, lines) = term::capture(|| {
            print_card(&card(
                "是否继续？",
                "正文一行",
                "详情一行",
                &[("begin", "开始"), ("stop", "停止")],
            ));
            print_card(&card("只有标题", "  ", "", &[]));
        });
        term::reset_ui();
        assert_eq!(
            lines,
            vec![
                "[裁决] 是否继续？（甲）",
                "  正文一行",
                "  详情一行",
                "  1) 开始（begin）",
                "  2) 停止（stop）",
                "[裁决] 只有标题（甲）",
            ]
        );
    }

    /// 目的：TTY 富渲染：画框 / 正文折行 / 选项行齐全，超长标题补省略号、超长选项 id 不截。
    #[test]
    fn card_with_tty_draws_frame_and_wraps() {
        term::test_ui(true, 80, 24, false, true, theme::Level::True);
        let long_title = "很长".repeat(60);
        let long_body = "正文".repeat(50);
        let long_id = "x".repeat(70);
        let (_, lines) = term::capture(|| {
            print_card(&card(
                &long_title,
                &long_body,
                "详情",
                &[("begin", "开始"), (long_id.as_str(), "停止")],
            ))
        });
        term::reset_ui();
        assert!(
            lines[0].contains("╭─") && lines[0].contains('…'),
            "标题行：{:?}",
            lines[0]
        );
        assert_eq!(
            lines.iter().filter(|l| l.contains('├')).count(),
            1,
            "一条分隔线"
        );
        assert!(lines.last().expect("底线").contains('╰'), "要有底线");
        let body: Vec<&String> = lines.iter().filter(|l| l.contains("正文")).collect();
        assert!(body.len() > 1, "正文要折行：{:?}", lines);
        assert!(body.iter().all(|l| l.contains('│')), "折行仍带边框");
        assert!(lines.iter().any(|l| l.contains("1. 开始")), "选项行");
        assert!(
            lines.iter().any(|l| l.contains(&format!("· {long_id}"))),
            "超长选项 id 原样"
        );
    }

    /// 目的：列宽按 40..96 夹住：窄终端不下探、宽终端不铺满，正文行补到同一列宽。
    #[test]
    fn card_with_tty_clamps_columns() {
        for (given, want) in [(10usize, 40usize), (200, 96)] {
            term::test_ui(true, given, 24, false, false, theme::Level::None);
            let long_id = "y".repeat(80);
            let (_, lines) = term::capture(|| {
                print_card(&card(
                    "标题",
                    &"正文".repeat(40),
                    "",
                    &[(long_id.as_str(), "是")],
                ))
            });
            term::reset_ui();
            let sep = lines.iter().find(|l| l.contains('├')).expect("要有分隔线");
            assert_eq!(width::cols(sep), want, "分隔线按夹住的列宽：{:?}", sep);
            let bottom = lines.last().expect("底线");
            assert_eq!(width::cols(bottom), want, "底线同宽：{:?}", bottom);
            let body = lines.iter().find(|l| l.contains("正文")).expect("正文");
            assert_eq!(width::cols(body), want, "正文行补到列宽：{:?}", body);
            assert!(
                lines.iter().any(|l| l.contains(&long_id)),
                "超长选项 id 照样打出来"
            );
        }
    }

    /// 目的：排队的那几张逐行打印（先一条头，再一张一行）。
    #[test]
    fn print_waiting_prints_one_line_per_waiter() {
        term::test_ui(false, 80, 24, false, false, theme::Level::None);
        let waiting = vec![
            waiter_of(&test_ask("甲", "选哪个？"), "d2"),
            waiter_of(&test_ask("核心", "要不要开工？"), "d3"),
        ];
        let (_, lines) = term::capture(|| print_waiting(&waiting));
        term::reset_ui();
        assert_eq!(lines, waiting_lines(&waiting));
        assert!(lines[0].contains("排着 2 张"), "先一条头：{:?}", lines);
        assert_eq!(lines.len(), 3, "头 + 每张一行");
    }

    /// 目的：没有生成在跑时，事件台连着三拍不再长就自己返回（tty 下顺带刷收尾活状态行）。
    #[test]
    fn wait_quiet_returns_after_three_quiet_ticks() {
        let (_handle, faces) = crate::tests::ops_with(vec![], vec![]);
        term::test_ui(true, 80, 24, false, false, theme::Level::None);
        let mut cursor = 0;
        let mut pauses = 0usize;
        wait_quiet_with(&faces, "没有这个会话", &mut cursor, |_| pauses += 1);
        term::reset_ui();
        assert_eq!(pauses, 3, "首拍对齐 head 后，连续三拍静默各等一拍再返回");
        assert_eq!(cursor, faces.events.head(), "游标推到头部");
    }

    /// 目的：动作在工作线程上跑，回包（这里是最快的错）原样交回调用方；tty 下主线程刷活状态行。
    #[test]
    fn act_interactive_returns_worker_result() {
        let (_handle, faces) = crate::tests::ops_with(vec![], vec![]);
        term::test_ui(true, 80, 24, false, false, theme::Level::None);
        let mut cursor = 0;
        let r = act_interactive_with(
            &faces,
            "没有这个会话",
            CliAction::Say("你好".to_string()),
            &mut cursor,
            Output::Final,
            |_| std::thread::yield_now(),
        );
        term::reset_ui();
        assert!(r.is_err(), "未知会话要如实报错：{:?}", r);
    }

    /// 目的：裁决卡上按 Ctrl+C = 撤回答（等同空行「先不答」）：卡还挂着、会话照等；只有真 EOF 才按停止收场。
    #[test]
    fn interrupt_skips_a_card_while_eof_stops_it() {
        use crate::tests::doubles::{module_of, work};
        use crate::units::business::turn_state::api::SlotWake;

        let (handle, faces) = crate::tests::ops_with(vec![module_of("a")], Vec::new());
        let sid = "cli-ctrl-c-1";
        faces
            .session_ops
            .create_work(work(sid, "single", &["a"]))
            .expect("建会话");
        let door = {
            let s = sid.to_string();
            handle
                .call(move |core| Ok(core.turn.desk_of(&s)))
                .expect("取裁决队")
        };
        let (card_tx, card_rx) = std::sync::mpsc::channel();
        let waiter = {
            let door = std::sync::Arc::clone(&door);
            let ask = test_ask("甲", "要不要开工？");
            std::thread::spawn(move || {
                door.wait(&ask, &mut |_ev| {
                    let _ = card_tx.send(());
                })
            })
        };
        card_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("裁决卡要先外送到队里");
        assert!(!door.is_empty(), "卡片要先进队");
        term::test_ui(false, 80, 24, false, false, theme::Level::None);
        let mut cursor = 0;
        // 第一下 Ctrl+C：撤回答——卡还在，等待方还在等。
        term::feed_answers(vec![term::Answer::Interrupt]);
        let (_, lines) = term::capture(|| answer_gates(&faces, sid, &mut cursor));
        assert!(
            !lines.iter().any(|l| l.contains("输入已到尽头")),
            "Ctrl+C 不是停止：{lines:?}"
        );
        assert!(!door.is_empty(), "卡不被消费，仍在等");
        assert!(!waiter.is_finished(), "等待方没被解开，会话照等");
        // 真 EOF：按停止（拒绝）收场。
        term::feed_answers(vec![term::Answer::Eof]);
        let _ = term::capture(|| answer_gates(&faces, sid, &mut cursor));
        assert_eq!(
            waiter.join().expect("等待线程"),
            SlotWake::Stopped,
            "EOF = 停止（拒绝）"
        );
        assert!(door.is_empty(), "停止后卡被作废");
        term::reset_ui();
    }

    /// 目的：取不到裁决队（会话不存在）时如实提示后返回——这一步不碰输入。
    #[test]
    fn answer_gates_reports_unopenable_queue() {
        let (_handle, faces) = crate::tests::ops_with(vec![], vec![]);
        term::test_ui(false, 80, 24, false, false, theme::Level::None);
        let mut cursor = 0;
        let (_, lines) = term::capture(|| answer_gates(&faces, "没有这个会话", &mut cursor));
        term::reset_ui();
        assert_eq!(lines.len(), 1, "{:?}", lines);
        assert!(
            lines[0].contains("取裁决卡失败") && lines[0].contains("没有这个会话"),
            "{:?}",
            lines
        );
    }

    /// 目的：本机有多个装齐的虚拟根时先取第一个并如实说明；只一个就自动用，一个都没就绪交调用方说明。
    #[test]
    fn pick_guest_names_the_options_and_takes_the_first() {
        let guest = |name: &str, ready: bool| crate::units::business::provision::api::GuestBase {
            guest: name.to_string(),
            label: name.to_string(),
            os: "linux".to_string(),
            arch: "x86_64".to_string(),
            runtimes: Vec::new(),
            ready,
            missing: Vec::new(),
            install: String::new(),
        };
        term::test_ui(false, 80, 24, false, false, theme::Level::None);
        let (picked, lines) = term::capture(|| {
            pick_guest(&[guest("甲", true), guest("乙", false), guest("丙", true)])
        });
        assert_eq!(picked.as_deref(), Some("甲"), "先用第一个");
        assert!(lines[0].contains("甲、丙"), "要列出可选的那些");
        assert_eq!(pick_guest(&[guest("甲", true)]).as_deref(), Some("甲"));
        assert_eq!(pick_guest(&[guest("甲", false)]), None, "一个都没就绪");
        term::reset_ui();
    }
}
