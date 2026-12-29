//! 目的：packages 子业务的入站面——其它单元与呈现层只准用这里。
//! 管：Packages 用例 trait、包库快照、目标选择、PackagePlan 与包选择诊断、执行计划的派生。
//! 不管：纯逻辑实现（domain/）与端口（ports.rs）。
//! 联动：被 vm / runtime / entry::probes / residents 消费；契约见 rules/specs/runtime.md。

pub use crate::units::business::catalog::packages::domain::manifest::{
    KIND_SYSTEM, Library, PackageManifest, Target,
};
#[allow(unused_imports)] // 目的：ExecProbe 的实现在测试与组合根；能力内只经 Facts 传。
pub use crate::units::business::catalog::packages::domain::plan::{
    BaseFacts, ExecProbe, Facts, HostExec, HostFallback, PackagePlan, PinPolicy, PlannedPackage,
    Problem, Provider, absent, build_packages, diagnose_text, diagnoses, plan_guest, plan_host,
    plan_host_requests, requests_for,
};

pub use crate::units::business::catalog::packages::domain::run_plan::{
    ExecPlan, host_plan_for, plan_for_spec, plan_summary, unavailable_modules,
};

/// 目的：运行包库的用例面（service.rs 实现）——包库快照与依赖文件夹路径走这里。
/// 约束：出站端口 PackageSource 只由 service.rs 持有（R12）。
pub trait Packages: Send + Sync {
    /// 运行包库：可用的包清单（每次重扫）。
    fn library(&self) -> Library;
    /// 包库所在目录（界面上要如实告诉用户"把包放哪儿"）。
    fn runtimes_dir(&self) -> std::path::PathBuf;
    /// 项目内基础 profile 与宿主回退事实（组合根算好；测试替身缺省为空）。
    fn base(&self) -> BaseFacts {
        BaseFacts::default()
    }
}

/// 目的：读一个包根（`package.yaml` 所在目录）的清单并校验——安装前看 staged 包与 `PackageSource` 扫描使用同一份 `check_manifest`。
pub fn inspect_package_dir(dir: &std::path::Path) -> Result<PackageManifest, String> {
    crate::units::business::catalog::packages::detail::fs_packages::inspect_dir(dir)
}
