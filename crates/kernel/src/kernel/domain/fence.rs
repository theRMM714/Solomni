//! 目的：kernel 自己的纯机制——按次租约与本机沙箱能力；不含围栏描述符，也不含裁决与文案。
//! 管：`call_lease`、`SandboxMode`。
//! 不管：围栏描述符（在 `kernel/contracts/fence.rs`）；从 `Sandbox` / 模块权限**派生**围栏
//!   （在 `units/business/tools/domain/fence.rs`）；平台机制（Landlock / seatbelt / AppContainer）在 `detail/confine`。
//! 联动：由 `src/kernel/api.rs` 重导出；启动期能力探测与工具执行层消费它。

use crate::kernel::contracts::fence::{FencePlan, FenceRunPolicy};
use crate::kernel::contracts::note::{Note, codes};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// 目的：给**一次性调用**（构建 / 独立模块工具）生成唯一围栏租约；会话内的调用直接用会话 id 当租约。
/// 约束：同一进程内单调递增 + pid；会话名只作可读前缀，不参与唯一性。
pub fn call_lease(session: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{}#call-{}-{}", session, std::process::id(), n)
}

/// 目的：机器级围栏授权在**运行中**的唯一一份事实——工具进程、常驻服务、启动报告与设置页都读它。
/// 约束：只表达「用户有没有授权在这台机器上写权限项」；不改策略、不撤已授 ACL。
///   `locked` 为真时（环境变量 SOLOMNI_FENCE_WRITE 生效），运行中不允许改授权。
#[derive(Debug)]
pub struct FenceAuthority {
    allowed: Arc<AtomicBool>,
    phase: Mutex<FencePhase>,
    error: Mutex<Option<String>>,
    locked: bool,
}

/// 目的：授权进入运行时的阶段——设置页与诊断只读它，不据此跳过围栏检查。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FencePhase {
    /// 未授权：容器围栏按不可用处理。
    Off,
    /// 已授权，机器级预授在后台进行。
    Preparing,
    /// 已授权，机器级预授完成（或无需预授）。
    Ready,
    /// 已授权，但机器级预授失败；工具执行时按实际准备结果裁决。
    Failed,
}

impl FenceAuthority {
    /// 目的：启动期按设置与环境变量算出的初始授权构造。
    pub fn new(authorized: bool, locked: bool) -> FenceAuthority {
        FenceAuthority {
            allowed: Arc::new(AtomicBool::new(authorized)),
            phase: Mutex::new(if authorized {
                FencePhase::Ready
            } else {
                FencePhase::Off
            }),
            error: Mutex::new(None),
            locked,
        }
    }

    /// 目的：平台状态与执行器共用的开关；读它就知道这一刻要不要写权限项。
    pub fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.allowed)
    }

    /// 目的：这一刻的授权事实（工具执行前与界面刷新时读）。
    pub fn authorized(&self) -> bool {
        self.allowed.load(Ordering::Acquire)
    }

    /// 目的：运行中改授权是否被环境变量锁定。
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// 目的：当前阶段。
    pub fn phase(&self) -> FencePhase {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 目的：阶段的可序列化名（Web 状态页用，不把内部枚举漏进呈现层）。
    pub fn phase_label(&self) -> &'static str {
        match self.phase() {
            FencePhase::Off => "off",
            FencePhase::Preparing => "preparing",
            FencePhase::Ready => "ready",
            FencePhase::Failed => "failed",
        }
    }

    /// 目的：上一次机器级预授的错误（成功或未跑时为 None）。
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// 目的：授权已打开，机器级预授开始；在后台预授结束前保持这个阶段。
    pub fn begin_prepare(&self) {
        self.allowed.store(true, Ordering::Release);
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = FencePhase::Preparing;
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// 目的：机器级预授完成。
    pub fn mark_ready(&self) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = FencePhase::Ready;
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// 目的：机器级预授失败：授权仍为真（逐次执行时按实际准备结果裁决），只如实留下原因。
    pub fn mark_failed(&self, why: impl Into<String>) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = FencePhase::Failed;
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.into());
    }

    /// 目的：运行中关闭授权：立即停止写权限项；已授出的 ACL 不在这里撤。
    pub fn off(&self) {
        self.allowed.store(false, Ordering::Release);
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = FencePhase::Off;
    }
}

/// 目的：本机四种围栏机制现在能不能用（启动期探测一次；要求随每条会话的 `AccessPlan` 进来）。
/// 约束：这里只记能力事实，不含策略、不含降级开关——降级由策略的 `allow_degraded` 逐条表达。
#[derive(Debug)]
pub struct SandboxMode {
    pub filesystem_ok: bool,
    pub network_ok: bool,
    pub tree_ok: bool,
    pub env_ok: bool,
    /// 目的：Windows 的路径围栏还受机器级授权控制；启动后开关授权要立刻反映到检查里。
    authority: Option<Arc<FenceAuthority>>,
}

impl SandboxMode {
    /// 目的：按本机能力构造。
    pub fn new(filesystem_ok: bool, network_ok: bool, tree_ok: bool, env_ok: bool) -> SandboxMode {
        SandboxMode {
            filesystem_ok,
            network_ok,
            tree_ok,
            env_ok,
            authority: None,
        }
    }

    /// 目的：把运行中的机器级授权接进来；接上后路径围栏的可用性随授权实时变化。
    pub fn with_authority(mut self, authority: Arc<FenceAuthority>) -> SandboxMode {
        self.authority = Some(authority);
        self
    }

    /// 目的：测试替身/无策略场景——机制视为全部可用。
    pub fn permissive() -> SandboxMode {
        SandboxMode::new(true, true, true, true)
    }

    /// 目的：本机文件系统围栏此刻是否真的可用（Windows 上取决于机器级授权）。
    pub fn filesystem_available(&self) -> bool {
        self.effective_paths().0
    }

    /// 目的：本机网络围栏此刻是否真的可用（Windows 上取决于机器级授权）。
    pub fn network_available(&self) -> bool {
        self.effective_paths().1
    }

    /// 目的：本机文件系统 / 网络围栏此刻是否真的可用（Windows 上取决于机器级授权）。
    fn effective_paths(&self) -> (bool, bool) {
        let authorized = self
            .authority
            .as_ref()
            .map(|a| a.authorized())
            .unwrap_or(true);
        let ok = !crate::kernel::domain::platform::HAS_EXTERNAL_ACL_STEP || authorized;
        (self.filesystem_ok && ok, self.network_ok && ok)
    }

    /// 目的：执行前检查——按**这一次**会话的要求裁决（全局要求已取消，要求随请求进来）。
    /// 约束：`policy.unfenced` 的请求不检查任何机制；`spec.net` 放行出站时不需要网络围栏来拦出站。
    /// 约束：拒绝交码基说明（`fence.unmet`，`missing` = 缺哪几块的稳定 id），文案由消费方按语言渲染。
    pub fn check_run(
        &self,
        policy: &FenceRunPolicy,
        spec: &FencePlan,
        prepared: bool,
    ) -> Result<(), Note> {
        if policy.unfenced {
            return Ok(());
        }
        let paths_effective = !crate::kernel::domain::platform::HAS_EXTERNAL_ACL_STEP || prepared;
        let (filesystem_ok, network_ok) = (self.filesystem_available(), self.network_available());
        let mut missing: Vec<&'static str> = Vec::new();
        if policy.require_fs && (!filesystem_ok || !paths_effective) {
            missing.push("fs");
        }
        if policy.require_net && !spec.net.on() && (!network_ok || !paths_effective) {
            missing.push("net");
        }
        if policy.require_tree && !self.tree_ok {
            missing.push("tree");
        }
        if policy.require_env && !self.env_ok {
            missing.push("env");
        }
        if missing.is_empty() || policy.allow_degraded {
            return Ok(());
        }
        Err(Note::error(codes::FENCE_UNMET).arg("missing", missing.join(";")))
    }
}
