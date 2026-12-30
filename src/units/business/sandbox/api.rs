//! 目的：沙箱单元的入站面——声明、事实、权限语义、执行端口、注册表与策略端口。
//! 管：对其它单元与呈现层暴露的形状与入口（镜像契约与派生、执行端口、就绪判定、策略注册表）。
//! 不管：实现（在各策略所在的单元与执行服务）；装配（组合根）。
//! 联动：`session_model` 存 `SandboxDecl` 与 `AccessPlan`；`work` 与呈现层读 `SandboxFacts` / `PolicyDecl`。

#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::access::{
    AccessPlan, AccessRequirements, Isolation,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::capability::{PolicyCapability, has};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::decl::{
    HOST_POLICY, NONE_POLICY, SandboxDecl, VM_POLICY,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::env::{MemberEnvFacts, member_env};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::exec::{
    ExecKind, ExecOutcome, ExecRequest, Executor, Sandbox, refused,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::facts::{PolicyDecl, SandboxFacts};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::fence::{
    plan_for_call, plan_for_service, plan_for_session, plan_standalone,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::guest::{GuestArch, GuestOs};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::guest_tools::{
    ChannelArtifact, GUEST_TOOLS_PROTOCOL, GUEST_TOOLS_SCHEMA, GuestToolsChannel,
    GuestToolsChannelTarget, GuestToolsManifest, current_pointer, disk_path, guest_tools_dir,
    installed_guest_tools, installed_guest_tools_disk, manifest_path, safe_version,
    version_at_least, version_dir,
};
#[cfg(test)]
pub use crate::units::business::sandbox::domain::host_exec::host_sandbox;
pub use crate::units::business::sandbox::domain::host_exec::{
    host_capabilities, host_policy, none_policy,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::image::{
    GuestAgent, GuestClients, GuestImage, classify_base, guest_image_of, guest_os_of,
    guest_platform, guest_platform_of, guest_runtimes_of, path_codec_of, write_image,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::policy::{OpenRequest, SandboxPolicy};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::domain::readiness::{
    Machine, PolicyView, Readiness, Requirement,
};
#[allow(unused_imports)]
pub use crate::units::business::sandbox::service::SandboxPolicies;
