//! 目的：kernel 自己的纯机制——按次租约与本机沙箱能力；不含围栏描述符，也不含裁决与文案。
//! 管：`call_lease`、`SandboxMode`。
//! 不管：围栏描述符（在 `kernel/contracts/fence.rs`）；从 `Sandbox` / 模块权限**派生**围栏
//!   （在 `units/business/tools/domain/fence.rs`）；平台机制（Landlock / seatbelt / AppContainer）在 `detail/confine`。
//! 联动：由 `src/kernel/api.rs` 重导出；启动期能力探测与工具执行层消费它。

use crate::kernel::contracts::fence::{FencePlan, FenceRunPolicy};

/// 目的：给**一次性调用**（构建 / 独立模块工具）生成唯一围栏租约；会话内的调用直接用会话 id 当租约。
/// 约束：同一进程内单调递增 + pid；会话名只作可读前缀，不参与唯一性。
pub fn call_lease(session: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{}#call-{}-{}", session, std::process::id(), n)
}

/// 目的：本机四种围栏机制现在能不能用（启动期探测一次；要求随每条会话的 `AccessPlan` 进来）。
/// 约束：这里只记能力事实，不含策略、不含降级开关——降级由策略的 `allow_degraded` 逐条表达。
#[derive(Debug)]
pub struct SandboxMode {
    pub filesystem_ok: bool,
    pub network_ok: bool,
    pub tree_ok: bool,
    pub env_ok: bool,
}

impl SandboxMode {
    /// 目的：按本机能力构造。
    pub fn new(filesystem_ok: bool, network_ok: bool, tree_ok: bool, env_ok: bool) -> SandboxMode {
        SandboxMode {
            filesystem_ok,
            network_ok,
            tree_ok,
            env_ok,
        }
    }

    /// 目的：测试替身/无策略场景——机制视为全部可用。
    pub fn permissive() -> SandboxMode {
        SandboxMode::new(true, true, true, true)
    }

    /// 目的：执行前检查——按**这一次**会话的要求裁决（全局要求已取消，要求随请求进来）。
    /// 约束：`policy.unfenced` 的请求不检查任何机制；`spec.net` 放行出站时不需要网络围栏来拦出站。
    pub fn check_run(
        &self,
        policy: &FenceRunPolicy,
        spec: &FencePlan,
        prepared: bool,
    ) -> Result<(), String> {
        if policy.unfenced {
            return Ok(());
        }
        let paths_effective = !crate::kernel::domain::platform::HAS_EXTERNAL_ACL_STEP || prepared;
        let mut missing: Vec<&'static str> = Vec::new();
        if policy.require_fs && (!self.filesystem_ok || !paths_effective) {
            missing.push("文件系统围栏");
        }
        if policy.require_net && !spec.net.on() && (!self.network_ok || !paths_effective) {
            missing.push("网络围栏");
        }
        if policy.require_tree && !self.tree_ok {
            missing.push("进程树围栏");
        }
        if policy.require_env && !self.env_ok {
            missing.push("环境白名单");
        }
        if missing.is_empty() || policy.allow_degraded {
            return Ok(());
        }
        Err(format!(
            "这条会话要求{}，但本机机制不可用或未获授权；本次不执行（要无围栏运行，请在创建会话时选「无沙箱」）",
            missing.join("、")
        ))
    }
}
