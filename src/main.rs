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

use crate::presentation::faces::Faces;
use crate::units::pure::layout::api as layout;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use units::business::catalog::registry::api::Registry as _;

/// 目的：命令表投影成的 op 书——入口分派、自洽检查与模块保留名都读它，只解析一次。
/// 约束：命令表非法或声明互相矛盾都是装配错误：就地退出，不留一个「跑起来但手册是错的」进程。
fn command_ops() -> &'static units::business::tools::api::OpBook {
    static OPS: std::sync::OnceLock<units::business::tools::api::OpBook> =
        std::sync::OnceLock::new();
    OPS.get_or_init(|| {
        let book = match units::business::tools::api::CommandBook::builtin() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("[装配失败] 命令表非法（systools/commands.yaml）：{}", e);
                std::process::exit(1);
            }
        };
        let ops = units::business::tools::api::OpBook::from_commands(book);
        let problems = ops.problems();
        if !problems.is_empty() {
            for problem in &problems {
                eprintln!("[装配失败] 命令声明不自洽：{}", problem);
            }
            std::process::exit(1);
        }
        ops
    })
}

/// 目的：装配核心之前就能回答的旗语：`--help`（含 `<命令> --help`）、`--version` 就地输出并给出退出码。
fn early_exit(flags: &presentation::cli::argv::Flags) -> Option<i32> {
    // 带位置词 = 命令行上点名了一条转录相命令或模块工具：参数怎么读要等装配（模块清单 / 动作目录）才能定，
    // 所以 `solomni work --help` 这类写法不能在这里当成全局 --help 打手册。
    if !flags.positionals.is_empty() {
        return None;
    }
    if let Some(topic) = &flags.help_topic {
        let text = presentation::cli::catalog::detail(topic)
            .unwrap_or_else(|| presentation::cli::catalog::help_text(flags.all));
        print!("{}", text);
        return Some(0);
    }
    if flags.help {
        print!("{}", presentation::cli::catalog::help_text(flags.all));
        return Some(0);
    }
    if flags.version {
        println!("{}", presentation::cli::catalog::version_text());
        return Some(0);
    }
    None
}

/// 目的：分配本实例的视图盘。返回「真的分配了」——真才在退出时释放。
fn view_drive_begin(root: &Path) -> bool {
    units::business::viewdrive::api::view_drive_begin(root)
}

/// 目的：只清扫视图盘的崩溃残留（不分配盘符）：每次启动都跑一遍，别让死登记与残留映射越积越多。
fn view_drive_sweep(root: &Path) {
    let _ = units::business::viewdrive::api::view_drive_sweep(root);
}

/// 目的：退出时注销本进程的视图盘登记（最后一个使用者才真撤映射）。
fn view_drive_release(root: &Path) {
    units::business::viewdrive::api::view_drive_release(root);
}

/// 目的：本进程的视图盘租约——正常退出与 panic 展开离开作用域时都撤掉盘符，不留可见残留。
/// 约束：`std::process::exit` 不展开栈，走它的路径必须先 `release_now()`；没分配视图盘时什么都不做。
struct ViewDriveLease {
    root: std::path::PathBuf,
    active: bool,
}

impl ViewDriveLease {
    /// 目的：立刻注销登记（重复调用只生效一次）。
    fn release_now(&mut self) {
        if std::mem::take(&mut self.active) {
            view_drive_release(&self.root);
        }
    }
}

impl Drop for ViewDriveLease {
    fn drop(&mut self) {
        self.release_now();
    }
}

fn main() {
    // 内核只产生结构化说明：启动时把源语言渲染器装进去，诊断与回执才有可读文案。
    units::business::i18n::api::install_kernel_renderer();
    let args: Vec<String> = std::env::args().collect();
    // 参数表与分派在 entry::args：入口只决定"继续启动"还是"就此退出"。
    if let Some(code) = entry::args::before_root(&args) {
        std::process::exit(code);
    }
    // 旗语只有一个解析器：写错就报错并给最近建议，不带着错误参数继续启动。
    let flags = match presentation::cli::argv::parse(&args[1..]) {
        Ok(flags) => flags,
        Err(e) => {
            eprintln!("[错误] {}", e);
            std::process::exit(2);
        }
    };
    if let Some(code) = early_exit(&flags) {
        std::process::exit(code);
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
    // 基础工具链：只写项目内 .tools；先应用 PATH，再跑诊断 / 构建 / 会话，模块工具与 build 因此都优先项目版本。
    let toolchains = entry::toolchains::apply(&root);
    // 启动期的人读事实（工具链 / 围栏 / 进程 / 便携 / 沙箱授权）一律走 stderr；stdout 只留给命令结果（--json 可整段进管道）。
    // 基础 profile 缺失时**每次启动**都报：项目内 / 宿主回退 / 宿主也没有，并给补全命令。
    let base = entry::toolchains::base_facts(&root);

    // 启动相命令（--doctor / --gc / --provision …）：命令表说有哪些、system 单元执行，拿到码就退。
    if let Some(command) = flags.command.as_deref() {
        let Some(op) = command_ops()
            .find(command)
            .filter(|op| op.phase == units::business::tools::api::Phase::Boot)
        else {
            eprintln!(
                "[错误] 没有这个启动命令：{}（solomni --help 看全部）",
                command
            );
            std::process::exit(2);
        };
        // 维护命令不跑会话，也就不需要视图盘：只清扫上一次崩溃/强杀留下的盘符映射，不分配新的。
        view_drive_sweep(&root);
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
    let log: std::sync::Arc<dyn kernel::ports::Log + Send + Sync> =
        match kernel::detail::FileLog::new(&layout::logs(&root), "Solomni 运行日志") {
            Ok(l) => {
                active_log = Some(l.path().to_path_buf());
                std::sync::Arc::new(l)
            }
            Err(e) => {
                eprintln!("[日志系统异常] {}（进程继续，日志降级为 stderr）", e);
                std::sync::Arc::new(kernel::ports::NoopLog)
            }
        };
    // 终端先进来：启动相的事实与提问都发生在终端里，而不是先写 stderr 再进 TUI。
    let ui = !web && flags.positionals.is_empty();
    let interactive = ui && presentation::cli::start_ui(flags.plain, !flags.no_anim);
    let boot = presentation::cli::Boot::new(interactive);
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
                entry::startup::report_toolchains(&emit, &base, &toolchains);
                units::pure::boot::api::Status::Done
            },
        ),
        units::pure::boot::api::Step::new(units::pure::boot::api::Phase::Root, "root", || {
            match root_note.as_deref() {
                Some(note) => {
                    entry::startup::report_root(&emit, log.as_ref(), note);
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
    if boot_summary.has_problems() {
        log.warn("main::boot", &boot_summary.problems());
    }
    let store = entry::assembly::settings_store(&root);
    let sessions = entry::assembly::sessions(&root);
    let history =
        units::business::conversation::session::detail::fs_history::FsHistory::new(sessions.root());
    // 工作区台账在**自己的**目录下（data/workspaces），与会话记录（data/session）平级。
    let workspace = units::business::workspace::detail::FsWorkspace::new(
        units::pure::layout::api::workspaces(&root),
    );
    let workstore = units::business::versions::detail::FsWorkStore::new();
    // 运行包能力：依赖文件夹 runtimes/（一个包 = 一个文件夹 + package.yaml）。
    let packages: Arc<dyn units::business::catalog::packages::api::Packages + Send + Sync> =
        Arc::new(
            units::business::catalog::packages::service::PackagesService::with_base(
                Arc::new(units::business::catalog::packages::detail::FsPackages::new(
                    entry::assembly::content(&root).runtimes(),
                )),
                base.clone(),
            ),
        );
    // 端点记忆：谁先通了就固定谁，后续会话不再反复探测候选。
    let memo = units::business::llm::detail::endpoint::memo_new();
    // **llm 单元**：三个出站端口（通道工厂 / 模型目录 / 信封修复）只由它的 service 持有（R12）；
    // 别人（登记处、协调业务、协作会话）只拿它的 `api::Llm` 面。
    let gateway: Arc<dyn units::business::llm::ports::ChatGateway + Send + Sync> = Arc::new(
        units::business::llm::detail::HttpGateway::with_log(Arc::clone(&log), Arc::clone(&memo)),
    );
    let catalog: Arc<dyn units::business::llm::ports::ModelCatalog + Send + Sync> =
        Arc::new(units::business::llm::detail::HttpModelCatalog::with_log(
            Arc::clone(&log),
            Arc::clone(&memo),
        ));
    let llm: Arc<dyn units::business::llm::api::Llm + Send + Sync> =
        Arc::new(units::business::llm::service::LlmService::new(
            gateway,
            catalog,
            Arc::new(units::business::llm::detail::UnambiguousRepair),
        ));
    // **登记处子业务**：四份 yaml 的状态与用例都在它里面（runtime 只按 `Registry` 用它，看不见字段）。
    let mut registry = match units::business::catalog::registry::service::RegistryService::new(
        Arc::new(store),
        Arc::clone(&llm),
        Arc::clone(&log),
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // 本机 IO 并发配额：设置一读出来就装；保存设置时由核心热更新同一份。
    kernel::api::admit::install(registry.app_settings().admission_limits());
    // 本机围栏能力与 Windows 容器授权：全局只保留「这台机器能装什么」。
    // 每条会话要什么由创建时选的执行环境策略决定（解析成 AccessPlan 落在会话 meta 里）。
    let sandbox_cfg = registry.app_settings().sandbox.clone();
    let fence_write_env = std::env::var("SOLOMNI_FENCE_WRITE")
        .ok()
        .filter(|v| v == "1" || v == "0");
    let mut authorized = entry::startup::authorize(
        fence_write_env.as_deref(),
        sandbox_cfg.machine.windows.write_acl,
    );

    // 这一次调用要不要常驻运行时：判据只认命令声明里的 `runtime`（`systools/commands.yaml`）。
    // 分派与启动引导共用这一份判定：一次性命令不占视图盘、不起存储自动任务、不拉常驻服务，也不做首次授权问答。
    let runtime_needed = {
        let words: Vec<&str> = flags.positionals.iter().map(String::as_str).collect();
        presentation::cli::shell::needs_runtime(&words, flags.help, flags.version)
    };

    let tty = kernel::api::tty::is_tty(kernel::api::tty::Stream::Stdin);
    let mut just_authorized = false;
    // 提问用完就把 stdin 锁放掉：后面的 CLI 还要从同一个 stdin 读命令。
    if runtime_needed {
        // 首次启动：没有 settings.yaml 时先给一次授权机会（只 Windows、只 TTY、无环境变量覆盖）。
        match entry::startup::maybe_onboard_windows(
            home.join("settings.yaml").exists(),
            tty,
            fence_write_env.as_deref(),
            &fence_cap,
            &mut registry,
            &mut prompt_in,
            &mut prompt_out,
        ) {
            Ok(true) => {
                // 首次授权不再整体重启：授权事实立刻生效，机器级预授在后台补齐。
                authorized = true;
                just_authorized = true;
                eprintln!(
                    "[沙箱] 已写入 data/.home/settings.yaml；机器级预授在后台进行（不用重启）。"
                );
            }
            Ok(false) => {}
            Err(e) => {
                eprintln!("[沙箱] 写入授权失败：{}", e);
                std::process::exit(1);
            }
        }
    }
    // 授权事实只构造一次：工具执行器、Web 状态页与设置联动读同一份，运行中开关都改它。
    let authority = Arc::new(kernel::api::fence::FenceAuthority::new(
        authorized,
        fence_write_env.is_some(),
    ));
    let sandbox_mode = Arc::new(
        kernel::api::fence::FenceMode::new(fence_cap.fs, fence_cap.net, fence_cap.tree, true)
            .with_authority(Arc::clone(&authority)),
    );
    // 先报事实：本机能力 + 容器授权；缺什么由创建会话时的策略选择如实呈现。
    let fence_report = entry::startup::FenceReport::new(fence_cap.clone(), authorized);
    for line in entry::startup::fence_report_lines(&fence_report) {
        boot.line(&line);
    }

    if just_authorized {
        // 首次授权：后台补齐机器级预授，本次进程继续服务（不再整体重启）。
        authority.begin_prepare();
        let authority = Arc::clone(&authority);
        let ensure_root = root.clone();
        std::thread::spawn(
            move || match entry::portable::ensure_machine(&ensure_root) {
                Ok(()) => authority.mark_ready(),
                Err(e) => {
                    eprintln!(
                        "[沙箱] 机器级预授未完成：{}（可稍后用 solomni --setup=fence 重跑）",
                        e
                    );
                    authority.mark_failed(e);
                }
            },
        );
    } else if authorized && runtime_needed {
        // 启动只读对账：机器级预授缺项时只提示（不静默慢写、不阻断）。
        entry::portable::fence_hint(&root);
    }
    // **会话形状的声明**（systools/loops.yaml + systools/profiles.yaml）：段与角色、会话类型各一张表，
    // 两张表合起来是会话形状的唯一声明处（提示词册子与工具面都以它为口径）；装配期就校验。
    let assets: std::sync::Arc<dyn units::resource::assets::api::Assets> =
        std::sync::Arc::new(units::resource::assets::service::AssetsService::new(
            &root,
            Box::new(units::resource::assets::detail::FsAssetFs),
        ));
    let decls = match units::business::session_model::detail::yaml_decls::YamlDecls::new(
        std::sync::Arc::clone(&assets),
    )
    .load()
    {
        Ok(d) => std::sync::Arc::new(d),
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    let prompt_source = units::business::prompt::detail::yaml_prompts::YamlPrompts::new(
        std::sync::Arc::clone(&assets),
    );
    // **提示词单元**：册子只在这里装载一次、也只被它持有；runtime 与工具执行
    // （回执里的那些收尾标记）要的"段"都经它的入站面拿——不再各存一份拷贝。
    let prompt = match units::business::prompt::service::load(&prompt_source) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // 工具总表与机制参与者位必须自洽（悬空引用 / 缺能力都是装配错误）：装配期就挡下，不拖到运行期。
    // 三张表归**工具单元**（加载器在它自己的 detail 里；装载后由它的 service 持有）。
    let systools_source = units::business::tools::detail::yaml_systools::YamlSystools::new(
        std::sync::Arc::clone(&assets),
    );

    // 工具执行：外层拉起的守门进程就是本程序自己（围栏在它里面装）。
    let tools = kernel::detail::process::ProcTools::new(
        std::env::current_exe().unwrap_or_default(),
        root.clone(),
        layout::state(&root),
        kernel::detail::process::AclStep::Machine(authority.flag()),
    )
    .with_mode(std::sync::Arc::clone(&sandbox_mode));
    // 内核的文件事务先装上跨进程锁的落点：各单元写盘时不必逐个穿这一层（显式传入仍优先）。
    kernel::api::fs::install_lock_space(kernel::api::fs::LockSpace::new(layout::locks(&root)));
    // 内置文件工具：纯 Rust 直接读写，不经过外部进程（编码问题不进本程序）。
    let io = units::business::tools::detail::FsSysIo::with_lock_dir(layout::locks(&root));
    // **工具单元**：三张表由加载器读进来，三个出站端口（外部执行 / 内置读写 / 围栏释放）
    // 只由它的 service 持有（R12）。装配期就挡下"悬空引用 / 缺能力"。
    let fence_host: Arc<dyn kernel::ports::FenceHost + Send + Sync> = Arc::new(
        kernel::detail::confine::FenceHostAdapter::new(root.clone(), layout::state(&root)),
    );
    let tools_svc = match units::business::tools::service::ToolsService::new(
        &systools_source,
        Arc::new(tools),
        Arc::new(io),
        Arc::clone(&fence_host),
    ) {
        Ok(svc) if units::business::tools::api::Tools::problems(&svc).is_empty() => Arc::new(svc),
        Ok(svc) => {
            eprintln!(
                "[装配失败] 系统工具总表不自洽：{}",
                units::business::tools::api::Tools::problems(&svc).join("；")
            );
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    let toolexec: Arc<dyn units::business::tools::api::ToolExec + Send + Sync> = tools_svc.clone();
    let systools: Arc<dyn units::business::tools::api::Tools + Send + Sync> = tools_svc;

    // 流程段、角色与工具总表必须自洽（参与者位里的机制动作都在总表）：
    // 悬空引用是装配错误，与上面的工具总表自检同一条时机。
    let loop_problems = units::business::conversation::session::api::loop_problems(
        decls.loops(),
        &units::business::tools::api::Tools::book(&*systools),
    );
    if !loop_problems.is_empty() {
        eprintln!(
            "[装配失败] 系统工具与流程段不自洽：{}",
            loop_problems.join("；")
        );
        std::process::exit(1);
    }

    // 段声明的流程实现名必须在组合根登记过：声明写得出、跑不起来等于没有这个实现。
    let builder_problems = decls
        .loops()
        .builder_problems(units::business::collab::api::FLOW_BUILDERS);
    if !builder_problems.is_empty() {
        eprintln!(
            "[装配失败] 流程实现与段声明对不上：{}",
            builder_problems.join("；")
        );
        std::process::exit(1);
    }

    // 保留名表（内置工具名）由**组合根**问一次工具单元后交进去：清单校验归 modules，名字空间归 tools，
    // 两边不互相依赖。模块 id 还与产品命令词互斥（它是动作 id 前缀），命令词在这里并进同一份保留名。
    let mut module_reserved = units::business::tools::api::Tools::reserved_modules(&*systools);
    module_reserved.extend(command_ops().ids());
    let source = units::business::catalog::modules::detail::FsModules::new(
        units::business::catalog::modules::api::source_dir(&root),
        units::pure::tool_names::api::names(),
        module_reserved,
        entry::assembly::content(&root),
    );
    // **模块子业务**：清单来源与启停覆盖落盘只由它的 service 持有（R12）；它是模块事实的唯一上游。
    let module_state = units::business::catalog::modules::detail::YamlModuleState::new(
        entry::assembly::home_docs(&root),
    );
    let module_trust = units::business::catalog::modules::detail::YamlModuleTrust::new(
        entry::assembly::home_docs(&root),
    );
    let modules: Arc<dyn units::business::catalog::modules::api::Modules + Send + Sync> =
        match units::business::catalog::modules::service::ModulesService::new(
            Arc::new(source),
            Arc::new(module_state),
            Arc::new(module_trust),
        ) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                eprintln!("[装配失败] {}", e);
                std::process::exit(1);
            }
        };

    // **虚拟机档单元**：运行包库来源、VM 引擎与共享后端这些出站端口只由它的 service 持有（R12）；用户共享后端按平台用户链装配，起 guest 时选。
    // copy 不在用户链；只有进程级开发/应急开关才补进持有列表（仍要显式候选）。
    let order = units::business::vm::domain::exec::default_combos(std::env::consts::OS);
    let mut shares: Vec<Arc<dyn units::business::vm::ports::ShareBackend + Send + Sync>> =
        Vec::new();
    for combo in order.iter().filter(|c| c.engine == "qemu") {
        let share: Arc<dyn units::business::vm::ports::ShareBackend + Send + Sync> =
            match combo.share {
                "smb" => Arc::new(
                    units::business::vm::detail::SmbShare::new()
                        .with_book(std::sync::Arc::clone(&book)),
                ),
                "virtiofs" => Arc::new(
                    units::business::vm::detail::VirtioFsShare::new()
                        .with_book(std::sync::Arc::clone(&book)),
                ),
                "9p" => Arc::new(units::business::vm::detail::NinePShare::new()),
                _ => continue,
            };
        if !shares.iter().any(|s| s.id() == share.id()) {
            shares.push(share);
        }
    }
    if units::business::vm::api::copy_share_enabled() {
        shares.push(Arc::new(units::business::vm::detail::CopyShare::new()));
        let note = format!(
            "{}={}：copy 共享仅用于开发/应急，性能不可用；本进程的 VM 会话会强制走它",
            units::business::vm::api::COPY_SHARE_ENV,
            "copy"
        );
        log.warn("main::vm_share", &note);
        eprintln!("[虚拟机] {}", note);
    }
    let vm: Arc<dyn units::business::vm::api::Vm + Send + Sync> =
        Arc::new(units::business::vm::service::VmService::new(
            Arc::new(
                units::business::vm::detail::QemuEngine::with_overlay_dir(
                    units::resource::vmstore::api::paths(&root).overlays(),
                )
                .with_book(std::sync::Arc::clone(&book))
                .with_log(log.clone()),
            ),
            shares,
        ));

    // **工作区单元**：目录布局一个出站端口由它的 service 持有（R12）。
    let workspace: Arc<dyn units::business::workspace::api::Workspace + Send + Sync> = Arc::new(
        units::business::workspace::service::WorkspaceService::new(Arc::new(workspace)),
    );
    // **版本单元**：版本库一个出站端口由它的 service 持有；"在哪儿"问工作区（versions → workspace）。
    let versions: Arc<dyn units::business::versions::api::Versions + Send + Sync> =
        Arc::new(units::business::versions::service::VersionService::new(
            Arc::clone(&workspace),
            Arc::new(workstore),
        ));

    // **隐秘字段子业务**：值只落 data/.home/secrets.yaml；加载失败 = 装配失败（不静默空表）。
    let secrets = match entry::assembly::secrets(&root, Arc::clone(&modules)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };

    // **常驻服务单元**：真实协议适配器（MCP stdio 走守门进程的长驻会话）+ 模块入站面 + 隐秘字段面。
    let residents: Arc<dyn units::business::residents::api::ResidentOps + Send + Sync> = Arc::new(
        entry::assembly::residents(
            vec![
                Arc::new(units::business::residents::detail::McpAdapter::new(
                    Arc::new(
                        kernel::detail::ServiceProcesses::new(
                            std::env::current_exe().unwrap_or_default(),
                            root.clone(),
                            layout::state(&root),
                            authority.flag(),
                            std::sync::Arc::clone(&book),
                        )
                        .with_mode(std::sync::Arc::clone(&sandbox_mode)),
                    ),
                    std::sync::Arc::clone(&log),
                ))
                    as Arc<dyn units::business::residents::ports::ServiceAdapter + Send + Sync>,
            ],
            Arc::clone(&modules),
            Arc::clone(&secrets),
        )
        .with_host_runtime(
            Arc::clone(&packages),
            Arc::new(kernel::detail::HostProbeAdapter),
        ),
    );

    // 依赖补齐面先建出来：runtime 的核心（选虚拟根要读清单）与呈现层（setup 路由）各持同一份。
    // vm 用**补齐面专用**的那份：运行期编排显式点名内部 none，不能拿会话 vm 顶替（那边只有用户档）。
    let provision: Arc<dyn units::business::provision::api::Provision + Send + Sync> =
        Arc::new(entry::assembly::provision_with_guest_vm(&root));
    // **存储空间**：回收策略来自 settings；构建与呈现层共用同一份。
    // 装配与探针同一份（entry::assembly），真日志端口与正在写的日志由这里注入。
    let storage_service = Arc::new(entry::assembly::storage(
        &root,
        Arc::clone(&provision),
        units::business::maintenance::storage::api::StoragePolicy::from(
            &registry.app_settings().storage,
        ),
        std::sync::Arc::clone(&log),
        active_log,
    ));
    let storage: Arc<dyn units::business::maintenance::storage::api::Storage + Send + Sync> =
        storage_service.clone();
    // **构建子业务**：创建会话前补编模块产物（本机档宿主、虚拟机档 guest）；执行器与 `--build` 同一条路——
    // **不申请容器身份**（构建是系统动作）：AppContainer 的临时目录写不了文件；可达范围仍由围栏规格给出。
    let build_runner = match entry::assembly::build_runner(&root) {
        Ok(runner) => runner,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // 项目内基础工具链的只读安装根：构建与 shell 共用同一份（不按 agent 重复注入）。
    let base_roots = entry::toolchains::active_roots(&root);
    // 构建的三个端口各一个适配器：源指纹与构建状态共用一份本机档（BuildStore），缓存卷落盘（CacheOnDisk）。
    let build_store = Arc::new(
        units::business::maintenance::builds::detail::fingerprint::BuildStore::new(root.clone()),
    );
    let builds: Arc<dyn units::business::maintenance::builds::api::Builds + Send + Sync> = Arc::new(
        units::business::maintenance::builds::service::BuildsService::new(
            root.clone(),
            Arc::clone(&packages),
            Arc::clone(&vm),
            Arc::clone(&provision),
            Arc::clone(&storage),
            build_store.clone(),
            build_store.clone(),
            Arc::new(
                units::business::maintenance::builds::detail::cache::CacheOnDisk::new(root.clone()),
            ),
            Arc::new(build_runner),
            Arc::new(units::business::tools::service::fence::ToolFenceGate),
            Arc::clone(&fence_host),
            Arc::new(kernel::detail::HostProbeAdapter),
            std::sync::Arc::clone(&log),
            base_roots.clone(),
        ),
    );
    // **系统维护面**：启动相命令（`--doctor` / `--gc` / `--provision` …）在转录中心里也跑同一条执行路径——
    // 复用这里已经装好的端口：存储的后台作业状态在实例里，另装一套会让两边互相看不见。
    let system = match entry::assembly::system_with(
        &root,
        &base,
        entry::assembly::SystemPorts {
            storage: Arc::clone(&storage),
            provision: Arc::clone(&provision),
            builds: Arc::clone(&builds),
            versions: Arc::clone(&versions),
            modules: Arc::clone(&modules),
        },
    ) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // **执行环境注册表**：无沙箱 / 本机围栏 / 客机三个策略；会话 meta 只写策略 id 与参数，解释权在实现方。
    // 顺序即呈现序；创建时必须显式选一个（没有默认项）；客机策略的就绪判定按机器与虚拟根现算。
    let vm_tools = entry::assembly::vm_tools_reader(&root, Arc::clone(&provision));
    let policies = units::business::sandbox::api::SandboxPolicies::new(vec![
        units::business::tools::api::host_policy(toolexec.clone(), Arc::clone(&sandbox_mode)),
        units::business::tools::api::none_policy(toolexec.clone()),
        units::business::vm::api::vm_policy(
            root.clone(),
            Arc::new(kernel::detail::HostProbeAdapter),
            Arc::clone(&vm),
            vm_tools,
            Some(units::business::provision::api::fixer(Arc::clone(
                &provision,
            ))),
        ),
    ]);
    // **工作台策略表**：版本化（主副本只读、共享区动作走 work_*）与不版本化（单树直写）两个策略；
    // 会话 meta 只写策略 id，谁有什么能力由策略自己说；没自选时按围栏取登记表里第一个合适项。
    let bench_policies: Arc<dyn units::business::workbench::api::BenchPolicies> =
        Arc::new(units::business::workbench::api::Policies::new(vec![
            units::business::versions::api::versioned_policy(Arc::clone(&versions)),
            units::business::workspace::api::plain_policy(),
        ]));
    // 启动时要按有效启停拉起常驻服务：留一份手柄（进程级租约，不属于任何会话）。
    let residents_boot = Arc::clone(&residents);
    let mut core = units::business::runtime::service::Core::new(
        root.clone(),
        Box::new(registry),
        Arc::new(
            units::business::conversation::session::service::SessionService::new(Arc::new(history)),
        ),
        workspace,
        versions,
        Arc::clone(&vm),
        policies,
        bench_policies,
        Arc::clone(&packages),
        Arc::clone(&provision),
        Arc::clone(&modules),
        Arc::clone(&builds),
        Arc::clone(&llm),
        toolexec,
        prompt,
        systools,
        std::sync::Arc::clone(&log),
        Arc::new(kernel::detail::HostProbeAdapter),
        residents,
        secrets,
        decls,
    )
    .with_base_roots(base_roots)
    .with_fence_authority(
        Arc::clone(&authority),
        Some(Arc::new({
            let root = root.clone();
            move || entry::portable::ensure_machine(&root)
        })),
    );

    // 隐藏模式：实测一条通道支不支持原生工具调用，并把确定结论写回 models.yaml（要真实网络）。
    if let Some(i) = args.iter().position(|a| a == "--probe-tools") {
        let Some(id) = args.get(i + 1) else {
            eprintln!("用法：solomni --probe-tools <模型 id>");
            std::process::exit(2);
        };
        match core.registry_mut().probe_model_tools(id) {
            Ok(units::business::llm::api::ProbeOutcome::Supported { detail }) => {
                println!("[探测] 模型 {}：支持原生工具调用（{}）", id, detail);
                println!("[探测] 已把 models.yaml 的 tools 写成 native");
                std::process::exit(0);
            }
            Ok(units::business::llm::api::ProbeOutcome::Unsupported { detail }) => {
                println!("[探测] 模型 {}：**不支持**原生工具调用（{}）", id, detail);
                println!(
                    "[探测] 已把 models.yaml 的 tools 写成 envelope（手写信封照旧可用，能力没有任何损失）"
                );
                std::process::exit(0);
            }
            Ok(units::business::llm::api::ProbeOutcome::Unknown { detail }) => {
                println!("[探测] 模型 {}：无法判定（{}）", id, detail);
                println!("[探测] 登记处**没有改动**：请自行决定填 native 还是 envelope");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("[探测] 失败：{}", e);
                std::process::exit(1);
            }
        }
    }

    // 隐藏模式：探测发给供应商的**形状**——工具调用历史哪几种写法被接受、工具声明给法不同还调不调得动、
    // 不配对的历史收不收。它**不改任何登记处**（只有 --probe-tools 带写回策略）：结论是事实，采不采用由人定。
    if let Some(i) = args.iter().position(|a| a == "--probe-shape") {
        let Some(id) = args.get(i + 1) else {
            eprintln!("用法：solomni --probe-shape <模型 id>");
            std::process::exit(2);
        };
        match core.registry().probe_request_shape(id) {
            Ok(report) => {
                use units::business::llm::api::ShapeCheck as Check;
                println!("[形状探测] 模型 {}（只报事实，不改登记处）：", id);
                for s in &report.shapes {
                    // 第二判据的含义随判据组变，行话必须跟着变——把「收下了」说成「调得动」就是误导。
                    let verdict = match (s.accepted, s.second) {
                        (false, _) if s.check == Check::Pairing => "拒(配对)  ",
                        (false, _) if s.check == Check::Callable => "拒(声明)  ",
                        (false, _) => "被拒      ",
                        (true, None) if s.check == Check::Pairing => "收(只判收)",
                        (true, None) => "收        ",
                        (true, Some(true)) if s.check == Check::History => "收+读懂    ",
                        (true, Some(true)) if s.check == Check::Callable => "收+调得动  ",
                        (true, Some(true)) => "收+成立    ",
                        (true, Some(false)) if s.check == Check::History => "收未懂    ",
                        (true, Some(false)) if s.check == Check::Callable => "收+调不动  ",
                        (true, Some(false)) => "收+不成立  ",
                    };
                    println!("  {} {:<32} {}", verdict, s.name, s.detail);
                }
                let names = |want: fn(&units::business::llm::api::ShapeResult) -> bool| -> String {
                    let got: Vec<&str> = report
                        .shapes
                        .iter()
                        .filter(|s| want(s))
                        .map(|s| s.name.as_str())
                        .collect();
                    if got.is_empty() {
                        "（无）".to_string()
                    } else {
                        got.join(" / ")
                    }
                };
                println!("[形状探测] 端点收下的写法：{}", names(|s| s.accepted));
                println!(
                    "[形状探测] 历史类·真读进去了（回答带回本次编号）：{}",
                    names(|s| s.check == Check::History && s.second == Some(true))
                );
                println!(
                    "[形状探测] 声明类·拿得到结构化调用：{}",
                    names(|s| s.check == Check::Callable && s.second == Some(true))
                );
                println!(
                    "[形状探测] 声明类·调不动（端点收了，但没有指向目标工具的调用）：{}",
                    names(|s| s.check == Check::Callable && s.second == Some(false))
                );
                println!(
                    "[形状探测] 配对类·收下的（悬挂调用 / 孤儿结果）：{}",
                    names(|s| s.check == Check::Pairing && s.accepted)
                );
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("[形状探测] 失败：{}", e);
                std::process::exit(1);
            }
        }
    }

    // 视图盘记录：先清上一次崩溃 / 强杀留下的死登记——盘符映射是登录会话级的，进程死了也还在，
    // 所以死登记常见「映射还在、记录还在」；放在分配之前、不受开关影响，`SOLOMNI_VIEW_DRIVE=0` 时也要清。
    view_drive_sweep(&root);
    // 字母先定、产物后生：容器里生成的 venv / node_modules 会把 cwd 的盘符写进自己的文件，所以要早于任何产物定死；
    // 被别的程序占着时要人换一个；没有终端可问或用户放弃时本次按真实路径继续。
    let letter_ready = !runtime_needed || {
        let tty = kernel::api::tty::is_tty(kernel::api::tty::Stream::Stdin);
        let letter_env = std::env::var("SOLOMNI_VIEW_LETTER").ok();
        entry::startup::resolve_view_letter(
            &root,
            tty,
            letter_env.as_deref(),
            &mut prompt_in,
            &mut prompt_out,
        ) == entry::startup::ViewLetterOutcome::Continue
    };
    // 视图盘唯一的分配点：维护旗、探针与启动期早退都已返回；`std::process::exit` 不走 Drop，早分配必然泄漏盘符。
    // 一次性命令（`runtime: none`）不分配（跑完就退）；细节与逃生口见 `view_drive_begin`。
    drop(prompt_in);
    drop(prompt_out);
    let view_drive = runtime_needed && letter_ready && view_drive_begin(&root);
    let mut lease = ViewDriveLease {
        root: root.clone(),
        active: view_drive,
    };
    // 核心搬到它自己的执行线程：此后呈现层只持有**入站面**——拿不到核心本体，也拿不到任何核心锁。
    let handle = match units::business::runtime::api::Handle::spawn(core) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            if view_drive {
                view_drive_release(&root);
            }
            std::process::exit(1);
        }
    };
    let mut faces = Faces::from_handle(&handle);
    // 依赖补齐面：组合根注入（入站面默认未接入，这里换成真实现）。
    faces.provision = Arc::clone(&provision);
    faces.storage = Arc::clone(&storage);
    // 存储自动任务只服务会话与 Web：一次性命令跑完就退，没有要回收的东西。
    if runtime_needed {
        storage_service.start_auto();
    }
    // 基础工具链事实：Web 端横幅与 CLI 启动报告读同一份。
    faces.toolchains = units::business::system::api::toolchain_json(&base);
    // 外部工具现状：与自检同一份解析（设置登记 + 项目内补齐），配置页只读这一份。
    faces.vm_tools = entry::assembly::vm_tools_report_reader(&root, Arc::clone(&provision));

    // 启动拉起：把所有**已启用**的常驻服务拉起来（进程级租约），作为启动相的一步走步骤表；
    // 一次性命令不拉（它们不提供常驻服务），单步失败只记结论、不打断启动。
    let residents_step = units::pure::boot::api::run(vec![units::pure::boot::api::Step::new(
        units::pure::boot::api::Phase::Residents,
        "residents",
        || {
            if runtime_needed {
                for line in residents_boot.start_enabled() {
                    log.info("main::residents", &line);
                }
            }
            units::pure::boot::api::Status::Done
        },
    )]);
    if residents_step.has_problems() {
        log.warn("main::residents", &residents_step.problems());
    }

    // 工具级确认要有地方被作答：网页有裁决卡，CLI 在生成中就地按选项答——两边都接上了。
    handle.allow_tool_cards();
    // 启动目录当外部工作区：整趟只判一次，命令行的会话与转录中心里开的会话都用它。
    let startup = presentation::cli::startup_workspace(&faces, flags.no_workspace);
    // 命令行上点名了一条转录相命令或模块工具：与转录中心走同一处分派，跑完就退。
    if !flags.positionals.is_empty() {
        let opts = presentation::cli::shell::Opts {
            json: flags.json,
            help: flags.help,
            version: flags.version,
            interactive: false,
            web_port: flags.port.unwrap_or(presentation::web::DEFAULT_PORT),
            workspace: startup.workspace,
            workspace_skip: startup.skip,
            no_version_control: flags.no_version_control,
            sandbox: flags.sandbox.clone(),
        };
        let words: Vec<&str> = flags.positionals.iter().map(String::as_str).collect();
        let code = match presentation::cli::shell::run_words(&faces, &system, &words, &opts) {
            presentation::cli::shell::Outcome::Done(code) => code,
            presentation::cli::shell::Outcome::Web(port) => {
                entry::web::serve_web(
                    faces.clone(),
                    port,
                    &fence_report,
                    Some(Arc::clone(&authority)),
                );
                0
            }
            presentation::cli::shell::Outcome::Exit => 0,
        };
        lease.release_now();
        std::process::exit(code);
    }
    if web {
        entry::web::serve_web(
            faces,
            flags.port.unwrap_or(presentation::web::DEFAULT_PORT),
            &fence_report,
            Some(Arc::clone(&authority)),
        );
    } else {
        // CLI 里输入 web 可直接转入 Web，无需重启进程（入站面可克隆，两份呈现共用同一个核心）。
        // 在 Web 里按 Ctrl+C = **回到 CLI**（web::serve 收到中断就正常返回）；在 CLI 提示符下再按 = 退出。
        loop {
            match presentation::cli::run(
                faces.clone(),
                presentation::web::DEFAULT_PORT,
                flags.plain,
                !flags.no_anim,
                startup.clone(),
                flags.no_version_control,
                flags.sandbox.clone(),
                &system,
            ) {
                presentation::cli::CliExit::Exit => break,
                presentation::cli::CliExit::Web(port) => {
                    entry::web::serve_web(
                        faces.clone(),
                        port,
                        &fence_report,
                        Some(Arc::clone(&authority)),
                    );
                }
            }
        }
    }
    // 正常退出与 panic 展开都由 `lease` 的 Drop 注销本 pid 的登记；Ctrl+C / 关窗 / 注销 / 关机
    // 由分配时装上的控制台钩子先撤（见 `view_drive_begin`）；只有强杀来不及跑，残留交给下次启动清扫。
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
        drop(ViewDriveLease {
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
        assert!(!view_drive_begin(&root), "非 Windows 不分配盘符");
        view_drive_sweep(&root);
        view_drive_release(&root);
        assert!(
            units::business::viewdrive::api::view_codec().is_none(),
            "没有视图盘就没有编码器"
        );
    }
}
