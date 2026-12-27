//! 目的：Solomni 组合根与进程入口。
//! 管：启动序列——参数 / 根目录 / 工具链 / 日志 / 授权对账；唯一允许 new 具体适配器并装配各单元（含 runtime）的地方。
//! 不管：参数表与分派（entry::args）、各适配器与单元的内部实现、装配后的业务行为（在单元与呈现层）。
//! 联动：装配结果交给呈现层（presentation::cli / presentation::web），runtime 不知道后两者存在；测试构建外露启动事实助手（entry::startup）。

mod entry;
mod guard;
pub use solomni_kernel::kernel;
mod presentation;
mod units;

#[cfg(test)]
mod tests;

// 测试点名的启动事实助手：只在测试构建里外露，入口本身走 `entry::startup` 的路径。
#[cfg(all(test, windows))]
pub(crate) use entry::startup::maybe_onboard_windows;
#[cfg(test)]
pub(crate) use entry::startup::{FenceReport, ask_yes_no, authorize, write_acl_setting};

use crate::units::pure::layout::api as layout;
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// 目的：装配核心之前就能回答的旗语：`--help`（含 `<命令> --help`）、`--version` 就地输出并给出退出码。
fn early_exit(flags: &presentation::cli::argv::Flags) -> Option<i32> {
    // --schema 在无命令词时给顶层目录索引；具体命令与模块留到装配后的分派（模块清单在那一层）。
    if flags.schema && flags.positionals.is_empty() && flags.command.is_none() {
        let v = presentation::cli::catalog::schema_index();
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return Some(0);
    }
    // --help 在任意前缀都只做目录解析：不装配核心、不读设置、不起服务。
    if flags.help && !flags.schema {
        let words: Vec<&str> = flags.positionals.iter().map(String::as_str).collect();
        // 具体工具的手册要工具门结合模块目录与 schema 才能出（solomni tool [run|show] <id> --help --json）；
        // 不在启动前截成命令目录的通用手册，交给装配后的 tooling 路由。
        if words.first() == Some(&"tool") {
            return None;
        }
        match presentation::cli::catalog::help_for_words(&words, flags.all) {
            Ok(text) => {
                print!("{}", text);
                return Some(0);
            }
            Err(msg) => {
                // 模块手册可能在模块清单里（装配后才有数据）：已知一级资源才在这里直接报错。
                let known = words
                    .first()
                    .is_some_and(|w| presentation::cli::catalog::is_known_top(w));
                if known {
                    eprintln!("[提示] {}", msg);
                    return Some(2);
                }
                return None;
            }
        }
    }
    if let Some(topic) = &flags.help_topic
        && !flags.schema
    {
        let text = presentation::cli::catalog::detail(topic)
            .unwrap_or_else(|| presentation::cli::catalog::help_text(flags.all));
        print!("{}", text);
        return Some(0);
    }
    if !flags.positionals.is_empty() {
        return None;
    }
    if flags.version {
        println!("{}", presentation::cli::catalog::version_text());
        return Some(0);
    }
    None
}

/// 目的：装配阶段的产物槽——步骤表把 `Booted` 与视图盘租约交给入口。
struct BootOut<'a> {
    /// 目的：装配结果。
    booted: Option<entry::boot_tail::Booted<'a>>,
    /// 目的：视图盘租约（退出时释放）。
    lease: Option<entry::assembly::ViewDriveLease>,
}

/// 目的：`Log` 的终端 sink——把已过阈值的级别写成一行交终端层（交互转录区，非交互 stderr）。
struct TerminalLog;

fn write_terminal_log(level: kernel::ports::LogLevel, at: &str, msg: &str) {
    let text = format!("[{}] {}: {}", level.label(), at, msg);
    presentation::cli::write_diagnostic_line(&text);
}

/// 目的：终端日志的默认阈值；`--verbose` 降到 `Debug`，未开时只放 `Warn` / `Error`。
fn console_log_level(verbose: bool) -> kernel::ports::LogLevel {
    if verbose {
        kernel::ports::LogLevel::Debug
    } else {
        kernel::ports::LogLevel::Warn
    }
}

impl kernel::ports::Log for TerminalLog {
    fn debug(&self, at: &str, msg: &str) {
        write_terminal_log(kernel::ports::LogLevel::Debug, at, msg);
    }
    fn info(&self, at: &str, msg: &str) {
        write_terminal_log(kernel::ports::LogLevel::Info, at, msg);
    }
    fn warn(&self, at: &str, msg: &str) {
        write_terminal_log(kernel::ports::LogLevel::Warn, at, msg);
    }
    fn error(&self, at: &str, msg: &str) {
        write_terminal_log(kernel::ports::LogLevel::Error, at, msg);
    }
}

fn main() {
    // 独立入口先于一切产品启动：`solomni work ...` 不解析产品根、不读设置、不装配核心。
    // 分派表只有一份（`solomni_cli::StandaloneBook`），这里不再写任何入口名。
    let raw_args: Vec<String> = std::env::args().collect();
    if let Some(code) = presentation::cli::filetools_tool_helper(&raw_args[1..]) {
        std::process::exit(code);
    }
    if let Some(code) = presentation::cli::standalone::dispatch(&raw_args[1..]) {
        std::process::exit(code);
    }
    // filetools 是统一 commands 声明里的本地命令，不取产品根也不装配核心。
    if let Some(code) = presentation::cli::filetools_cli_dispatch(&raw_args[1..]) {
        std::process::exit(code);
    }
    if let Some(code) = presentation::cli::work_cli_dispatch(&raw_args[1..]) {
        std::process::exit(code);
    }
    // `--setup path` 生成的 shim 会把 `--root <安装根>` 放在最前面；独立入口不需要产品根，
    // 因此允许跳过这个前缀再认一级词（比如 shim 里的 `solomni filetools ...`）。
    let mut standalone_at = 1usize;
    while standalone_at + 1 < raw_args.len() && raw_args[standalone_at] == "--root" {
        standalone_at += 2;
    }
    if standalone_at > 1
        && standalone_at < raw_args.len()
        && presentation::cli::standalone::find(&raw_args[standalone_at]).is_some()
        && let Some(code) = presentation::cli::standalone::dispatch(&raw_args[standalone_at..])
    {
        std::process::exit(code);
    }
    if standalone_at > 1
        && let Some(code) = presentation::cli::filetools_cli_dispatch(&raw_args[standalone_at..])
    {
        std::process::exit(code);
    }
    if standalone_at > 1
        && let Some(code) = presentation::cli::work_cli_dispatch(&raw_args[standalone_at..])
    {
        std::process::exit(code);
    }
    // 内核只产生结构化说明：启动时把源语言渲染器装进去，诊断与回执才有可读文案。
    units::business::i18n::api::install_kernel_renderer();
    let args = raw_args;
    // 参数表与分派在 entry::args：入口只决定"继续启动"还是"就此退出"。
    if let Some(code) = entry::args::before_root(&args) {
        std::process::exit(code);
    }
    // 旗语只有一个解析器：写错就报错并给最近建议，不带着错误参数继续启动。
    let mut flags = match presentation::cli::argv::parse(&args[1..]) {
        Ok(flags) => flags,
        Err(e) => {
            eprintln!("[错误] {}", e);
            std::process::exit(2);
        }
    };
    if let Some(code) = early_exit(&flags) {
        std::process::exit(code);
    }
    // 独立入口只认第一个词：前置全局旗语不能悄悄退化成帮助（`--json work status` 必须明确报用法）。
    if let Some(word) = flags.positionals.first() {
        if presentation::cli::standalone::find(word).is_some() {
            eprintln!(
                "[用法] 独立入口 {} 要写在最前面：solomni {} ...（全局旗语放在它后面）",
                word, word
            );
            std::process::exit(2);
        }
        if word == "work" || word == "filetools" {
            eprintln!(
                "[用法] 本地命令 {} 要写在最前面：solomni {} ...（全局旗语放在它后面）",
                word, word
            );
            std::process::exit(2);
        }
    }
    // 资源分组写法：solomni <资源> <动作>（含 system 维护命令与只给帮助的资源前缀）。
    if flags.command.is_none() && !flags.positionals.is_empty() {
        let words: Vec<&str> = flags.positionals.iter().map(String::as_str).collect();
        if let Some((op, used)) = presentation::cli::catalog::resolve(&words) {
            if op.phase == units::business::tools::api::Phase::Boot
                || op.executor == units::business::tools::api::Executor::System
            {
                flags.command = Some(op.id.clone());
                flags.operands = flags.positionals[used..].to_vec();
            }
        } else if let Ok(text) = presentation::cli::catalog::help_for_words(&words, false) {
            // 只写资源/分组、不带动作：打印该层帮助，不执行任何东西。
            print!("{}", text);
            std::process::exit(0);
        }
    }
    // 启动形态：无参数 = CLI（默认）；--web = Web 转录中心。
    let web = flags.web;
    let raw_root = flags
        .root
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    // 产品根规范化成**干净的绝对路径**：提示词里给 AI 的、以及各适配器给出的根都是它。
    let (root, root_note) = entry::root::resolve_root(&raw_root);
    let home = layout::home(&root);
    // 首次安装 guest-tools 独立层：频道兼容筛选 → 显式 --yes → 校验安装并切 current（main 为入口层最高段）。
    if args.iter().any(|a| a == "--install-guest-tools") {
        let yes = args.iter().any(|a| a == "--yes");
        std::process::exit(entry::guest_tools_update::install_from_channel(&root, yes));
    }
    // 基础工具链：只写项目内 .tools；先应用 PATH，再跑诊断 / 构建 / 会话，模块工具与 build 因此都优先项目版本。
    let toolchains = entry::toolchains::apply(&root);
    // 启动期的人读事实（工具链 / 围栏 / 进程 / 便携 / 沙箱授权）交互时进转录区、非交互走 stderr；stdout 只留给命令结果（--json 可整段进管道）。
    // 基础 profile 缺失时**每次启动**都报：项目内 / 宿主回退 / 宿主也没有，并给补全命令。
    let base = entry::toolchains::base_facts(&root);

    // 启动相命令（--doctor / --gc / --provision …）：命令表说有哪些、system 单元执行，拿到码就退。
    if let Some(command) = flags.command.as_deref() {
        let Some(op) = entry::assembly_boot::command_ops()
            .find(command)
            .filter(|op| op.phase == units::business::tools::api::Phase::Boot)
        else {
            eprintln!(
                "[错误] 没有这个启动命令：{}（solomni --help 看全部）",
                command
            );
            std::process::exit(2);
        };
        if flags.schema {
            println!(
                "{}",
                serde_json::to_string_pretty(&presentation::cli::catalog::schema_op(op))
                    .unwrap_or_default()
            );
            std::process::exit(0);
        }
        // 维护命令不跑会话，也就不需要视图盘：只清扫上一次崩溃/强杀留下的盘符映射，不分配新的。
        entry::assembly::view_drive_sweep(&root);
        let system = match entry::assembly::system(&root, &base) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[装配失败] {}", e);
                std::process::exit(1);
            }
        };
        std::process::exit(presentation::cli::boot::run(
            op,
            &flags.operands,
            &system,
            flags.json,
        ));
    }
    // 内部协议旗语（守门子进程、探针）：不属于命令面，仍在入口按字面量认。
    if let Some(code) = entry::args::after_root(&root, &args) {
        std::process::exit(code);
    }

    // 组合根：唯一允许 new 具体适配器的地方（依赖注入）。
    // 记下本次运行的日志文件：存储清理要把它排除，不能删掉正在写的这一份。
    let mut active_log: Option<std::path::PathBuf> = None;
    let console_level = console_log_level(flags.verbose);
    let console: std::sync::Arc<dyn kernel::ports::Log + Send + Sync> =
        std::sync::Arc::new(kernel::detail::file_log::ThresholdLog::new(
            std::sync::Arc::new(TerminalLog),
            console_level,
        ));
    let mut sinks: Vec<std::sync::Arc<dyn kernel::ports::Log + Send + Sync>> = vec![console];
    match kernel::detail::FileLog::new(&layout::logs(&root), "Solomni 运行日志") {
        Ok(l) => {
            active_log = Some(l.path().to_path_buf());
            sinks.push(std::sync::Arc::new(l));
        }
        Err(e) => {
            eprintln!("[日志系统异常] {}（进程继续，终端只保留警告与错误）", e);
        }
    }
    let log: std::sync::Arc<dyn kernel::ports::Log + Send + Sync> =
        std::sync::Arc::new(kernel::detail::file_log::FanoutLog::new(sinks));
    // 终端先进来：启动相的事实与提问都发生在终端里，而不是先写 stderr 再进 TUI。
    let ui = !web && flags.positionals.is_empty();
    let interactive = ui && presentation::cli::start_ui(flags.plain, !flags.no_anim);
    // 一次性命令（命令行点名了命令）不打印启动期事实行：那是脚本与列表命令的噪音（警告/错误日志仍按终端阈值输出）。
    let boot = presentation::cli::Boot::new(interactive, !flags.positionals.is_empty());
    // guest-tools 频道检查只在交互式 CLI 启动时跑：先读上次的异步结论（有候选才问），再后台刷新，不阻塞界面。
    if interactive {
        entry::guest_tools_update::maybe_prompt(&root);
    }
    if interactive || flags.web {
        entry::guest_tools_update::spawn_check(root.clone());
    }
    // 启动相提问的出口：交互时进终端（问题进转录区、回答用固定输入框），非交互保持 stdin / stderr。
    let queue = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let mut prompt_in = if interactive {
        PromptIn::Term(TerminalIn::new(std::rc::Rc::clone(&queue)))
    } else {
        PromptIn::Stdin(std::io::stdin().lock())
    };
    let mut prompt_out = if interactive {
        PromptOut::Term(TerminalOut::new(std::rc::Rc::clone(&queue)))
    } else {
        PromptOut::Stderr(std::io::stderr())
    };
    // 启动相的事实与对账走声明式步骤表：顺序由 `units::pure::boot` 的阶段表钉住，单步失败不打断启动。
    let fence_cap = kernel::detail::confine::capability();
    let book = kernel::detail::procs::ProcessBook::open(&layout::state(&root));
    let emit = |text: &str| boot.line(text);
    let boot_summary = units::pure::boot::api::run(vec![
        units::pure::boot::api::Step::new(
            units::pure::boot::api::Phase::Toolchains,
            "toolchains",
            || {
                entry::startup::report_toolchains(&emit, &base);
                units::pure::boot::api::Status::Done
            },
        ),
        units::pure::boot::api::Step::new(units::pure::boot::api::Phase::Root, "root", || {
            match root_note.as_deref() {
                Some(note) => {
                    entry::startup::report_root(log.as_ref(), note);
                    units::pure::boot::api::Status::Done
                }
                None => units::pure::boot::api::Status::Skipped("没有根目录结论".to_string()),
            }
        }),
        units::pure::boot::api::Step::new(
            units::pure::boot::api::Phase::ToolchainLogs,
            "toolchain-logs",
            || {
                entry::startup::log_toolchains(log.as_ref(), &toolchains);
                units::pure::boot::api::Status::Done
            },
        ),
        units::pure::boot::api::Step::new(
            units::pure::boot::api::Phase::FenceLedger,
            "fence-ledger",
            || entry::startup::reconcile_ledger(&emit, log.as_ref(), &root),
        ),
        units::pure::boot::api::Step::new(
            units::pure::boot::api::Phase::Processes,
            "processes",
            || entry::startup::reconcile_processes(&emit, &book),
        ),
        units::pure::boot::api::Step::new(
            units::pure::boot::api::Phase::FenceCapability,
            "fence-capability",
            || {
                entry::startup::report_fence_capability(&emit, log.as_ref(), &fence_cap);
                units::pure::boot::api::Status::Done
            },
        ),
    ]);
    if boot_summary.has_failures() {
        log.warn("main::boot", &boot_summary.problems());
    } else if boot_summary.has_problems() {
        log.info("main::boot", &boot_summary.problems());
    }
    let log_problems = std::sync::Arc::clone(&log);
    let mut out = BootOut {
        booted: None,
        lease: None,
    };
    let assembly = units::pure::boot::api::run_with(
        &mut out,
        vec![units::pure::boot::api::StepWith::new(
            units::pure::boot::api::Phase::Assembly,
            "assembly",
            |out: &mut BootOut<'_>| {
                let (booted, lease) = entry::assembly_boot::boot(
                    root,
                    &base,
                    &flags,
                    log,
                    fence_cap,
                    book,
                    active_log,
                    &home,
                    &mut prompt_in,
                    &mut prompt_out,
                    &args,
                    &|text| boot.line(text),
                );
                out.booted = Some(booted);
                out.lease = Some(lease);
                units::pure::boot::api::Status::Done
            },
        )],
    );
    if assembly.has_problems() {
        log_problems.warn("main::assembly", &assembly.problems());
    }
    // 提问用完就把 stdin 锁放掉：后面的 CLI / Web 还要从同一个 stdin 读命令。
    drop(prompt_in);
    drop(prompt_out);
    let mut lease = out.lease.take().expect("装配步骤必须给出视图盘租约");
    let booted = out.booted.take().expect("装配步骤必须给出 Booted");
    let code = entry::boot_tail::run(booted);
    lease.release_now();
    if code != 0 {
        std::process::exit(code);
    }
}

/// 目的：启动相提问的读侧——交互时问终端要一行，非交互仍读 stdin。
enum PromptIn<'a> {
    Term(TerminalIn),
    Stdin(std::io::StdinLock<'a>),
}

impl std::io::Read for PromptIn<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            PromptIn::Term(t) => t.read(buf),
            PromptIn::Stdin(s) => s.read(buf),
        }
    }
}

impl BufRead for PromptIn<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        match self {
            PromptIn::Term(t) => t.fill_buf(),
            PromptIn::Stdin(s) => s.fill_buf(),
        }
    }
    fn consume(&mut self, amt: usize) {
        match self {
            PromptIn::Term(t) => t.consume(amt),
            PromptIn::Stdin(s) => s.consume(amt),
        }
    }
}

/// 目的：启动相提问的写侧——交互时把问题攒给读侧（由它打进转录区），非交互写 stderr。
enum PromptOut {
    Term(TerminalOut),
    Stderr(std::io::Stderr),
}

impl Write for PromptOut {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            PromptOut::Term(t) => t.write(buf),
            PromptOut::Stderr(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            PromptOut::Term(t) => t.flush(),
            PromptOut::Stderr(s) => s.flush(),
        }
    }
}

/// 目的：终端提问的出站：把问题原样攒起来，等读侧发起时一次打进转录区。
struct TerminalOut {
    pending: std::rc::Rc<std::cell::RefCell<String>>,
}

impl TerminalOut {
    /// 目的：与读侧共用同一个问题队列。
    fn new(pending: std::rc::Rc<std::cell::RefCell<String>>) -> TerminalOut {
        TerminalOut { pending }
    }
}

impl Write for TerminalOut {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.pending
            .borrow_mut()
            .push_str(&String::from_utf8_lossy(buf));
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// 目的：终端提问的读侧：一次问题换一行回答，供启动相既有的 BufRead 契约直接消费。
struct TerminalIn {
    line: Vec<u8>,
    at: usize,
    pending: std::rc::Rc<std::cell::RefCell<String>>,
}

impl TerminalIn {
    /// 目的：与写侧共用同一个问题队列。
    fn new(pending: std::rc::Rc<std::cell::RefCell<String>>) -> TerminalIn {
        TerminalIn {
            line: Vec::new(),
            at: 0,
            pending,
        }
    }
}

impl std::io::Read for TerminalIn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let available = self.fill_buf()?;
        let n = available.len().min(buf.len());
        buf[..n].copy_from_slice(&available[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for TerminalIn {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at >= self.line.len() {
            let question = std::mem::take(&mut *self.pending.borrow_mut());
            let answer = presentation::cli::boot_prompt(&question).unwrap_or_default();
            self.line = format!("{}\n", answer).into_bytes();
            self.at = 0;
        }
        Ok(&self.line[self.at..])
    }
    fn consume(&mut self, amt: usize) {
        self.at = (self.at + amt).min(self.line.len());
    }
}

#[cfg(test)]
mod prelude_tests {
    use super::*;
    use presentation::cli::argv::Flags;

    #[test]
    fn terminal_log_threshold_defaults_to_warn_and_verbose_opens_debug() {
        assert_eq!(
            console_log_level(false),
            kernel::ports::LogLevel::Warn,
            "默认终端只放 warning 与 error"
        );
        assert_eq!(
            console_log_level(true),
            kernel::ports::LogLevel::Debug,
            "--verbose 放到调试级"
        );
    }

    #[test]
    fn help_and_version_exit_before_assembly() {
        let mut flags = Flags {
            help: true,
            ..Flags::default()
        };
        assert_eq!(early_exit(&flags), Some(0));
        flags.all = true;
        assert_eq!(early_exit(&flags), Some(0));

        let version = Flags {
            version: true,
            ..Flags::default()
        };
        assert_eq!(early_exit(&version), Some(0));

        assert_eq!(early_exit(&Flags::default()), None, "普通启动继续装配");
    }

    /// 目的：租约在 Drop 时就注销登记——panic 展开走的也是这条路，不是只在正常退出路径上靠人工调用。
    /// 约束：只判登记文件，不碰真盘符：Windows 上分配盘符会改登录会话的映射，用例不该有环境副作用。
    #[cfg(windows)]
    #[test]
    fn view_drive_lease_releases_on_drop() {
        let home = std::env::temp_dir().join(format!("solomni-view-lease-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let pid = std::process::id();
        let record_dir = layout::state(&home);
        std::fs::create_dir_all(&record_dir).expect("建记录目录");
        let record = record_dir.join("view-drive.json");
        let entry = serde_json::json!({
            "entries": [{
                "letter": "Q:",
                "root": home.to_string_lossy(),
                "users": [{ "pid": pid, "created": kernel::detail::procs::created(pid).unwrap_or(0) }],
            }],
        });
        std::fs::write(&record, entry.to_string()).expect("写记录");
        drop(entry::assembly::ViewDriveLease {
            root: home.clone(),
            active: true,
        });
        assert!(!record.exists(), "Drop 要注销登记，盘符才不会被留下");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// 目的：非 Windows 构建里视图盘三个钩子都是空操作——不分配、不清扫、不释放，路径编解码器恒 None。
    /// 约束：只在这条平台分叉存在时才有意义，Windows 上有盘符副作用，不能拿同一用例钉它。
    #[cfg(not(windows))]
    #[test]
    fn view_drive_hooks_are_noops_off_windows() {
        let root = std::env::temp_dir().join("solomni-view-drive-noop");
        assert!(
            !entry::assembly::view_drive_begin(&root),
            "非 Windows 不分配盘符"
        );
        entry::assembly::view_drive_sweep(&root);
        entry::assembly::view_drive_release(&root);
        assert!(
            units::business::viewdrive::api::view_codec().is_none(),
            "没有视图盘就没有编码器"
        );
    }
}
