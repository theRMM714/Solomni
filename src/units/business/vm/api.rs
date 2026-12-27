//! 目的：vm 单元的入站面——其它单元与呈现层只准用这里。
//! 管：Vm 用例 trait（guest 生命周期）与销毁任务 `GuestStop`，以及档位与就绪检测的重导出；执行计划、入口诊断与镜像派生各有主（`catalog` 的 `packages` / `modules` 与 `sandbox`）。
//!   约束：就绪检测（`vm_requirements` / `tier_readiness`）是**策略实现与自检**用的；会话侧只经 `sandbox::api::SandboxPolicies` 问。
//! 不管：纯逻辑实现（domain/）与端口（ports.rs）；运行包契约与选包在 packages 能力。
//! 联动：被 runtime / collab / cli 与入口层消费。

pub use crate::kernel::api::path_bridge::PathBridge;
pub use crate::units::business::sandbox::api::GuestOs;
pub use crate::units::business::vm::detail::guest_helper::{HELPER_SCRIPT, MINI_GUEST_PATH};
pub use crate::units::business::vm::detail::qemu::create_disk;
pub use crate::units::business::vm::domain::diagnose::GuestDiagnosis;
#[allow(unused_imports)] // 入站面：清单只被策略实现与自检读，bin 本体不用
pub use crate::units::business::vm::domain::exec::{
    COPY_SHARE_ENV, QEMU_BIN, SMBD_BIN, VIRTIOFSD_BIN, VmInputs, admit_guest, capability_refusal,
    copy_share_enabled, share_chain, tier_readiness, tier_refusal, vm_requirements,
};
pub use crate::units::business::vm::domain::guest::{
    GuestRun, GuestSpec, OutputLimit, exec_volume_mount_script, mounts_from, package_setup_scripts,
};
pub use crate::units::business::vm::domain::tool::{ToolPath, ToolReport, VmTools};
pub use crate::units::business::vm::service::job::GuestStop;

/// 目的：虚拟机档的**用例面**（`service.rs` 实现）——guest 生命周期走这里。
/// 约束：出站端口 `VmEngine` / `ShareBackend` 只由 `service.rs` 持有（R12）；运行包库在 packages 能力。
pub trait Vm: Send + Sync {
    /// 按规格拉起会话级 guest（同一租约重复拉起 = 先销毁旧的）。
    fn guest_start(&self, spec: &GuestSpec) -> Result<(), String>;
    /// 在该租约的 guest 里跑一次工具（没有这个 guest = 如实失败）。
    fn guest_run(&self, lease: &str, run: &GuestRun) -> crate::kernel::api::types::ToolOutcome;
    /// 目的：按某个 agent 的围栏在 guest 里跑一次工具；通道不支持围栏就如实失败。
    fn guest_run_fenced(
        &self,
        lease: &str,
        run: &GuestRun,
        fence: &crate::kernel::api::fence::FencePlan,
    ) -> crate::kernel::api::types::ToolOutcome;
    /// 目的：在 guest 里跑一次可取消的围栏执行；默认退回 `guest_run_fenced`（测试 / 其它引擎）。
    fn guest_run_fenced_cancellable(
        &self,
        lease: &str,
        run: &GuestRun,
        fence: &crate::kernel::api::fence::FencePlan,
        _cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> crate::kernel::api::types::ToolOutcome {
        self.guest_run_fenced(lease, run, fence)
    }
    /// 目的：把模块声明的相对入口复制进 guest 本地并给执行位（共享盘不承载执行位：cifs 的合成权限位没有 x）。
    /// 参数：`lease` = 会话租约；`module` = 模块 id（落点目录）；`host` = 宿主上的入口文件；`entry` = 相对模块根的入口。
    /// 返回：guest 里的绝对路径（调用方据此重写命令的首个 token）。
    /// 错误：入口不合法或读不到、复制或 chmod 失败、租约不在场——都如实拒绝（不回退到共享路径执行）。
    fn stage_exec(
        &self,
        lease: &str,
        module: &str,
        host: &std::path::Path,
        entry: &str,
    ) -> Result<String, String>;

    /// 目的：这台 guest 启动时装载的运行包（id@version，排序去重）；没有活 guest = None。
    fn guest_packages(&self, lease: &str) -> Option<Vec<String>>;
    /// 目的：把本次启动实际装载的运行包记进租约（供"新子会话要不要重建"判断）。
    fn guest_set_packages(&self, lease: &str, packages: Vec<String>);
    /// 目的：等 guest 的命令通道就绪（首启装 agent 期间轮询它）。
    /// 返回：到期限仍不通给 false；租约不在场也给 false。
    /// 约束：必须**有界**返回，不能在没有 agent 时干等。
    fn guest_wait_agent(&self, lease: &str, timeout: std::time::Duration) -> bool;
    /// 销毁该租约的 guest 与它的磁盘（幂等）。
    fn guest_stop(&self, lease: &str);
    /// 目的：此刻活着的租约名（并发上限判断用；按名字升序）。
    fn guest_leases(&self) -> Vec<String>;

    /// 目的：在该租约的 guest 里采一次**只读诊断**（进程表 / CPU / 内存 / 负载 / 挂载）。
    /// 约束：系统动作、只读、不写 guest；失败如实区分原因（没有活 guest / 非 Linux / 通道不通 /
    ///   helper 不可用 / 缺 python3 / 超时 / 输出不可解析），绝不返回空诊断。
    /// 默认实现：这台引擎没有诊断能力（替身不必全改）。
    fn guest_diagnose(&self, lease: &str) -> Result<GuestDiagnosis, String> {
        let _ = lease;
        Err("这台 guest 引擎没有诊断能力".to_string())
    }
}

/// 目的：虚拟机策略的实例（组合根登记进执行环境注册表）。
pub fn vm_policy(
    root: std::path::PathBuf,
    probe: std::sync::Arc<dyn crate::kernel::ports::HostProbe + Send + Sync>,
    vm: std::sync::Arc<dyn Vm + Send + Sync>,
    tools: std::sync::Arc<dyn Fn() -> VmTools + Send + Sync>,
    fixer: Option<std::sync::Arc<dyn crate::units::pure::exec_model::api::Fixer>>,
) -> std::sync::Arc<dyn crate::units::business::sandbox::api::SandboxPolicy> {
    std::sync::Arc::new(crate::units::business::vm::domain::policy::VmPolicy::new(
        root, probe, vm, tools, fixer,
    ))
}

/// 目的：找到虚拟机 guest 的 Linux solomni-mini——优先显式环境变量，其次产品根约定目录与交叉构建产物。
/// 约束：与 work-endpoint 使用同一份解析；找不到时由调用方明确说明缺少这个独立产品资产。
pub fn guest_cli_path(root: &std::path::Path) -> Option<std::path::PathBuf> {
    if let Some(p) = crate::kernel::api::env::var("SOLOMNI_GUEST_CLI").map(std::path::PathBuf::from)
    {
        let p = if p.is_absolute() { p } else { root.join(p) };
        if p.is_file() {
            return Some(p);
        }
    }
    let arch = std::env::consts::ARCH;
    let triple = format!("{arch}-unknown-linux-gnu");
    let mut roots = vec![root.to_path_buf()];
    if let Ok(exe) = crate::kernel::api::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        if let Some(profile) = bin.file_name()
            && (profile == "debug" || profile == "release")
            && let Some(target) = bin.parent()
            && target.file_name().is_some_and(|n| n == "target")
            && let Some(repo) = target.parent()
        {
            roots.push(repo.to_path_buf());
        }
        roots.push(bin.to_path_buf());
    }
    let candidates: Vec<std::path::PathBuf> = roots
        .into_iter()
        .flat_map(|base| {
            let configured = crate::units::pure::layout::api::vm(&base)
                .join("guest-cli")
                .join("solomni");
            let cross = base
                .join("target")
                .join(&triple)
                .join("release")
                .join("solomni-mini");
            let native = base.join("target").join("release").join("solomni-work");
            [configured, cross, native]
        })
        .collect();
    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(found);
    }
    if std::env::consts::OS == "linux"
        && let Ok(exe) = crate::kernel::api::env::current_exe()
    {
        return Some(exe);
    }
    None
}
