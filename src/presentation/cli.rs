//! 目的：终端转录中心：解析命令 → 用入站面 → 渲染事件流。
//! 管：命令分发、启动页事实、退出或转入 Web 的去向。
//! 不管：业务决策与状态（都在各单元内部）；终端 I/O 与配色（`cli/term.rs`、`cli/theme.rs`）。
//! 联动：入站面来自 `src/units/*/api.rs`；事件词汇与 `src/presentation/web/` 并列共用；模块声明见 `src/presentation.rs`。

use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult};
use crate::units::business::system::api::System;
use crate::units::business::tools::api::Op;
use crate::units::business::transcript::api::{DecisionCard, DecisionWaiter, SessionEvent};
use crate::units::business::turn::turn::api::Output;
use crate::units::pure::registry_model::api::AgentMeta;
use crate::units::pure::registry_model::api::ModelView;
use crate::units::pure::registry_model::api::ProviderView;

/// 目的：命令的人读输出：交互 TUI 进转录区（否则会被下一帧擦掉），非交互保持 stdout。
pub(crate) fn write_out(args: std::fmt::Arguments<'_>, newline: bool) {
    let text = args.to_string();
    if term::tty() {
        for line in text.lines() {
            term::line(line);
        }
        if text.is_empty() && newline {
            term::line("");
        }
        return;
    }
    if newline {
        println!("{}", text);
    } else {
        print!("{}", text);
    }
}

/// 目的：错误与提示：交互 TUI 进转录区，非交互仍走 stderr（脚本与管道口径不变）。
pub(crate) fn write_err(args: std::fmt::Arguments<'_>) {
    let text = args.to_string();
    if term::tty() {
        for line in text.lines() {
            term::line(line);
        }
        return;
    }
    eprintln!("{}", text);
}

/// 目的：终端诊断行——交互转录区可见，非交互写 stderr（stdout 只留命令结果）。
pub(crate) fn write_diagnostic_line(text: &str) {
    if term::screen_active() {
        for line in text.lines() {
            term::line(line);
        }
    } else {
        eprintln!("{}", text);
    }
}

macro_rules! outln {
    ($($arg:tt)*) => {
        $crate::presentation::cli::write_out(format_args!($($arg)*), true)
    };
}
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::presentation::cli::write_out(format_args!($($arg)*), false)
    };
}
macro_rules! errln {
    ($($arg:tt)*) => {
        $crate::presentation::cli::write_err(format_args!($($arg)*))
    };
}

/// 目的：输入框下方命令列表的一行：补全用的写法（含前导 `/`）与一句说明。
/// 约束：行类型放在这一层——`catalog` 只投影命令表，`term` 只管画，两边都不认识对方。
pub(crate) struct MenuRow {
    pub name: String,
    pub brief: String,
}

/// 目的：启动目录当外部工作区的结论：能当就记规范化后的根，不能当就记一句原因。
/// 约束：组合根在启动时算一次（`startup_workspace`），主循环与一次性命令共用；会话建好后不再变。
///   两个字段都空 = 明确不绑（`--no-workspace`），会话用产品内 work/，不必再解释。
#[derive(Debug, Clone, Default)]
pub(crate) struct Startup {
    pub(crate) workspace: Option<std::path::PathBuf>,
    pub(crate) skip: Option<String>,
}

/// 目的：把启动目录收成外部工作区——默认「在哪个目录启动就把哪个目录当工作区」。
/// 返回：可用的根，或一句为什么用不了（呈现层在建会话时原样说明，会话回退到产品内 work/）。
/// 约束：判定在后端（`SessionOps::ambient_workspace`，与建会话同一把尺子），呈现层不自己判路径；
///   `off`（`--no-workspace`）时连试探都不做；路径不是 UTF-8 时不绑（会话参数是 JSON 字符串）。
pub(crate) fn startup_workspace(faces: &Faces, off: bool) -> Startup {
    if off {
        return Startup::default();
    }
    let cwd = match std::env::current_dir() {
        Ok(p) => p,
        Err(e) => {
            return Startup {
                workspace: None,
                skip: Some(format!("取不到启动目录（{}）", e)),
            };
        }
    };
    // 只判启动目录能不能当外部工作区（宿主路径政策），与执行环境档位无关：
    // 档位兼容性（本机围栏能不能拥有外部目录）留到建会话 / 选执行环境时判。
    match faces.session_ops.ambient_workspace(&cwd) {
        Ok(root) if root.to_str().is_some() => Startup {
            workspace: Some(root),
            skip: None,
        },
        Ok(_) => Startup {
            workspace: None,
            skip: Some("启动目录不是 UTF-8 路径，写不进会话参数".to_string()),
        },
        Err(why) => Startup {
            workspace: None,
            skip: Some(why),
        },
    }
}

/// 目的：启动相先把终端立起来：能力判定、启动页与 Ctrl+C 处理器都在主循环之前就位。
/// 返回：这次是不是交互终端（非交互时启动相事实仍走 stderr，stdout 留给命令结果）。
/// 约束：主循环看到终端已初始化就不再重复 init——一个进程只有一份终端能力事实。
pub fn start_ui(plain: bool, anim: bool) -> bool {
    let interactive = term::init(plain, anim);
    if interactive && let Err(e) = crate::presentation::signal::install() {
        term::line(&term::ink(
            theme::Ink::Dim,
            &format!(
                "[提示] 装不上 Ctrl+C 处理器（{}）：Ctrl+C 会直接结束进程",
                e
            ),
        ));
    }
    interactive
}

/// 目的：启动相的一行事实：交互终端写进转录区，非交互写 stderr（stdout 只留给命令结果）。
pub struct Boot {
    interactive: bool,
    /// 目的：一次性命令（命令行点名了命令）不打印启动期事实行：它们会被当成命令回执的噪音（`Log` 的警告/错误仍按终端阈值输出）。
    quiet: bool,
}

impl Boot {
    /// 目的：按终端能力造一个启动相出口。
    /// 参数：`interactive` 来自 [`start_ui`] 的返回值；`quiet` 为真时不打印启动期事实行（一次性命令）。
    pub fn new(interactive: bool, quiet: bool) -> Boot {
        Boot { interactive, quiet }
    }

    /// 目的：打一行启动事实。
    /// 参数：`text` 是已经拼好的一行（含前缀），这里不再加工。
    pub fn line(&self, text: &str) {
        if self.interactive {
            term::line(text);
        } else if !self.quiet {
            eprintln!("{}", text);
        }
    }
}

/// 目的：启动相的一次提问：先把整段问题打进转录区，再用固定输入框收一行回答。
/// 返回：读到的一行（`None` = EOF / 用户中断）——y/n 与换字母两种启动问答共用这一处。
pub fn boot_prompt(text: &str) -> Option<String> {
    if !text.is_empty() {
        term::line(text.trim_end());
    }
    match term::ask_command("> ") {
        term::Answer::Line(line) => Some(line),
        term::Answer::Eof | term::Answer::Interrupt => None,
    }
}

/// 目的：离开转录中心时的去向：退出，或转入 Web 转录中心（端口）。
pub enum CliExit {
    Exit,
    Web(u16),
}

/// 目的：转录中心主循环：交互模式用固定输入框，非交互模式保持逐行输入（输出不变）。
/// 参数：`web_default_port` 是会话内 `web` 命令不带端口时的默认值；`plain` 为真则强制纯文本；`anim` 为假则生成态不轮流刷帧；
///   `startup` 是启动目录当外部工作区的结论（组合根算一次，这里只用不判）；`system` 是启动相命令的执行面
///   （与命令行共用同一份系统维护单元，见 `run_boot`）。
#[allow(clippy::too_many_arguments)]
pub fn run(
    faces: Faces,
    web_default_port: u16,
    plain: bool,
    anim: bool,
    startup: Startup,
    no_version_control: bool,
    sandbox: Option<String>,
    system: &(dyn System + 'static),
    handlers: &'static handlers::CoreRegistry,
) -> CliExit {
    // 启动相可能已经把终端立起来了：一个进程只有一份能力事实，主循环不再重复 init。
    let fresh = !term::started();
    let (interactive, resumed) = if fresh {
        (term::init(plain, anim), false)
    } else {
        let tty = term::tty();
        // 从 Web 回到 CLI：把备用屏与上一轮转录接回来，输入框才不会"消失"。
        let resumed = tty && term::resume();
        (tty, resumed)
    };
    // 干活时没人读键盘，Ctrl+C 得由进程级处理器接住：第一次停这一轮，没人取走再按一次才放行默认终止。
    if interactive
        && fresh
        && let Err(e) = crate::presentation::signal::install()
    {
        term::line(&term::ink(
            theme::Ink::Dim,
            &format!(
                "[提示] 装不上 Ctrl+C 处理器（{}）：Ctrl+C 会直接结束进程",
                e
            ),
        ));
    }
    term::set_completer(catalog::complete);
    term::set_menu(catalog::menu);
    if interactive && !resumed {
        term::banner(&startup_tagline(), &startup_facts(&faces));
    } else if !interactive {
        println!("Solomni 核心编排者（转录中心）");
    }
    if !interactive {
        print_roster(&faces);
    }
    if interactive && !resumed {
        term::line(&term::ink(
            theme::Ink::Dim,
            "输入 /help 看命令手册与旗语规范 · /web 转 Web 界面 · /exit 退出",
        ));
    } else if resumed {
        term::line(&term::ink(theme::Ink::Dim, "已回到转录中心（Web 已停止）"));
    }
    term::status(&startup_status(&faces));

    // 这一趟的呈现选项与工作区结论都是启动时定下的，整轮共用一份。
    let opts = shell::Opts {
        json: false,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: web_default_port,
        workspace: startup.workspace,
        workspace_skip: startup.skip,
        no_version_control,
        sandbox,
    };
    loop {
        if !interactive {
            print_menu(&faces);
        }
        let label = if interactive { "转录中心" } else { ">" };
        // Ctrl+C 与 EOF 都离开主循环：交互模式下两者都是「不在键盘前 / 不想再敲」。
        let line = match term::ask_command(label) {
            term::Answer::Line(line) => line,
            term::Answer::Interrupt | term::Answer::Eof => break,
        };
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        // 前缀即类型：/ 开头是命令（与命令行同一处判定），其余都是消息（顶层没有会话就开一条核心代理）。
        // // 转义成字面的一个斜杠（消息本身以斜杠开头时才用得上）。
        let outcome = if let Some(literal) = line.strip_prefix("//") {
            proxy_flow(&faces, system, Some(literal.to_string()), &opts, handlers)
        } else if let Some(command) = line.strip_prefix('/') {
            let command = command.trim();
            if command.is_empty() {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] / 后面写命令（/help 看全部命令）",
                ));
                continue;
            }
            shell::run_line(&faces, system, command, &opts, handlers)
        } else {
            // 顶层没有会话：纯文本直接开一条核心代理会话，这句话就是第一句。
            proxy_flow(&faces, system, Some(line.clone()), &opts, handlers)
        };
        match outcome {
            shell::Outcome::Done(_) => continue,
            shell::Outcome::Web(port) => {
                term::restore();
                return CliExit::Web(port);
            }
            shell::Outcome::Exit => break,
        }
    }
    term::line("再见。");
    CliExit::Exit
}

/// 目的：转录中心里跑一条启动相命令（`--doctor` / `--gc` / `--provision` …）：与命令行同一条执行路径。
/// 参数：`op` 是命令表里那一条（决定收哪些旗语），`tail` 是命令名之后已经切好的词（交给共享解析器）。
/// 返回：这条命令的退出码——转录中心不因它退出。
/// 约束：转录中心里 `--json` 没有意义（终端要人读），`--root` 只能在启动时给（这个进程的根已定）。
pub(crate) fn run_boot(
    faces: &Faces,
    system: &(dyn System + 'static),
    op: &Op,
    tail: &[&str],
) -> i32 {
    let mut operands: Vec<String> = Vec::new();
    for word in tail {
        let name = word.split_once('=').map_or(*word, |(n, _)| n);
        match name {
            "--json" => {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] 转录中心里 --json 没有意义（那是给脚本的回执），这次忽略",
                ));
                continue;
            }
            "--root" => {
                term::line(&term::ink(
                    theme::Ink::Dim,
                    "[提示] --root 只能在启动时给（这个进程的根目录已经定了）",
                ));
                return 2;
            }
            _ => operands.push((*word).to_string()),
        }
    }
    let writes = !sessions_running(faces);
    let mut ask = TerminalAsk;
    let code = boot::run_asked(op, &operands, system, false, &mut ask, writes);
    if code != 0 {
        term::line(&term::ink(
            theme::Ink::Dim,
            &format!("[退出码 {}] {}", code, exit_hint(code)),
        ));
    }
    code
}

/// 目的：退出码的一句话解释（转录中心里没有人会去看退出码表）。
fn exit_hint(code: i32) -> &'static str {
    match code {
        2 => "用法不对或还差一次确认（/help <命令> 看写法）",
        _ => "执行失败（上面是原因）",
    }
}

/// 目的：转录中心里的确认：以提示符就地问，只有明确的 yes 才算点头（读不到输入算没点头）。
struct TerminalAsk;

impl boot::Ask for TerminalAsk {
    fn anyone(&self) -> bool {
        true
    }

    fn confirm(&mut self, question: &str) -> bool {
        match term::ask(question) {
            term::Answer::Line(line) => matches!(
                line.trim().to_ascii_lowercase().as_str(),
                "y" | "yes" | "是"
            ),
            // Ctrl+C / 输入到尽头都算没点头。
            term::Answer::Eof | term::Answer::Interrupt => false,
        }
    }
}

/// 目的：有没有会话此刻在生成：写操作（回收 / 还原 / 补齐）在有会话在跑时只给预览。
/// 约束：读不到会话清单按「没在跑」处理——宁可多跑一次确认问话，也不让维护命令卡在只读上。
fn sessions_running(faces: &Faces) -> bool {
    faces
        .session_ops
        .session_views(&[])
        .map(|views| views.iter().any(|v| v.running))
        .unwrap_or(false)
}

pub(crate) mod argv;
pub(crate) mod boot;
pub(crate) mod catalog;
mod commands;
mod flows;
mod gate;
pub(crate) mod handlers;
mod module_run;
pub(crate) mod shell;
pub(crate) mod standalone;
mod term;
mod theme;
mod tooling;
mod view;

/// 目的：呈现层内部只许取根：`shell` 经这里进工具门，不直接引用兄弟模块。
pub(crate) fn tooling_cmd(faces: &Faces, tail: &[&str], json: bool, help: bool) -> shell::Outcome {
    tooling::cmd(faces, tail, json, help)
}
mod width;

use commands::*;
use flows::*;
use gate::*;
use view::*;

/// 目的：两个词的编辑距离（只用于旗语与名字的建议，长度都短）。
///   共用方：旗语建议（`src/presentation/cli/argv.rs`）与名字建议（`src/presentation/cli/catalog.rs`）。
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

// 测试直接点名的助手：只在测试构建里外露，源码内部按子模块取。
#[cfg(test)]
pub(crate) use crate::units::business::terminal::api::clear_history;
#[cfg(test)]
pub(crate) use crate::units::business::terminal::api::{Editor, Key, Step};
#[cfg(test)]
pub(crate) use flows::eof_stop;
#[cfg(test)]
pub(crate) use gate::{
    NO_AGENTS, SessionAsk, create_session_action, pick_agents, pick_option, spin_frames,
    split_names, waiting_lines,
};
#[cfg(test)]
pub(crate) use width::{cols, cut, wrap};

/// 目的：`solomni filetools …` 的根前轻量 CLI：按 filetools 单元的 commands 声明解析并调其 api，不取根、不装配核心。
use crate::units::business::filetools::api;
use crate::units::business::tools::api::{arg_fault_text, parse_op};

/// 目的：若 raw args 是 `filetools` 一级词，按其 commands 声明解析并执行；否则返回 None。
pub(crate) fn filetools_cli_dispatch(raw: &[String]) -> Option<i32> {
    let mut at = 0usize;
    while at + 1 < raw.len() && raw[at] == "--root" {
        at += 2;
    }
    if raw.get(at).map(String::as_str) != Some("filetools") {
        return None;
    }
    let words: Vec<&str> = raw[at..].iter().map(String::as_str).collect();
    let cut = match shell::split_words(&words, false, false, false, false) {
        Ok(cut) => cut,
        Err(word) => {
            eprintln!("[用法] 没有旗语 {}（短旗只认 -h / -v）", word);
            return Some(2);
        }
    };
    let rest = cut.rest.as_slice();
    if cut.version {
        eprintln!("[提示] filetools 没有自己的版本；版本只有产品层 --version");
        return Some(2);
    }
    if cut.help {
        match catalog::help_for_words(rest, false) {
            Ok(text) => print!("{}", text),
            Err(message) => eprintln!("[提示] {}", message),
        }
        return Some(0);
    }
    let Some((op, used)) = catalog::resolve(rest) else {
        eprintln!(
            "[提示] 未知 filetools 命令：solomni {}（solomni filetools --help 看全部）",
            rest.join(" ")
        );
        return Some(2);
    };
    if cut.schema {
        let doc = catalog::schema_op(op);
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        return Some(0);
    }
    let tail = &rest[used..];
    let args = match parse_op(op, tail) {
        Ok(args) => args,
        Err(fault) => {
            eprintln!("[用法] {}", arg_fault_text(&op.id, &op.schema, &fault));
            return Some(2);
        }
    };
    let reply = api::run(&op.id, &args, cut.json);
    print!("{}", reply.text);
    Some(reply.code)
}

/// 目的：独立 work CLI 的根前轻量入口：`solomni work …` 按 versions 的 `work_cli_*` 声明解析并执行（不取根、不装配 core）。
pub(crate) fn work_cli_dispatch(raw: &[String]) -> Option<i32> {
    let mut at = 0usize;
    while at + 1 < raw.len() && raw[at] == "--root" {
        at += 2;
    }
    if raw.get(at).map(String::as_str) != Some("work") {
        return None;
    }
    // 旧 work CLI 的 `-m` 是 `--message` 的简称；在统一词法之前归并成规范旗语。
    let mut owned: Vec<String> = raw[at..].iter().cloned().collect();
    for word in &mut owned {
        if word == "-m" {
            *word = "--message".to_string();
        }
    }
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    let cut = match shell::split_words(&refs, false, false, false, false) {
        Ok(cut) => cut,
        Err(word) => {
            eprintln!("[用法] 没有旗语 {}（短旗只认 -h / -v）", word);
            return Some(2);
        }
    };
    let mut rest: Vec<String> = cut.rest.iter().map(|s| s.to_string()).collect();
    // `--home` 对每条 work 命令都适用，统一摘出来；位置在子命令前后都认。
    let mut home_args: Vec<String> = Vec::new();
    let mut i = 1usize;
    while i < rest.len() {
        if rest[i] == "--home" {
            if i + 1 >= rest.len() {
                eprintln!("[用法] --home 缺值");
                return Some(2);
            }
            home_args.push(rest.remove(i));
            home_args.push(rest.remove(i));
        } else if rest[i].starts_with("--home=") {
            home_args.push(rest.remove(i));
        } else {
            i += 1;
        }
    }
    if cut.version {
        eprintln!("[提示] work 没有 --version；用 solomni work version 看独立 work 库版本");
        return Some(2);
    }
    let rest_refs: Vec<&str> = rest.iter().map(String::as_str).collect();
    if rest.len() == 1 {
        if cut.schema {
            let doc = catalog::schema_group(&["work"])?;
            println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
            return Some(0);
        }
        match catalog::help_for_words(&["work"], false) {
            Ok(text) => print!("{}", text),
            Err(message) => eprintln!("[提示] {}", message),
        }
        return Some(0);
    }
    if cut.help {
        match catalog::help_for_words(&rest_refs, false) {
            Ok(text) => print!("{}", text),
            Err(message) => eprintln!("[提示] {}", message),
        }
        return Some(0);
    }
    if rest.len() > 1 && rest[1] == "help" {
        let mut topic = vec!["work".to_string()];
        topic.extend(rest[2..].iter().cloned());
        let topic_refs: Vec<&str> = topic.iter().map(String::as_str).collect();
        match catalog::help_for_words(&topic_refs, false) {
            Ok(text) => print!("{}", text),
            Err(message) => eprintln!("[提示] {}", message),
        }
        return Some(0);
    }
    let Some((op, used)) = catalog::resolve(&rest_refs) else {
        eprintln!(
            "[提示] 未知 work 命令：solomni {}（solomni work --help 看全部）",
            rest.join(" ")
        );
        return Some(2);
    };
    if cut.schema {
        let doc = catalog::schema_op(op);
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        return Some(0);
    }
    let mut tail: Vec<&str> = rest_refs[used..].to_vec();
    tail.extend(home_args.iter().map(String::as_str));
    let args = match parse_op(op, &tail) {
        Ok(args) => args,
        Err(fault) => {
            eprintln!("[用法] {}", arg_fault_text(&op.id, &op.schema, &fault));
            return Some(2);
        }
    };
    let (out, err, code) = work_cli_execute(op, &args, cut.json);
    print!("{}", out);
    eprint!("{}", err);
    Some(code)
}

/// 目的：一条 `work_cli_*` 命令按统一 schema 解析后的参数转回 old work CLI 的参数表并执行。
/// 约束：这是 C2 迁移的临时执行桥；后续「库纯化」时会改为类型化调用。
fn work_cli_argv(op: &Op, args: &serde_json::Value, json: bool) -> Vec<String> {
    let mut argv: Vec<String> = vec![op.cli.last().cloned().unwrap_or_default()];
    let Some(params) = op.schema.params.as_ref() else {
        if json {
            argv.push("--json".to_string());
        }
        return argv;
    };
    let mut slots: Vec<(u32, &String)> = params
        .iter()
        .filter_map(|(name, p)| p.positional.map(|i| (i, name)))
        .collect();
    slots.sort_by_key(|(i, _)| *i);
    for (_, name) in &slots {
        if let Some(value) = args.get(*name) {
            if let Some(s) = value.as_str() {
                argv.push(s.to_string());
            } else {
                argv.push(value.to_string());
            }
        }
    }
    for (name, p) in params {
        if p.positional.is_some() || p.rest {
            continue;
        }
        let Some(value) = args.get(name) else {
            continue;
        };
        if p.ty.name() == "boolean" {
            if value.as_bool() == Some(true) {
                argv.push(format!("--{}", name));
            }
            continue;
        }
        let values: Vec<String> = match value {
            serde_json::Value::Array(items) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string())
                })
                .collect(),
            serde_json::Value::String(s) => vec![s.clone()],
            other => vec![other.to_string()],
        };
        for value in values {
            argv.push(format!("--{}", name));
            argv.push(value);
        }
    }
    if let Some((name, _)) = params.iter().find(|(_, p)| p.rest)
        && let Some(value) = args.get(name)
    {
        match value {
            serde_json::Value::Array(items) => {
                for item in items {
                    argv.push(
                        item.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| item.to_string()),
                    );
                }
            }
            serde_json::Value::String(s) => argv.push(s.clone()),
            other => argv.push(other.to_string()),
        }
    }
    if json {
        argv.push("--json".to_string());
    }
    argv
}

/// 目的：执行一条已按统一声明解析的 work_cli_* 命令（给根前入口与 TUI handler 共用）。
pub(crate) fn work_cli_execute(
    op: &Op,
    args: &serde_json::Value,
    json: bool,
) -> (String, String, i32) {
    let argv = work_cli_argv(op, args, json);
    let out = crate::units::business::versions::api::work_cli_execute(&argv);
    (out.stdout, out.stderr, out.code)
}
#[cfg(test)]
mod tests;
