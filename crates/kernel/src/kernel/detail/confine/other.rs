//! 目的：其他平台后端——没有原生围栏机制可用。
//! 管：如实降级（只保证进程树与超时）。
//! 不管：文件系统围栏——绝不假装有。
//! 联动：能力等级由启动报告如实给出；调用方见 confine.rs。

use super::{Capability, Cause, FENCE_FAILED, FenceVerdict, Piece, Sink, shell_command};
use crate::kernel::contracts::fence::FencePlan;
use crate::kernel::contracts::note::{Note, codes};

pub fn capability() -> Capability {
    Capability {
        fs: false,
        net: false,
        tree: true,
        note: "本平台没有接入文件系统围栏（只有超时与整棵树终止）".to_string(),
    }
}

/// 目的：本平台**没有**文件系统围栏机制可装：这是环境结论（"本平台没接入"），不是我们写错了，
///   所以恒为 EnvUnavailable——未授权时段据此如实降级照跑，而不是拒绝执行。
/// 目的：本次实际生效的路径级围栏——没有外层写 ACL 这一步，授权值不参与判据。
pub fn effective_paths(fs: bool, net: bool, _write_allowed: bool) -> (bool, bool) {
    (fs, net)
}

pub fn verify(_spec: &FencePlan, _command: &str) -> FenceVerdict {
    FenceVerdict::EnvUnavailable(
        Note::error(codes::FENCE_MECH_UNAVAILABLE)
            .arg("reason", "no-fs")
            .arg("detail", ""),
    )
}

/// 目的：`_prepared`（外层是否已完成本机授权）与 `_home`（容器 profile 的台账落点）只有 Windows 的容器围栏用得上：
///   本平台没有容器这一步。
pub fn run_fenced(
    spec: &FencePlan,
    _prepared: bool,
    _home: Option<&std::path::Path>,
    command: &str,
    policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    report: &Sink,
) -> i32 {
    // 本平台从来就没有这两块围栏（能力等级已在启动报告里说过）：照跑不算"降级"，也就不报降级；
    // 只有按次要求强制时才是拒绝，此时如实交出是哪一块没满足。
    if !policy.unfenced && !policy.allow_degraded {
        let mut refused = false;
        if policy.require_fs {
            report.refused(Piece::Fs, Cause::Unavailable);
            refused = true;
        }
        if policy.require_net && !spec.net.on() {
            report.refused(Piece::Net, Cause::Unavailable);
            refused = true;
        }
        if refused {
            return FENCE_FAILED;
        }
    }
    let mut cmd = shell_command(command);
    cmd.current_dir(&spec.cwd);
    // 本平台没有可生效的围栏，不能把计划里的范围当成生效边界交给 filetools 分类。
    cmd.env_remove(crate::kernel::detail::launch::FENCE_SCOPE_ENV);
    match cmd.spawn() {
        Ok(mut child) => {
            report.exec();
            match child.wait() {
                Ok(status) => status.code().unwrap_or(FENCE_FAILED),
                Err(_) => FENCE_FAILED,
            }
        }
        Err(_) => FENCE_FAILED,
    }
}

/// 目的：本平台后端（没有原生围栏机制，如实降级）。
pub(crate) struct Backend;

impl super::Confine for Backend {
    fn capability(&self) -> super::Capability {
        capability()
    }

    fn verify(&self, plan: &FencePlan, command: &str) -> super::FenceVerdict {
        verify(plan, command)
    }

    fn effective_paths(&self, fs: bool, net: bool, write_allowed: bool) -> (bool, bool) {
        effective_paths(fs, net, write_allowed)
    }
    /// 目的：本平台没有回环中继：`Local` 由守门进程拒绝。
    fn local_relay(&self) -> bool {
        false
    }

    fn run(
        &self,
        plan: &FencePlan,
        prepared: super::Prepared,
        command: &str,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
        report: &super::Sink,
    ) -> i32 {
        run_fenced(
            plan,
            prepared.prepared,
            prepared.root,
            command,
            policy,
            report,
        )
    }
}
