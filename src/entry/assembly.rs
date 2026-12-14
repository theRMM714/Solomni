//! 目的：组合根的共用装配——把产品根变成入站面，供启动程序、探针与用例复用。
//! 管：各单元的端口选型、适配器构造与依赖顺序；同一份入站面只在这里装一次。
//! 不管：业务用例、参数解析、回执打印（在 main / presentation/cli/boot.rs）；任何业务语义。
//! 联动：消费者是 `src/main.rs`、`src/presentation/cli/boot.rs` 与测试；契约见 ARCHITECTURE.md 的「根」。

use crate::units::pure::layout::api as layout;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::units::business::catalog::packages::api::BaseFacts;
use crate::units::business::maintenance::builds::service::BuildsService;
use crate::units::business::maintenance::storage::api::StoragePolicy;
use crate::units::business::maintenance::storage::service::StorageService;
use crate::units::business::provision::api::Provision;
use crate::units::business::provision::detail::fetch::HttpFetch;
use crate::units::business::provision::detail::guest_image::Ext4Images;
use crate::units::business::provision::detail::host::RealHost;
use crate::units::business::provision::detail::install::HostInstallers;
use crate::units::business::provision::detail::ledger::FileLedger;
use crate::units::business::provision::detail::procs::BookProcs;
use crate::units::business::provision::ports::Fetcher;
use crate::units::business::provision::service::{ProvisionDeps, ProvisionService};
use crate::units::business::system::api::FencePolicy;
use crate::units::business::system::service::{SystemDeps, SystemService};
use crate::units::business::vm::api::Vm;

/// 目的：一次性取数适配器——补齐与探针共用同一组超时（连接 15s，整体 7200s）。
fn fetch() -> Arc<dyn Fetcher> {
    Arc::new(HttpFetch::new(15, 7200))
}

/// 目的：补齐单元的端口组合——根只给产品根与取数端口，其余适配器在这里落成。
fn provision_deps(root: &Path, fetch: Arc<dyn Fetcher>) -> ProvisionDeps {
    ProvisionDeps {
        host: Arc::new(RealHost),
        ledger: Arc::new(FileLedger::new(root)),
        installers: Arc::new(HostInstallers),
        images: Arc::new(Ext4Images::new(root, Arc::clone(&fetch))),
        procs: Arc::new(BookProcs::new(root)),
        fetch,
        probe: Arc::new(crate::kernel::detail::host_probe::HostProbeAdapter),
    }
}

/// 目的：不带 vm 的补齐入站面（只查状态、只装不需要 guest 的条目）。
/// 约束：guest-runtime 会被如实拒绝；需要时用 `provision_with_vm`。
pub(crate) fn provision(root: &Path) -> ProvisionService {
    ProvisionService::new(root, provision_deps(root, fetch()))
}

/// 目的：带 vm 的补齐入站面；guest-runtime 编排需要它。
pub(crate) fn provision_with_vm(root: &Path, vm: Arc<dyn Vm + Send + Sync>) -> ProvisionService {
    ProvisionService::with_vm(root, provision_deps(root, fetch()), vm)
}

/// 目的：带供给 vm 的补齐入站面——vm 只持内部 `none` 共享档，进程台账按产品根现场打开。
pub(crate) fn provision_with_guest_vm(root: &Path) -> ProvisionService {
    provision_with_vm(
        root,
        provision_vm(crate::kernel::detail::procs::ProcessBook::open(
            &layout::state(root),
        )),
    )
}

/// 目的：供给编排专用的 vm 入站面：只持内部 `none` 共享档（只经 QGA，不挂载、不建可写层）。
/// 约束：与会话 vm 分开装配——`none` 不进用户候选链，避免 `clients` 为空的 guest 被静默当成无共享。
pub(crate) fn provision_vm(
    book: Arc<crate::kernel::detail::procs::ProcessBook>,
) -> Arc<dyn Vm + Send + Sync> {
    provision_vm_with(Arc::new(
        crate::units::business::vm::detail::QemuEngine::new().with_book(book),
    ))
}

/// 目的：同上，但允许注入引擎替身（回归测试用）；生产入口只用 `provision_vm`。
pub(crate) fn provision_vm_with(
    engine: Arc<dyn crate::units::business::vm::ports::VmEngine + Send + Sync>,
) -> Arc<dyn Vm + Send + Sync> {
    Arc::new(crate::units::business::vm::service::VmService::new(
        engine,
        vec![Arc::new(
            crate::units::business::vm::detail::NoneShare::new(),
        )],
    ))
}

/// 目的：登记处读写面（`data/.home` 这块盘归 `home` 单元）——组合根只装一次，登记处 / 隐秘字段 / 模块覆盖共用。
pub(crate) fn home_docs(
    root: &Path,
) -> Arc<dyn crate::units::resource::home::api::Home + Send + Sync> {
    Arc::new(crate::units::resource::home::service::HomeService::new(
        Box::new(crate::units::resource::home::detail::FsHome::new(
            layout::home(root),
        )),
    ))
}

/// 目的：会话盘面（`data/session` 这块盘归 `sessions` 单元）——组合根只在这里装一次，转录与共享区适配器都从它取根。
pub(crate) fn sessions(
    root: &Path,
) -> Arc<dyn crate::units::resource::sessions::api::Sessions + Send + Sync> {
    Arc::new(
        crate::units::resource::sessions::service::SessionsService::new(
            layout::session(root),
            Box::new(crate::units::resource::sessions::detail::FsSessionDirs::new()),
        ),
    )
}

/// 目的：内容盘（`data/modules` 与 `data/runtimes` 归 `content` 单元）——组合根只在这里装一次。
pub(crate) fn content(
    root: &Path,
) -> Arc<dyn crate::units::resource::content::api::Content + Send + Sync> {
    Arc::new(
        crate::units::resource::content::service::ContentService::new(
            root,
            Box::new(crate::units::resource::content::detail::FsContentFs),
        ),
    )
}

/// 目的：按 settings.yaml 取存储策略；读不到用默认。
fn storage_policy(root: &Path) -> StoragePolicy {
    read_settings(root)
        .map(|a| StoragePolicy::from(&a.storage))
        .unwrap_or_default()
}

/// 目的：读一份基本设置（读不到 / 非法 = None）——读经 `home` 单元，组合根不自己碰文件。
fn read_settings(
    root: &Path,
) -> Option<crate::units::business::catalog::registry::api::AppSettings> {
    let text = home_docs(root)
        .read(crate::units::resource::home::api::Doc::Settings)
        .ok()??;
    yaml_serde::from_str(&text).ok()
}

/// 目的：四份登记处 yaml 的读取面——组合根按产品根装，启动与排障都走这一份。
pub(crate) fn settings_store(
    root: &Path,
) -> crate::units::business::catalog::registry::detail::yaml_settings::YamlSettingsStore {
    crate::units::business::catalog::registry::detail::yaml_settings::YamlSettingsStore::new(
        home_docs(root),
    )
}

/// 目的：用给定补齐面装一份存储子业务（不另装核心）。
/// 参数：`log` = 日志端口；`active_log` = 当前进程正在写的日志路径（没有就 None），盘点时标为受保护。
pub(crate) fn storage(
    root: &Path,
    provision: Arc<dyn Provision + Send + Sync>,
    policy: StoragePolicy,
    log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    active_log: Option<PathBuf>,
) -> StorageService {
    StorageService::new(
        provision,
        Arc::new(
            crate::units::business::maintenance::storage::detail::survey::DiskSurvey::new(
                root.to_path_buf(),
                active_log,
            ),
        ),
        Arc::new(
            crate::units::business::maintenance::storage::detail::reclaim::DiskReclaim::new(
                root.to_path_buf(),
            ),
        ),
        Arc::new(
            crate::units::business::maintenance::storage::detail::guests::ProcessGuests::new(root),
        ),
        log,
        policy,
    )
}

/// 目的：虚拟机档构建用的 vm 入站面：**只持挂载式**共享档（virtiofs / 9p / smb）。
/// 约束：模块目录是读写挂进去的，产物才能落回宿主那份——构建只持挂载式用户档；
///   `copy` 是开发/应急通道，不装配；`none` 只给供给编排。
pub(crate) fn build_vm(root: &Path) -> Arc<dyn Vm + Send + Sync> {
    let shares: Vec<Arc<dyn crate::units::business::vm::ports::ShareBackend + Send + Sync>> = {
        let book = crate::kernel::detail::procs::ProcessBook::open(&layout::state(root));
        vec![
            Arc::new(
                crate::units::business::vm::detail::VirtioFsShare::new()
                    .with_book(Arc::clone(&book)),
            ),
            Arc::new(crate::units::business::vm::detail::NinePShare::new()),
            Arc::new(crate::units::business::vm::detail::SmbShare::new().with_book(book)),
        ]
    };
    Arc::new(crate::units::business::vm::service::VmService::new(
        Arc::new(
            crate::units::business::vm::detail::QemuEngine::with_overlay_dir(
                crate::units::resource::vmstore::api::paths(root).overlays(),
            ),
        ),
        shares,
    ))
}

/// 目的：构建用的执行器——与外层工具执行同一套守门进程机制（围栏在它里面装）。
/// 约束：构建**不参与**授权写 ACL 这一步（`AclStep::NotApplicable`）：它永不装容器围栏，
///   拿「未授权的开关」冒充会让 prepare 误报用户没授权。
pub(crate) fn build_runner(
    root: &Path,
) -> Result<crate::kernel::detail::process::ProcTools, String> {
    Ok(crate::kernel::detail::process::ProcTools::new(
        std::env::current_exe().unwrap_or_default(),
        root.to_path_buf(),
        layout::state(root),
        crate::kernel::detail::process::AclStep::NotApplicable,
    ))
}

/// 目的：命令行构建用的入站面——包库、虚拟机、补齐、执行器与基础工具链安装根按产品根现场装配。
pub(crate) fn build_service(root: &Path) -> Result<BuildsService, String> {
    let packages: Arc<dyn crate::units::business::catalog::packages::api::Packages + Send + Sync> =
        Arc::new(
            crate::units::business::catalog::packages::service::PackagesService::with_base(
                Arc::new(
                    crate::units::business::catalog::packages::detail::FsPackages::new(
                        content(root).runtimes(),
                    ),
                ),
                crate::entry::toolchains::base_facts(root),
            ),
        );
    let provision: Arc<dyn Provision + Send + Sync> = Arc::new(provision(root));
    let storage: Arc<dyn crate::units::business::maintenance::storage::api::Storage + Send + Sync> =
        Arc::new(storage(
            root,
            Arc::clone(&provision),
            StoragePolicy::default(),
            Arc::new(crate::kernel::ports::NoopLog),
            None,
        ));
    let runner: Arc<dyn crate::kernel::ports::ProcessRunner + Send + Sync> =
        Arc::new(build_runner(root)?);
    let store = Arc::new(
        crate::units::business::maintenance::builds::detail::fingerprint::BuildStore::new(
            root.to_path_buf(),
        ),
    );
    Ok(BuildsService::new(
        root.to_path_buf(),
        packages,
        build_vm(root),
        provision,
        storage,
        store.clone(),
        store,
        Arc::new(
            crate::units::business::maintenance::builds::detail::cache::CacheOnDisk::new(
                root.to_path_buf(),
            ),
        ),
        runner,
        Arc::new(crate::units::business::tools::service::fence::ToolFenceGate),
        Arc::new(crate::kernel::detail::confine::FenceHostAdapter::new(
            root.to_path_buf(),
            layout::state(root),
        )),
        Arc::new(crate::kernel::detail::host_probe::HostProbeAdapter),
        Arc::new(crate::kernel::ports::NoopLog),
        crate::entry::toolchains::active_roots(root),
    ))
}
/// 目的：隐秘字段入站面的装配：清单事实 + 值存储端口；加载失败如实拒绝（不静默空表）。
/// 约束：值只经存储端口落盘；本函数不读环境变量、不碰命令行、不拼错误文案。
pub(crate) fn secrets_with(
    modules: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
    store: Arc<dyn crate::units::business::catalog::secrets::ports::SecretStore + Send + Sync>,
) -> Result<Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>, String>
{
    Ok(Arc::new(
        crate::units::business::catalog::secrets::service::SecretsService::new(modules, store)?,
    ))
}

/// 目的：隐秘字段入站面（加密 vault 落 `.home/secrets.vault`）——主程序用它，路径与 keychain 身份只在这里定一次。
pub(crate) fn secrets(
    root: &Path,
    modules: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
) -> Result<Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>, String>
{
    // keychain 账号按产品根派生：同一安装取同一把 KEK；换安装路径时走恢复口令，不静默换 key。
    let fingerprint = crate::kernel::api::hash::content_hash(root.to_string_lossy().as_bytes());
    let account = format!("vault-{}", &fingerprint[..16]);
    let source = Arc::new(
        crate::units::business::catalog::secrets::detail::OsKeyring::new("solomni.vault", account),
    );
    secrets_with(
        modules,
        Arc::new(
            crate::units::business::catalog::secrets::detail::VaultStore::new(
                home_docs(root),
                source,
            ),
        ),
    )
}

/// 目的：常驻服务入站面的装配：适配器注册表 + 模块清单 + 隐秘字段面；生命周期与协议全在该单元内。
/// 约束：协议适配器只由组合根构造（核心不认识任何协议）；网络开关与运行包事实由调用方用它的 `with_*` 补。
pub(crate) fn residents(
    adapters: Vec<Arc<dyn crate::units::business::residents::ports::ServiceAdapter + Send + Sync>>,
    modules: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
    secrets: Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>,
) -> crate::units::business::residents::service::ResidentsService {
    crate::units::business::residents::service::ResidentsService::new(adapters, modules, secrets)
}

/// 目的：托管终端入站面的装配：进程台账 + PTY 会话管理；生命周期在该单元内。
pub(crate) fn terminal(
    book: Arc<crate::kernel::detail::procs::ProcessBook>,
) -> Arc<dyn crate::units::business::terminal::api::TerminalOps + Send + Sync> {
    Arc::new(crate::units::business::terminal::service::TerminalService::new(book))
}

/// 目的：系统维护入站面的端口：组合根里已经装好的同一份实例，启动相命令直接复用。
/// 约束：一处进程只要一套存储 / 补齐 / 构建——另装一套会让后台作业与日志互相看不见。
pub(crate) struct SystemPorts {
    pub storage: Arc<dyn crate::units::business::maintenance::storage::api::Storage + Send + Sync>,
    pub provision: Arc<dyn Provision + Send + Sync>,
    pub builds: Arc<dyn crate::units::business::maintenance::builds::api::Builds + Send + Sync>,
    pub versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync>,
    pub workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
    pub bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies>,
    pub modules: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
}

/// 目的：启动相命令用的系统维护入站面——存储 / 补齐 / 构建 / 工作区 / 模块与工具链事实按产品根现场装。
/// 约束：只在这里装一次；单元自己不构造别的单元的适配器（依赖由本函数注入）。
pub(crate) fn system(root: &Path, base: &BaseFacts) -> Result<SystemService, String> {
    let provision: Arc<dyn Provision + Send + Sync> = Arc::new(provision_with_guest_vm(root));
    let storage: Arc<dyn crate::units::business::maintenance::storage::api::Storage + Send + Sync> =
        Arc::new(storage(
            root,
            Arc::clone(&provision),
            storage_policy(root),
            Arc::new(crate::kernel::ports::NoopLog),
            None,
        ));
    let builds: Arc<dyn crate::units::business::maintenance::builds::api::Builds + Send + Sync> =
        Arc::new(build_service(root)?);
    let workspace: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync> =
        Arc::new(
            crate::units::business::workspace::service::WorkspaceService::new(Arc::new(
                crate::units::business::workspace::detail::fs_workspace::FsWorkspace::new(
                    crate::units::pure::layout::api::workspaces(root),
                ),
            )),
        );
    let versions: Arc<dyn crate::units::business::versions::api::Versions + Send + Sync> = Arc::new(
        crate::units::business::versions::service::VersionService::new(
            Arc::clone(&workspace),
            Arc::new(crate::units::business::versions::detail::fs_workstore::FsWorkStore::new()),
        ),
    );
    let bench_policies: Arc<dyn crate::units::business::workbench::api::BenchPolicies> =
        Arc::new(crate::units::business::workbench::api::Policies::new(vec![
            crate::units::business::versions::api::versioned_policy(Arc::clone(&versions)),
            crate::units::business::workspace::api::plain_policy(),
        ]));
    let modules: Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync> =
        Arc::new(
            crate::units::business::catalog::modules::service::ModulesService::new(
                Arc::new(
                    crate::units::business::catalog::modules::detail::FsModules::new(
                        crate::units::business::catalog::modules::api::source_dir(root),
                        crate::units::pure::tool_names::api::names(),
                        // 启动相没有工具单元可问：命令词直接取编译进来的命令表投影；
                        // 名字表的 modules 块由核心装配在装载工具单元后再并入（启动相不派发模块动作）。
                        crate::units::business::tools::api::CommandBook::builtin()
                            .map(|b| {
                                crate::units::business::tools::api::OpBook::from_commands(b).ids()
                            })
                            .unwrap_or_default(),
                        content(root),
                    ),
                ),
                Arc::new(
                    crate::units::business::catalog::modules::detail::YamlModuleState::new(
                        home_docs(root),
                    ),
                ),
                Arc::new(
                    crate::units::business::catalog::modules::detail::YamlModuleTrust::new(
                        home_docs(root),
                    ),
                ),
                Arc::new(crate::units::business::catalog::modules::detail::FsConfigStore),
            )
            .map_err(|e| format!("模块清单装配失败：{}", e))?,
        );
    system_with(
        root,
        base,
        SystemPorts {
            storage,
            provision,
            builds,
            versions,
            workspace,
            bench_policies,
            modules,
        },
    )
}

/// 目的：预授成功后把"允许写 ACL"记进设置——只改 `sandbox.machine.windows.write_acl` 一项，走登记处同一套写盘。
struct WriteAclPolicy {
    root: PathBuf,
}

impl FencePolicy for WriteAclPolicy {
    fn record_authorization(&self) -> Result<String, String> {
        crate::units::business::catalog::registry::service::grant_write_acl(&settings_store(
            &self.root,
        ))?;
        Ok("sandbox.machine.windows.write_acl = true（已记进设置）".to_string())
    }
}

/// 目的：把设置写入面接到便携维护端口上：`--setup fence` 预授成功后顺带记下授权。
pub(crate) fn write_acl_policy(root: &Path) -> Arc<dyn FencePolicy> {
    Arc::new(WriteAclPolicy {
        root: root.to_path_buf(),
    })
}

/// 目的：虚拟机档两件外部工具的位置事实——设置里那几个登记值 + 项目内补齐的那份，每次现算。
/// 约束：自检与界面都经这里取，不各自读设置、不各自拼路径（补完立刻可见，没有"装完还得重启"）。
pub(crate) fn vm_tools_reader(
    root: &Path,
    provision: Arc<dyn Provision + Send + Sync>,
) -> Arc<dyn Fn() -> crate::units::business::vm::api::VmTools + Send + Sync> {
    let root = root.to_path_buf();
    Arc::new(move || {
        let app = read_settings(&root).unwrap_or_default();
        crate::units::business::provision::api::vm_tools(
            provision.as_ref(),
            std::env::consts::OS,
            &app.qemu_path,
            &app.virtiofsd_path,
            &app.smbd_path,
        )
    })
}

/// 目的：外部工具的现状报表（界面"外部工具"一节读它）：与 `vm_tools_reader` 同一份位置事实，再加上可用性。
pub(crate) fn vm_tools_report_reader(
    root: &Path,
    provision: Arc<dyn Provision + Send + Sync>,
) -> Arc<dyn Fn() -> Vec<crate::units::business::vm::api::ToolReport> + Send + Sync> {
    let root = root.to_path_buf();
    Arc::new(move || {
        let app = read_settings(&root).unwrap_or_default();
        crate::units::business::provision::api::vm_tools_report(
            provision.as_ref(),
            std::env::consts::OS,
            &app.qemu_path,
            &app.virtiofsd_path,
            &app.smbd_path,
            &crate::kernel::detail::HostProbeAdapter,
        )
    })
}

/// 目的：用调用方已经装好的端口拼出系统维护入站面（主程序复用同一份存储 / 补齐 / 构建 / 工作区 / 模块）。
pub(crate) fn system_with(
    root: &Path,
    base: &BaseFacts,
    ports: SystemPorts,
) -> Result<SystemService, String> {
    // 目的：宿主事实端口在这里接上——自检里要直读宿主的那几项由 detail 实现，service 只认端口。
    let facts: Arc<dyn crate::units::business::system::api::Facts + Send + Sync> =
        Arc::new(crate::units::business::system::detail::HostFacts);
    // 目的：便携维护端口——用户 PATH 与围栏机器级预授的写入实现都在 detail，service 只认端口。
    let setup: Arc<dyn crate::units::business::system::api::SetupOps + Send + Sync> = Arc::new(
        crate::units::business::system::detail::setup::SetupHost::new(root).with_policy(
            write_acl_policy(root),
            crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP,
        ),
    );
    // 目的：虚拟机档外部工具的位置事实——与界面同一份口径（设置登记 + 项目内补齐），自检每次现算。
    let vm_tools = vm_tools_reader(root, ports.provision.clone());
    Ok(SystemService::with_facts(
        SystemDeps {
            root: root.to_path_buf(),
            sessions: sessions(root),
            storage: ports.storage,
            provision: ports.provision,
            builds: ports.builds,
            versions: ports.versions,
            workspace: ports.workspace,
            bench_policies: ports.bench_policies,
            modules: ports.modules,
            toolchains: base.clone(),
            net: false,
            vm_tools,
        },
        facts,
        setup,
    ))
}

/// 目的：分配本实例的视图盘。返回「真的分配了」——真才在退出时释放。
pub(crate) fn view_drive_begin(root: &Path) -> bool {
    crate::units::business::viewdrive::api::view_drive_begin(root)
}

/// 目的：只清扫视图盘的崩溃残留（不分配盘符）：每次启动都跑一遍，别让死登记与残留映射越积越多。
pub(crate) fn view_drive_sweep(root: &Path) {
    let _ = crate::units::business::viewdrive::api::view_drive_sweep(root);
}

/// 目的：退出时注销本进程的视图盘登记（最后一个使用者才真撤映射）。
pub(crate) fn view_drive_release(root: &Path) {
    crate::units::business::viewdrive::api::view_drive_release(root);
}

/// 目的：本进程的视图盘租约——正常退出与 panic 展开离开作用域时都撤掉盘符，不留可见残留。
/// 约束：`std::process::exit` 不展开栈，走它的路径必须先 `release_now()`；没分配视图盘时什么都不做。
pub(crate) struct ViewDriveLease {
    pub(crate) root: std::path::PathBuf,
    pub(crate) active: bool,
}

impl ViewDriveLease {
    /// 目的：立刻注销登记（重复调用只生效一次）。
    pub(crate) fn release_now(&mut self) {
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

/// 目的：授权之后的两条收尾：首次授权在后台补齐机器级预授；已授权且有运行期时只做只读对账提示。
pub(crate) fn after_authorize(
    root: &std::path::Path,
    authority: &std::sync::Arc<crate::kernel::api::fence::FenceAuthority>,
    just_authorized: bool,
    authorized: bool,
    runtime_needed: bool,
) {
    if just_authorized {
        authority.begin_prepare();
        let authority = std::sync::Arc::clone(authority);
        let ensure_root = root.to_path_buf();
        std::thread::spawn(
            move || match crate::entry::portable::ensure_machine(&ensure_root) {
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
        crate::entry::portable::fence_hint(root);
    }
}

/// 目的：首次启动的授权问答（只 Windows、只 TTY、无环境变量覆盖）：没有 settings.yaml 时给一次授权机会。
/// 返回：这一次是不是刚授权（授权事实立刻生效，机器级预授在后台补齐，不整体重启）。
pub(crate) struct AuthorizeFacts<'a> {
    /// 目的：产品根（settings.yaml 在它的 .home 下）。
    pub home: &'a std::path::Path,
    /// 目的：stdin 是不是交互终端（首次启动问答只对 TTY 开）。
    pub tty: bool,
    /// 目的：显式覆盖授权档的环境变量值。
    pub env: Option<&'a str>,
    /// 目的：本机围栏能力。
    pub cap: &'a crate::kernel::detail::confine::Capability,
    /// 目的：这一次调用要不要常驻运行时。
    pub runtime_needed: bool,
}

pub(crate) fn authorize_fence<R: std::io::BufRead, W: std::io::Write>(
    facts: AuthorizeFacts<'_>,
    registry: &mut crate::units::business::catalog::registry::service::RegistryService,
    authorized: &mut bool,
    prompt_in: &mut R,
    prompt_out: &mut W,
) -> bool {
    let AuthorizeFacts {
        home,
        tty,
        env,
        cap,
        runtime_needed,
    } = facts;
    let mut just = false;
    if runtime_needed {
        match crate::entry::startup::maybe_onboard_windows(
            home.join("settings.yaml").exists(),
            tty,
            env,
            cap,
            registry,
            prompt_in,
            prompt_out,
        ) {
            Ok(true) => {
                *authorized = true;
                just = true;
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
    just
}
