//! 目的：装配主体——把端口接成入站面、把各单元接起来，产出启动尾部要消费的 Booted 与视图盘租约。
//! 管：各单元的端口选型、适配器构造与依赖顺序；唯一允许 new 具体适配器的地方。
//! 不管：参数解析（entry/args）、命令分派与主循环（entry/boot_tail）、业务用例。
//! 联动：入口 main 调用；契约见 docs/architecture.md 的「根」。

use crate::entry::assembly::ViewDriveLease;
use crate::presentation::faces::Faces;
use crate::units::business::catalog::packages::api::BaseFacts;
use crate::units::business::catalog::registry::api::Registry as _;
use std::sync::Arc;

/// 目的：连接被 agent 引用的事实端口（组合根实现；agents.yaml 归登记处，这里只调用其读面）。
struct AgentsUsingConnections {
    home: Arc<dyn crate::units::resource::home::api::Home>,
}

impl AgentsUsingConnections {
    fn new(home: Arc<dyn crate::units::resource::home::api::Home>) -> AgentsUsingConnections {
        AgentsUsingConnections { home }
    }
}

impl crate::units::business::residents::ports::ConnectionRefs for AgentsUsingConnections {
    fn agents_using(&self, connection: &str) -> Result<Vec<String>, String> {
        let store =
            crate::units::business::catalog::registry::detail::yaml_settings::YamlSettingsStore::new(
                Arc::clone(&self.home),
            );
        let settings = <crate::units::business::catalog::registry::detail::yaml_settings::YamlSettingsStore as crate::units::business::catalog::registry::ports::SettingsStore>::load(&store)?;
        Ok(settings
            .agents
            .iter()
            .filter(|(_, a)| a.connections.iter().any(|c| c == connection))
            .map(|(name, _)| name.clone())
            .collect())
    }
}

/// 目的：命令簿投影成的 op 书——入口分派、自洽检查与模块保留名都读它；命令簿由 `catalog` 从各单元显式聚合。
pub(crate) fn command_ops() -> &'static solomni_cli::OpBook {
    if let Err(e) = crate::presentation::cli::catalog::command_book() {
        eprintln!("[装配失败] 命令声明非法：{}", e);
        std::process::exit(1);
    }
    let ops = crate::presentation::cli::catalog::ops();
    let problems = ops.problems();
    if !problems.is_empty() {
        for problem in &problems {
            eprintln!("[装配失败] 命令声明不自洽：{}", problem);
        }
        std::process::exit(1);
    }
    ops
}

/// 目的：装配主体；失败按原语义就地报装配错误并退出，成功返回启动尾部要消费的 Booted 与租约。
#[allow(clippy::too_many_arguments)]
pub(crate) fn boot<'a, R: std::io::BufRead, W: std::io::Write>(
    root: std::path::PathBuf,
    base: &BaseFacts,
    flags: &'a crate::presentation::cli::argv::Flags,
    log: std::sync::Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    fence_cap: crate::kernel::detail::confine::Capability,
    book: std::sync::Arc<crate::kernel::detail::procs::ProcessBook>,
    active_log: Option<std::path::PathBuf>,
    home: &std::path::Path,
    mut prompt_in: &mut R,
    mut prompt_out: &mut W,
    args: &[String],
    line: &dyn Fn(&str),
) -> (crate::entry::boot_tail::Booted<'a>, ViewDriveLease) {
    let store = crate::entry::assembly::settings_store(&root);
    let sessions = crate::entry::assembly::sessions(&root);
    let history = crate::units::business::conversation::session::detail::fs_history::FsHistory::new(
        sessions.root(),
    );
    // 工作区台账在**自己的**目录下（data/workspaces），与会话记录（data/session）平级。
    let workspace_adapter = crate::units::business::workspace::detail::FsWorkspace::new(
        crate::units::pure::layout::api::workspaces(&root),
    );
    let work_state = workspace_adapter.work_state_dir();
    let work = solomni_work::WorkService::with_backend(Arc::new(
        solomni_work::LocalBackend::with_state_root(work_state),
    ));
    // 运行包能力：依赖文件夹 runtimes/（一个包 = 一个文件夹 + package.yaml）。
    let packages: Arc<dyn crate::units::business::catalog::packages::api::Packages + Send + Sync> =
        Arc::new(
            crate::units::business::catalog::packages::service::PackagesService::with_base(
                Arc::new(
                    crate::units::business::catalog::packages::detail::FsPackages::new(
                        crate::entry::assembly::content(&root).runtimes(),
                    ),
                ),
                base.clone(),
            ),
        );
    // 端点记忆：谁先通了就固定谁，后续会话不再反复探测候选。
    let memo = crate::units::business::llm::detail::endpoint::memo_new();
    // **llm 单元**：三个出站端口（通道工厂 / 模型目录 / 信封修复）只由它的 service 持有（R12）；
    // 别人（登记处、协调业务、协作会话）只拿它的 `api::Llm` 面。
    let gateway: Arc<dyn crate::units::business::llm::ports::ChatGateway + Send + Sync> =
        Arc::new(crate::units::business::llm::detail::HttpGateway::with_log(
            Arc::clone(&log),
            Arc::clone(&memo),
        ));
    let catalog: Arc<dyn crate::units::business::llm::ports::ModelCatalog + Send + Sync> = Arc::new(
        crate::units::business::llm::detail::HttpModelCatalog::with_log(
            Arc::clone(&log),
            Arc::clone(&memo),
        ),
    );
    let llm: Arc<dyn crate::units::business::llm::api::Llm + Send + Sync> =
        Arc::new(crate::units::business::llm::service::LlmService::new(
            gateway,
            catalog,
            Arc::new(crate::units::business::llm::detail::UnambiguousRepair),
        ));
    // 随包只读内容先装配好：内置 agent 预设与提示词册都从它读。
    let assets: std::sync::Arc<dyn crate::units::resource::assets::api::Assets> =
        std::sync::Arc::new(crate::units::resource::assets::service::AssetsService::new(
            &root,
            Box::new(crate::units::resource::assets::detail::FsAssetFs),
        ));
    let presets =
        match crate::units::business::catalog::registry::detail::yaml_presets::YamlPresets::new(
            std::sync::Arc::clone(&assets),
        )
        .load()
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[装配失败] {}", e);
                std::process::exit(1);
            }
        };
    // **登记处子业务**：四份 yaml 的状态与用例都在它里面（runtime 只按 `Registry` 用它，看不见字段）。
    let mut registry =
        match crate::units::business::catalog::registry::service::RegistryService::new(
            Arc::new(store),
            Arc::clone(&llm),
            Arc::clone(&log),
            presets,
        ) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[装配失败] {}", e);
                std::process::exit(1);
            }
        };
    registry.watch_home(crate::units::pure::layout::api::home(&root));
    // 本机 IO 并发配额：设置一读出来就装；保存设置时由核心热更新同一份。
    crate::kernel::api::admit::install(registry.app_settings().admission_limits());
    // 本机围栏能力与 Windows 容器授权：全局只保留「这台机器能装什么」。
    // 每条会话要什么由创建时选的执行环境策略决定（解析成 AccessPlan 落在会话 meta 里）。
    let sandbox_cfg = registry.app_settings().sandbox.clone();
    let fence_write_env = std::env::var("SOLOMNI_FENCE_WRITE")
        .ok()
        .filter(|v| v == "1" || v == "0");
    let mut authorized = crate::entry::startup::authorize(
        fence_write_env.as_deref(),
        sandbox_cfg.machine.windows.write_acl,
    );

    // 这一次调用要不要常驻运行时：判据只认命令声明里的 `runtime`（`各单元的 commands.yaml`）。
    // 分派与启动引导共用这一份判定：一次性命令不占视图盘、不起存储自动任务、不拉常驻服务，也不做首次授权问答。
    let runtime_needed = {
        let words: Vec<&str> = flags.positionals.iter().map(String::as_str).collect();
        crate::presentation::cli::shell::needs_runtime(&words, flags.help, flags.version)
    };

    let tty = crate::kernel::api::tty::is_tty(crate::kernel::api::tty::Stream::Stdin);
    // 首次启动的授权问答在装配层收口；提问用完就把 stdin 锁放掉，后面 CLI 还要从同一个 stdin 读命令。
    let just_authorized = crate::entry::assembly::authorize_fence(
        crate::entry::assembly::AuthorizeFacts {
            home,
            tty,
            env: fence_write_env.as_deref(),
            cap: &fence_cap,
            runtime_needed,
        },
        &mut registry,
        &mut authorized,
        &mut prompt_in,
        &mut prompt_out,
    );
    // 授权事实只构造一次：工具执行器、Web 状态页与设置联动读同一份，运行中开关都改它。
    let authority = Arc::new(crate::kernel::api::fence::FenceAuthority::new(
        authorized,
        fence_write_env.is_some(),
    ));
    let sandbox_mode = Arc::new(
        crate::kernel::api::fence::FenceMode::new(
            fence_cap.fs,
            fence_cap.net,
            fence_cap.tree,
            true,
        )
        .with_authority(Arc::clone(&authority)),
    );
    // 先报事实：本机能力 + 容器授权；缺什么由创建会话时的策略选择如实呈现。
    let fence_report = crate::entry::startup::report_fence(line, &fence_cap, authorized);

    crate::entry::assembly::after_authorize(
        &root,
        &authority,
        just_authorized,
        authorized,
        runtime_needed,
    );
    let prompt_source = crate::units::business::prompt::detail::yaml_prompts::YamlPrompts::new(
        std::sync::Arc::clone(&assets),
    );
    // **提示词单元**：册子只在这里装载一次、也只被它持有；runtime 与工具执行
    // （回执里的那些收尾标记）要的"段"都经它的入站面拿——不再各存一份拷贝。
    let prompt = match crate::units::business::prompt::service::load(&prompt_source) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // 工具执行：外层拉起的守门进程就是本程序自己（围栏在它里面装）。
    let tools = crate::kernel::detail::process::ProcTools::new(
        std::env::current_exe().unwrap_or_default(),
        root.clone(),
        crate::units::pure::layout::api::state(&root),
        crate::kernel::detail::process::AclStep::Machine(authority.flag()),
    )
    .with_mode(std::sync::Arc::clone(&sandbox_mode));
    let tools = tools.with_log(std::sync::Arc::clone(&log));
    // 内核的文件事务先装上跨进程锁的落点：各单元写盘时不必逐个穿这一层（显式传入仍优先）。
    crate::kernel::api::fs::install_lock_space(crate::kernel::api::fs::LockSpace::new(
        crate::units::pure::layout::api::locks(&root),
    ));
    // 执行与围栏端口由 host 策略与执行服务持有（R12）；命令声明由各单元的 commands.yaml 在装配期合成。
    let fence_host: Arc<dyn crate::kernel::ports::FenceHost + Send + Sync> =
        Arc::new(crate::kernel::detail::confine::FenceHostAdapter::new(
            root.clone(),
            crate::units::pure::layout::api::state(&root),
        ));
    let command_book = match crate::presentation::cli::catalog::command_book() {
        Ok(book) => Arc::new(book.clone()),
        Err(e) => {
            eprintln!("[装配失败] 命令声明非法：{}", e);
            std::process::exit(1);
        }
    };
    if command_book.toolbook().is_empty() {
        eprintln!("[装配失败] 工具总表里一个工具都没有（命令簿里的 human/agent 条目）");
        std::process::exit(1);
    }
    if !command_book.problems().is_empty() {
        eprintln!(
            "[装配失败] 命令总表不自洽：{}",
            command_book.problems().join("；")
        );
        std::process::exit(1);
    }
    let executor_svc = Arc::new(
        crate::units::business::sandbox::service::exec::ExecutorService::new(
            Arc::new(tools),
            Arc::clone(&fence_host),
        ),
    );
    let toolexec: Arc<dyn crate::units::business::sandbox::api::Executor + Send + Sync> =
        executor_svc;
    // 保留名由各布局所有者归还，装配期合成：清单校验归 modules，名字空间分属工作区 / 会话 / 模块资源。
    let mut module_reserved = crate::units::business::catalog::modules::api::reserved_names();
    module_reserved.extend(command_ops().ids());
    let source = crate::units::business::catalog::modules::detail::FsModules::new(
        crate::units::business::catalog::modules::api::source_dir(&root),
        crate::units::pure::tool_names::api::names(),
        module_reserved,
        crate::entry::assembly::content(&root),
    );
    // **模块子业务**：清单来源与启停覆盖落盘只由它的 service 持有（R12）；它是模块事实的唯一上游。
    let module_state = crate::units::business::catalog::modules::detail::YamlModuleState::new(
        crate::entry::assembly::home_docs(&root),
    );
    let module_trust = crate::units::business::catalog::modules::detail::YamlModuleTrust::new(
        crate::entry::assembly::home_docs(&root),
    );
    let modules: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync> =
        match crate::units::business::catalog::modules::service::ModulesService::new(
            Arc::new(source),
            Arc::new(module_state),
            Arc::new(module_trust),
            Arc::new(crate::units::business::catalog::modules::detail::FsConfigStore),
        ) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                eprintln!("[装配失败] {}", e);
                std::process::exit(1);
            }
        };

    // **虚拟机档单元**：运行包库来源、VM 引擎与共享后端这些出站端口只由它的 service 持有（R12）；用户共享后端按平台用户链装配，起 guest 时选。
    // copy 不在用户链；只有进程级开发/应急开关才补进持有列表（仍要显式候选）。
    let order = crate::units::business::vm::domain::exec::default_combos(std::env::consts::OS);
    let mut shares: Vec<Arc<dyn crate::units::business::vm::ports::ShareBackend + Send + Sync>> =
        Vec::new();
    for combo in order.iter().filter(|c| c.engine == "qemu") {
        let share: Arc<dyn crate::units::business::vm::ports::ShareBackend + Send + Sync> =
            match combo.share {
                "smb" => Arc::new(
                    crate::units::business::vm::detail::SmbShare::new()
                        .with_book(std::sync::Arc::clone(&book)),
                ),
                "virtiofs" => Arc::new(
                    crate::units::business::vm::detail::VirtioFsShare::new()
                        .with_book(std::sync::Arc::clone(&book)),
                ),
                "9p" => Arc::new(crate::units::business::vm::detail::NinePShare::new()),
                _ => continue,
            };
        if !shares.iter().any(|s| s.id() == share.id()) {
            shares.push(share);
        }
    }
    if crate::units::business::vm::api::copy_share_enabled() {
        shares.push(Arc::new(
            crate::units::business::vm::detail::CopyShare::new(),
        ));
        let note = format!(
            "{}={}：copy 共享仅用于开发/应急，性能不可用；本进程的 VM 会话会强制走它",
            crate::units::business::vm::api::COPY_SHARE_ENV,
            "copy"
        );
        log.warn("main::vm_share", &note);
    }
    let vm: Arc<dyn crate::units::business::vm::api::Vm + Send + Sync> =
        Arc::new(crate::units::business::vm::service::VmService::new(
            Arc::new(
                crate::units::business::vm::detail::QemuEngine::with_overlay_dir(
                    crate::units::resource::vmstore::api::paths(&root).overlays(),
                )
                .with_book(std::sync::Arc::clone(&book))
                .with_log(log.clone()),
            ),
            shares,
        ));

    // **工作区单元**：目录布局一个出站端口由它的 service 持有（R12）。
    let workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync> =
        Arc::new(
            crate::units::business::workspace::service::WorkspaceService::new(Arc::new(
                workspace_adapter,
            )),
        );
    // **版本单元**：版本库一个出站端口由它的 service 持有；"在哪儿"问工作区（versions → workspace）。
    let versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync> = Arc::new(
        crate::units::business::versions::service::VersionService::new(
            Arc::clone(&workspace),
            work,
            Arc::new(crate::units::business::versions::detail::FsWorkAux::new()),
        ),
    );

    // **隐秘字段子业务**：值只落 data/.home/secrets.yaml；加载失败 = 装配失败（不静默空表）。
    let secrets = match crate::entry::assembly::secrets(&root, Arc::clone(&modules)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // 登记处与 secrets 是同一 catalog 子业务：secrets 装配后把同一份面挂上，provider 通道现取 key。
    registry.attach_secrets(Arc::clone(&secrets));

    // **常驻服务单元**：真实协议适配器（MCP stdio 走守门进程的长驻会话）+ 模块入站面 + 隐秘字段面 + 操作信任落盘。
    let service_trust = Arc::new(
        crate::units::business::residents::detail::YamlServiceTrust::new(
            crate::entry::assembly::home_docs(&root),
        ),
    );
    let mcp_adapter = Arc::new(crate::units::business::residents::detail::McpAdapter::new(
        Arc::new(
            crate::kernel::detail::ServiceProcesses::new(
                std::env::current_exe().unwrap_or_default(),
                root.clone(),
                crate::units::pure::layout::api::state(&root),
                authority.flag(),
                std::sync::Arc::clone(&book),
            )
            .with_mode(std::sync::Arc::clone(&sandbox_mode))
            .with_log(std::sync::Arc::clone(&log)),
        ),
        std::sync::Arc::clone(&log),
    ));
    let connection_adapter: Arc<
        dyn crate::units::business::residents::ports::ConnectionAdapter + Send + Sync,
    > = mcp_adapter.clone();
    let residents: Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync> =
        match crate::entry::assembly::residents(
            vec![
                mcp_adapter
                    as Arc<
                        dyn crate::units::business::residents::ports::ServiceAdapter + Send + Sync,
                    >,
            ],
            Arc::clone(&modules),
            Arc::clone(&secrets),
            Arc::clone(&fence_host),
            service_trust,
        ) {
            Ok(r) => {
                let r = r
                    .with_host_runtime(
                        Arc::clone(&packages),
                        Arc::new(crate::kernel::detail::HostProbeAdapter),
                    )
                    .with_log(Arc::clone(&log));
                let connections = crate::units::business::residents::detail::YamlConnections::new(
                    crate::entry::assembly::home_docs(&root),
                );
                match r.with_connections(
                    Arc::new(connections),
                    connection_adapter,
                    Arc::new(AgentsUsingConnections::new(
                        crate::entry::assembly::home_docs(&root),
                    )),
                ) {
                    Ok(r) => Arc::new(r),
                    Err(e) => {
                        eprintln!("[装配失败] {}", e);
                        std::process::exit(1);
                    }
                }
            }
            Err(e) => {
                eprintln!("[装配失败] {}", e);
                std::process::exit(1);
            }
        };

    // 依赖补齐面先建出来：runtime 的核心（选虚拟根要读清单）与呈现层（setup 路由）各持同一份。
    let provision: Arc<dyn crate::units::business::provision::api::Provision + Send + Sync> =
        Arc::new(crate::entry::assembly::provision(&root));
    // **存储空间**：回收策略来自 settings；构建与呈现层共用同一份。
    // 装配与探针同一份（crate::entry::assembly），真日志端口与正在写的日志由这里注入。
    let storage_service = Arc::new(crate::entry::assembly::storage(
        &root,
        Arc::clone(&provision),
        crate::units::business::maintenance::storage::api::StoragePolicy::from(
            &registry.app_settings().storage,
        ),
        std::sync::Arc::clone(&log),
        active_log,
    ));
    let storage: Arc<dyn crate::units::business::maintenance::storage::api::Storage + Send + Sync> =
        storage_service.clone();
    // **构建子业务**：创建会话前补编模块产物（本机档宿主、虚拟机档 guest）；执行器与 `--build` 同一条路——
    // **不申请容器身份**（构建是系统动作）：AppContainer 的临时目录写不了文件；可达范围仍由围栏规格给出。
    let build_runner = match crate::entry::assembly::build_runner(&root) {
        Ok(runner) => runner,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            std::process::exit(1);
        }
    };
    // 项目内基础工具链的只读安装根：构建与 shell 共用同一份（不按 agent 重复注入）。
    let base_roots = crate::entry::toolchains::active_roots(&root);
    // 构建的三个端口各一个适配器：源指纹与构建状态共用一份本机档（BuildStore），缓存卷落盘（CacheOnDisk）。
    let build_store = Arc::new(
        crate::units::business::maintenance::builds::detail::fingerprint::BuildStore::new(
            root.clone(),
        ),
    );
    let builds: Arc<dyn crate::units::business::maintenance::builds::api::Builds + Send + Sync> =
        Arc::new(
            crate::units::business::maintenance::builds::service::BuildsService::new(
                root.clone(),
                Arc::clone(&packages),
                Arc::clone(&vm),
                Arc::clone(&provision),
                Arc::clone(&storage),
                build_store.clone(),
                build_store.clone(),
                Arc::new(
                    crate::units::business::maintenance::builds::detail::cache::CacheOnDisk::new(
                        root.clone(),
                    ),
                ),
                Arc::new(build_runner),
                Arc::new(crate::units::business::sandbox::service::fence::ToolFenceGate),
                Arc::clone(&fence_host),
                Arc::new(crate::kernel::detail::HostProbeAdapter),
                std::sync::Arc::clone(&log),
                base_roots.clone(),
            ),
        );
    // **工作台策略表**：独立工作树（主副本只读、共享区动作走 work_*）与共享工作树（自动提交 main）两个策略；
    // 会话按自己的 `worktree` 开关取对应策略，工作区不保存策略。
    let bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies> =
        Arc::new(crate::units::business::workbench::api::Policies::new(vec![
            crate::units::business::versions::api::versioned_policy(Arc::clone(&versions)),
            crate::units::business::versions::api::shared_policy(Arc::clone(&versions)),
        ]));
    // **系统维护面**：启动相命令（`--doctor` / `--gc` / `--provision` …）在转录中心里也跑同一条执行路径——
    // 复用这里已经装好的端口：存储的后台作业状态在实例里，另装一套会让两边互相看不见。
    let system = match crate::entry::assembly::system_with(
        &root,
        base,
        crate::entry::assembly::SystemPorts {
            storage: Arc::clone(&storage),
            provision: Arc::clone(&provision),
            builds: Arc::clone(&builds),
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
    let vm_tools = crate::entry::assembly::vm_tools_reader(&root, Arc::clone(&provision));
    let policies = crate::units::business::sandbox::api::SandboxPolicies::new(vec![
        crate::units::business::sandbox::api::host_policy(
            toolexec.clone(),
            Arc::clone(&sandbox_mode),
        ),
        crate::units::business::sandbox::api::none_policy(toolexec.clone()),
        crate::units::business::vm::api::vm_policy(
            root.clone(),
            Arc::new(crate::kernel::detail::HostProbeAdapter),
            Arc::clone(&vm),
            vm_tools,
            Some(crate::units::business::provision::api::fixer(Arc::clone(
                &provision,
            ))),
        ),
    ]);
    // 启动时要按有效启停拉起常驻服务：留一份手柄（进程级租约，不属于任何会话）。
    let residents_boot = Arc::clone(&residents);
    let context: Arc<dyn crate::units::business::context::api::Context> = Arc::new(
        crate::units::business::context::service::ContextService::new(Arc::new(
            crate::units::business::context::detail::content::FsContentReader,
        )),
    );
    // 运行包安装面：内容盘主人 + 复用的下载/解包；包语义与占用判定在 runtime 用例。
    let content_install: Arc<
        dyn crate::units::resource::content::api::ContentInstall + Send + Sync,
    > = Arc::new(
        crate::units::resource::content::service::ContentService::new(
            &root,
            Box::new(crate::units::resource::content::detail::FsContentFs),
        )
        .with_download(crate::entry::assembly::download()),
    );
    let package_history: Arc<dyn crate::units::business::turn_state::api::History + Send + Sync> =
        Arc::new(
            crate::units::business::conversation::session::service::SessionService::new(Arc::new(
                crate::units::business::conversation::session::detail::fs_history::FsHistory::new(
                    crate::units::pure::layout::api::session(&root),
                ),
            )),
        );
    let runtime_packages: Arc<
        dyn crate::units::business::runtime::api::RuntimePackageOps + Send + Sync,
    > = Arc::new(
        crate::units::business::runtime::service::packages::RuntimePackageService::new(
            crate::units::business::runtime::service::packages::RuntimePackageDeps {
                install: Arc::clone(&content_install),
                packages: Arc::clone(&packages),
                modules: Arc::clone(&modules),
                history: package_history,
                residents: Arc::clone(&residents),
            },
        ),
    );
    let mut core = crate::units::business::runtime::service::Core::new(
        root.clone(),
        Box::new(registry),
        Arc::new(
            crate::units::business::conversation::session::service::SessionService::new(Arc::new(
                history,
            )),
        ),
        workspace,
        versions,
        Arc::clone(&vm),
        policies,
        bench_policies,
        context,
        Arc::clone(&packages),
        Arc::clone(&provision),
        Arc::clone(&modules),
        Arc::clone(&builds),
        Arc::clone(&llm),
        toolexec,
        prompt,
        Arc::clone(&command_book),
        std::sync::Arc::clone(&log),
        Arc::new(crate::kernel::detail::HostProbeAdapter),
        residents,
        secrets,
    )
    .with_base_roots(base_roots)
    .with_fence_authority(
        Arc::clone(&authority),
        Some(Arc::new({
            let root = root.clone();
            move || crate::entry::portable::ensure_machine(&root)
        })),
    );

    // 隐藏模式：实测一条通道支不支持原生工具调用，并把确定结论写回 models.yaml（要真实网络）。
    if let Some(i) = args.iter().position(|a| a == "--probe-tools") {
        let Some(id) = args.get(i + 1) else {
            eprintln!("用法：solomni --probe-tools <模型 id>");
            std::process::exit(2);
        };
        let version = core.registry().version();
        match core.registry_mut().probe_model_tools(version, id) {
            Ok(crate::units::business::llm::api::ProbeOutcome::Supported { detail }) => {
                println!("[探测] 模型 {}：支持原生工具调用（{}）", id, detail);
                println!("[探测] 已把 models.yaml 的 tools 写成 native");
                std::process::exit(0);
            }
            Ok(crate::units::business::llm::api::ProbeOutcome::Unsupported { detail }) => {
                println!("[探测] 模型 {}：**不支持**原生工具调用（{}）", id, detail);
                println!(
                    "[探测] 已把 models.yaml 的 tools 写成 envelope（手写信封照旧可用，能力没有任何损失）"
                );
                std::process::exit(0);
            }
            Ok(crate::units::business::llm::api::ProbeOutcome::Unknown { detail }) => {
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
                use crate::units::business::llm::api::ShapeCheck as Check;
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
                let names =
                    |want: fn(&crate::units::business::llm::api::ShapeResult) -> bool| -> String {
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
    crate::entry::assembly::view_drive_sweep(&root);
    // 字母先定、产物后生：容器里生成的 venv / node_modules 会把 cwd 的盘符写进自己的文件，所以要早于任何产物定死；
    // 被别的程序占着时要人换一个；没有终端可问或用户放弃时本次按真实路径继续。
    let letter_ready = !runtime_needed || {
        let tty = crate::kernel::api::tty::is_tty(crate::kernel::api::tty::Stream::Stdin);
        let letter_env = std::env::var("SOLOMNI_VIEW_LETTER").ok();
        crate::entry::startup::resolve_view_letter(
            &root,
            tty,
            letter_env.as_deref(),
            &mut prompt_in,
            &mut prompt_out,
        ) == crate::entry::startup::ViewLetterOutcome::Continue
    };
    // 视图盘唯一的分配点：维护旗、探针与启动期早退都已返回；`std::process::exit` 不走 Drop，早分配必然泄漏盘符。
    // 一次性命令（`runtime: none`）不分配（跑完就退）；细节与逃生口见 `view_drive_begin`。
    let view_drive =
        runtime_needed && letter_ready && crate::entry::assembly::view_drive_begin(&root);
    let lease = crate::entry::assembly::ViewDriveLease {
        root: root.clone(),
        active: view_drive,
    };
    // 核心搬到它自己的执行线程：此后呈现层只持有**入站面**——拿不到核心本体，也拿不到任何核心锁。
    let handle = match crate::units::business::runtime::api::Handle::spawn(core) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[装配失败] {}", e);
            if view_drive {
                crate::entry::assembly::view_drive_release(&root);
            }
            std::process::exit(1);
        }
    };
    let mut faces = Faces::from_handle(&handle);
    // 依赖补齐面：组合根注入（入站面默认未接入，这里换成真实现）。
    faces.provision = Arc::clone(&provision);
    faces.storage = Arc::clone(&storage);
    faces.runtime_packages = runtime_packages;
    // 托管终端：组合根注入（PTY 会话 + 输出缓冲，持同一份进程台账）；Web/CLI/桌面经 TerminalOps 用。
    faces.terminal = crate::entry::assembly::terminal(Arc::clone(&book));
    // 存储自动任务只服务会话与 Web：一次性命令跑完就退，没有要回收的东西。
    if runtime_needed {
        storage_service.start_auto();
        // 会话 work 的受控端点：常驻扫描版本化沙箱，沙箱里的独立 `solomni work` 经它访问宿主。
        crate::entry::work_endpoint::start(
            root.clone(),
            handle.clone(),
            std::sync::Arc::clone(&log),
        );
    }
    // 基础工具链事实：Web 端横幅与 CLI 启动报告读同一份。
    faces.toolchains = crate::units::business::system::api::toolchain_json(base);
    // 外部工具现状：与自检同一份解析（设置登记 + 项目内补齐），配置页只读这一份。
    faces.vm_tools = crate::entry::assembly::vm_tools_report_reader(&root, Arc::clone(&provision));

    let booted = crate::entry::boot_tail::Booted {
        faces,
        system,
        handle,
        authority,
        fence_report,
        flags,
        log,
        residents: residents_boot,
        runtime_needed,
    };
    (booted, lease)
}
