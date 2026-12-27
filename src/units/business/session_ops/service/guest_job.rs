//! 目的：一段"要等 guest"的活（起 / 停），**在调用方线程上跑**——核心只负责准备参数与提交结果。
//! 管：起 guest 前的并发准入与规格装配、起之后的运行包软链；停 guest 的租约清单。
//! 不管：会话建/改/删的校验与落盘（在 work.rs / history.rs 的 prepare、commit 两段里）。
//! 联动：由 `Core::guest_boot` / `delete_plan` 产出，`api` 层的句柄在调用方线程上 `run()`；
//!   契约见 docs/runtime/README.md 的「长步骤」与 docs/vm/README.md 的「并发」。

use crate::kernel::api::fence::FencePlan;
use crate::kernel::ports::{HostProbe, Log};
use crate::units::business::catalog::packages::api::ExecPlan;
use crate::units::business::sandbox::api::classify_base;
use crate::units::business::vm::api::{
    GuestDiagnosis, GuestRun, GuestSpec, Vm, admit_guest, exec_volume_mount_script, mounts_from,
    package_setup_scripts,
};
use crate::units::business::workbench::api::Benches;
use crate::units::resource::vmstore::api::{paths, resolve_guest};
use std::path::PathBuf;
use std::sync::Arc;

use crate::units::business::session_ops::api::{EditGuest, GuestBoot, GuestDiagnose};

impl GuestBoot {
    /// 目的：组装备好的那一段（核心侧调用，毫秒级）。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        vm: Arc<dyn Vm + Send + Sync>,
        root: PathBuf,
        probe: Arc<dyn HostProbe + Send + Sync>,
        log: Arc<dyn Log + Send + Sync>,
        max_guests: u32,
        engine_path: Option<String>,
        share_path: Option<String>,
        shares: Vec<&'static str>,
        lease: String,
        net: bool,
        plan: ExecPlan,
        sandboxes: Benches,
        restart: bool,
    ) -> GuestBoot {
        GuestBoot {
            vm,
            root,
            probe,
            log,
            max_guests,
            engine_path,
            share_path,
            shares,
            lease,
            net,
            plan,
            sandboxes,
            restart,
        }
    }

    /// 目的：这段启动要占的 guest 租约（调用方据此串行同一台 guest 的启动）。
    pub(crate) fn lease(&self) -> &str {
        &self.lease
    }

    /// 目的：真正把 guest 拉起来（慢：QEMU 启动 + 等 QGA 就绪；改配时先停旧的）。
    /// 错误：准入到上限、虚拟根不可用、引擎起不来都如实返回；此时**没有任何状态被提交**。
    pub fn run(self) -> Result<(), String> {
        let GuestBoot {
            vm,
            root,
            probe,
            log,
            max_guests,
            engine_path,
            share_path,
            shares,
            lease,
            net,
            plan,
            sandboxes,
            restart,
        } = self;
        // 并发闸门：每台 guest 固定 -m 2048 -smp 2，按设置里的上限如实拒绝（同一租约重启不占新名额）。
        admit_guest(&vm.guest_leases(), &lease, max_guests)?;
        // 另一个请求可能刚把它启动好：非重启语义下不再拉第二台（否则会把刚起来的替换掉）。
        if !restart && vm.guest_leases().iter().any(|l| l == &lease) {
            return Ok(());
        }
        // 改配：先停掉这个租约的旧 guest（同一租约不并存两台）。
        if restart {
            vm.guest_stop(&lease);
        }
        let name = plan
            .guest
            .as_deref()
            .ok_or_else(|| "这条虚拟机档会话没有选定虚拟根".to_string())?;
        let dir = resolve_guest(&root, name)?;
        let mut image = classify_base(&dir, probe.as_ref())?;
        // 有兼容的 guest-tools 层就把该 qcow2 层作为基础盘（其 backing 是基础 rootfs），
        // guest 自己的可写层再叠在它之上；基础镜像本体不改。
        if let Some(tools) =
            crate::units::business::sandbox::api::installed_guest_tools(&dir, probe.as_ref())
        {
            let target = crate::units::business::sandbox::api::guest_platform(image.os, image.arch);
            if tools.compatible(&target) {
                let disk = crate::units::business::sandbox::api::installed_guest_tools_disk(
                    &dir,
                    probe.as_ref(),
                )
                .ok_or_else(|| {
                    format!(
                        "guest-tools {} 的清单在场但工具盘缺失或不在场",
                        tools.version
                    )
                })?;
                image.disk = disk;
            }
        }
        // solomni-mini 是随产品独立发布的 guest 资产：启动时经 QGA 注入，不再烘进 guest-tools 层。
        let guest_cli =
            crate::units::business::vm::api::guest_cli_path(&root).ok_or_else(|| {
                "虚拟机 guest 需要 Linux solomni-mini：先运行 node build-guest-cli.js".to_string()
            })?;
        // 每租约一块 guest 本地执行卷：HOME/TMPDIR/PATH 落在它上面，符号链接与执行位都是 guest 的 ext4 语义。
        let exec_disk = paths(&root).exec_volume(&lease);
        // 共享 guest 只挂**稳定根**：工作树与模块根各一处，新子会话/新模块按状态出现；
        // 具体某个 agent 能看什么由 guest 内 helper 按当次围栏限制，不靠宿主挂载点枚举。
        let (mut rw, ro_tree) = stable_roots(&sandboxes);
        // 建 guest 时树里可能还没有模块（proxy 的第一个子工作可以只用内建工具）：
        // 模块根也按稳定根挂上，后面新子会话加模块时不用重建 guest。
        let modules_root = crate::units::resource::content::api::paths(&root).modules_data();
        if probe.is_dir(&modules_root) && !rw.contains(&modules_root) {
            rw.push(modules_root);
            rw.sort();
            rw.dedup();
        }
        let fence = FencePlan {
            tag: String::new(),
            lease: lease.clone(),
            cwd: PathBuf::new(),
            net: net.into(),
            home: PathBuf::new(),
            grants: crate::kernel::contracts::fence::grants_of(rw, Vec::new(), ro_tree),
        };
        // 挂载点走那座桥：同方言时是宿主原路径，跨方言时是 guest 镜像根。
        let bridge = image.bridge();
        // 起 guest 前先校验稳定根可表示：编不进 guest 写法的根（卷 GUID、非 UTF-8）在这里如实拒绝（不拉一台用不了的 guest）。
        check_stable_roots(&sandboxes, &bridge)?;
        let mounts = mounts_from(&plan, &fence, &bridge);
        let spec = GuestSpec {
            lease: lease.clone(),
            image,
            mounts,
            net,
            engine_path,
            share_path,
            shares,
            seed: None,
            // 会话要每租约可写层：多台并发不能同写一份基础镜像。
            isolated: true,
            cache_disk: None,
            exec_disk: Some(exec_disk),
            guest_cli: Some(guest_cli),
        };
        vm.guest_start(&spec)?;
        // 本地执行卷要在跑任何带围栏的调用前挂好；挂不上就停掉 guest，不带着半配置继续。
        let mounted = vm.guest_run(
            &lease,
            &GuestRun {
                command: exec_volume_mount_script(),
                args_json: "{}".to_string(),
                env: Vec::new(),
                cwd: String::new(),
                timeout_secs: 60,
                output_limit: crate::units::business::vm::api::OutputLimit::Head,
                local_home: false,
            },
        );
        if !mounted.ok {
            vm.guest_stop(&lease);
            return Err(format!(
                "准备 guest 本地执行卷失败：{}",
                mounted.output.trim()
            ));
        }
        vm.guest_set_packages(
            &lease,
            plan.packages
                .iter()
                .map(|p| format!("{}@{}", p.id, p.version))
                .collect(),
        );
        // 已装载的 prefix 包：把 `<prefix>/bin/*` 软链进 guest 的 /usr/local/bin，
        // 这样"模块声明 runtimes: [X] + 裸名命令"在 guest 里真的能跑起来（失败如实记一条，不假装装上了）。
        for script in package_setup_scripts(&plan) {
            let out = vm.guest_run(
                &lease,
                &GuestRun {
                    command: script,
                    args_json: "{}".to_string(),
                    env: Vec::new(),
                    cwd: String::new(),
                    timeout_secs: 30,
                    output_limit: crate::units::business::vm::api::OutputLimit::Head,
                    local_home: false,
                },
            );
            if !out.ok {
                log.warn(
                    "session_ops::guest_boot",
                    &format!("运行包的 PATH 软链没建上：{}", out.output),
                );
            }
        }
        Ok(())
    }
}

/// 目的：共享 guest 的稳定挂载根——**工作区根**（共享区、版本库与全部会话树都在它下面）、
///   外部绑定的共享区（仅此时另挂）与模块根（含 userdata）。
/// 约束：稳定根按**工作区**取，不按会话树取：同一工作区再开一棵树、换掉根会话，挂载点都不移动，
///   guest 因此能跨会话复用（会话树根会随树名漂移，不能当稳定根）。
///   这里只给"可见范围"，不表达某个 agent 的权限；per-agent 允许集由当次 GuestAccess 决定。
///   内部布局下 shared 在工作区根内，不重复挂；外部绑定时两者互不包含，各挂一条。
pub(crate) fn stable_roots(sandboxes: &Benches) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut rw: Vec<PathBuf> = Vec::new();
    if !sandboxes.workspace_root.as_os_str().is_empty() {
        rw.push(sandboxes.workspace_root.clone());
    }
    let external = !sandboxes.shared.as_os_str().is_empty()
        && (sandboxes.workspace_root.as_os_str().is_empty()
            || !sandboxes.shared.starts_with(&sandboxes.workspace_root));
    if external {
        rw.push(sandboxes.shared.clone());
    }
    let mut module_roots: Vec<PathBuf> = sandboxes
        .list
        .iter()
        .flat_map(|sb| sb.modules.values().cloned())
        .collect();
    module_roots.sort();
    module_roots.dedup();
    let roots = match common_ancestor(&module_roots) {
        Some(root) => vec![root],
        None => module_roots,
    };
    for root in roots {
        if !rw.contains(&root) {
            rw.push(root);
        }
    }
    rw.sort();
    rw.dedup();
    // 模块根的读写位由 helper 按 agent 沙箱派生的围栏决定（模块目录只读、userdata 只给模块进程）；
    // 这里整棵挂可写，是为了让 userdata 真的能落回宿主。
    (rw, Vec::new())
}

/// 目的：起 guest 前校验稳定挂载——每个 agent 私沙都在工作区根下，且每个稳定根都能经路径桥往返。
/// 约束：能往返的根才能挂（UNC 有单射编码，Windows 虚拟机档因此支持网络工作区）；卷 GUID 与非 UTF-8
///   表示不了，这里显式拒绝——不让它变成"guest 起来了、每次工具调用一条 fail-closed 诊断"。
pub(crate) fn check_stable_roots(
    sandboxes: &Benches,
    bridge: &crate::units::business::vm::api::PathBridge,
) -> Result<(), String> {
    let root = &sandboxes.workspace_root;
    if root.as_os_str().is_empty() {
        return Err("虚拟机档挂载计划不一致：工作区根为空".to_string());
    }
    if !sandboxes.tree_root.starts_with(root) {
        return Err(format!(
            "虚拟机档挂载计划不一致：会话树根不在工作区内（{}）",
            sandboxes.tree_root.display()
        ));
    }
    for sb in &sandboxes.list {
        if !sb.private.starts_with(root) {
            return Err(format!(
                "虚拟机档挂载计划不一致：agent {} 的私沙不在工作区内（{}）",
                sb.agent,
                sb.private.display()
            ));
        }
    }
    if !bridge.round_trips(root) {
        return Err(format!(
            "虚拟机档挂载计划不一致：工作区根无法在 guest 内表示：{}",
            root.display()
        ));
    }
    let external = !sandboxes.shared.starts_with(root);
    if external && !bridge.round_trips(&sandboxes.shared) {
        return Err(format!(
            "外部工作区无法用在虚拟机档：{} 在 guest 内表示不了（卷 GUID 与非 UTF-8 路径没有 guest 写法）",
            sandboxes.shared.display()
        ));
    }
    Ok(())
}

/// 目的：一组路径的最长公共祖先；不同盘符或公共部分只剩根时返回 None（退回逐项挂载）。
fn common_ancestor(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut acc = paths.first()?.clone();
    for p in &paths[1..] {
        let mut next = PathBuf::new();
        for (a, b) in acc.components().zip(p.components()) {
            if a == b {
                next.push(a.as_os_str());
            } else {
                break;
            }
        }
        acc = next;
    }
    acc.parent()?;
    Some(acc)
}

impl EditGuest {
    /// 目的：执行那一段（慢：QEMU 启动 / 关机落盘），在调用方线程上跑。
    pub fn run(self) -> Result<(), String> {
        match self {
            EditGuest::Boot(boot) => boot.run(),
            EditGuest::Stop(stop) => {
                stop.run();
                Ok(())
            }
        }
    }
}

impl GuestDiagnose {
    /// 目的：组装备好的那一段（核心侧调用，毫秒级）。
    pub(crate) fn new(vm: Arc<dyn Vm + Send + Sync>, lease: String) -> GuestDiagnose {
        GuestDiagnose { vm, lease }
    }

    /// 目的：执行诊断；失败如实返回原因（租约没有活 guest / 非 Linux / 通道不通等）。
    pub fn run(self) -> Result<GuestDiagnosis, String> {
        self.vm.guest_diagnose(&self.lease)
    }
}
