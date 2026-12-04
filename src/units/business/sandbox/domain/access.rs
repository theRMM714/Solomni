//! 目的：一次会话的权限语义归一化——创建时由策略解析一次，之后 turn / runtime / 围栏只读它。
//! 管：`AccessPlan`（隔离档、文件/网络/进程/环境要求、是否无围栏）与到内核 `NetPolicy` 的换算。
//! 不管：策略怎么选（各策略的 `SandboxPolicy::access`）；围栏怎么装（kernel）。
//! 联动：`SessionMeta::access` 落盘；`create` 解析并写；`turn` / `tools` / `kernel` 只读。

use crate::kernel::api::fence::NetPolicy;
use serde::{Deserialize, Serialize};

/// 目的：这次会话的隔离档（呈现与工作台规则按它分支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Isolation {
    /// 目的：不套任何沙箱，直接在本机跑。
    #[default]
    None,
    /// 目的：本机围栏（ACL / Landlock / seatbelt / 容器）。
    Host,
    /// 目的：客机隔离（虚拟根）。
    Vm,
}

/// 目的：这条会话真正要求机制强制的能力（与策略声明、本机能力都无关——是这次声明的结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessRequirements {
    /// 目的：要求文件系统围栏。
    #[serde(default)]
    pub filesystem: bool,
    /// 目的：要求断网围栏（放行公网时不要求）。
    #[serde(default)]
    pub network: bool,
    /// 目的：要求收进程树。
    #[serde(default)]
    pub process_tree: bool,
    /// 目的：要求环境白名单。
    #[serde(default)]
    pub env_whitelist: bool,
}

/// 目的：一次会话的权限语义（创建时定稿，落进会话 meta）：策略、参数、档位都归一到这一份。
/// 约束：字段都是数据；不得在执行期按策略 id 重新解释。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessPlan {
    /// 目的：隔离档。
    #[serde(default)]
    pub isolation: Isolation,
    /// 目的：这次执行不套围栏（none 档）；为真时内核跳过 ACL 与沙箱要求裁决。
    #[serde(default)]
    pub unfenced: bool,
    /// 目的：这条会话要求机制强制执行的能力。
    #[serde(default)]
    pub requirements: AccessRequirements,
    /// 目的：这次执行的网络策略（断网 / 公网 / 本机端口）。
    #[serde(default)]
    pub net: NetPolicy,
    /// 目的：机制不可用时允不允许本进程降级（none 与 vm 不依赖宿主围栏，恒真）。
    #[serde(default = "default_allow_degraded")]
    pub allow_degraded: bool,
}

fn default_allow_degraded() -> bool {
    true
}

impl Default for AccessPlan {
    fn default() -> Self {
        AccessPlan {
            isolation: Isolation::None,
            unfenced: true,
            requirements: AccessRequirements::default(),
            net: NetPolicy::Off,
            allow_degraded: true,
        }
    }
}

impl AccessPlan {
    /// 目的：无沙箱档——不套围栏，也不要求任何机制。
    pub fn none() -> AccessPlan {
        AccessPlan::default()
    }

    /// 目的：本机围栏档（网络按会话档位决定）。
    pub fn host(allows_network: bool) -> AccessPlan {
        AccessPlan {
            isolation: Isolation::Host,
            unfenced: false,
            requirements: AccessRequirements {
                filesystem: true,
                network: !allows_network,
                process_tree: true,
                env_whitelist: true,
            },
            net: NetPolicy::from_flag(allows_network),
            // 本机围栏档不允许静默降级：机制不可用就在创建时拒绝，而不是悄悄无围栏跑。
            allow_degraded: false,
        }
    }

    /// 目的：按模块声明（`permissions.run: full`）决定**这一次模块调用**的访问计划。
    /// 返回：`None` = 沿用会话的计划（围栏档）；`Some(plan)` = 换成无围栏计划，网络意图照会话。
    /// 约束：虚拟机档给不了宿主权限（guest 是另一台机器）：返回 Err，调用方如实拒收，
    ///   不静默降级成"围栏里跑"——那会让声明与事实不符。
    pub fn for_module(
        declared_full: bool,
        base: &AccessPlan,
    ) -> Result<Option<AccessPlan>, String> {
        if !declared_full {
            return Ok(None);
        }
        if base.isolation == Isolation::Vm {
            return Err(
                "声明了 permissions.run: full（宿主同权限），虚拟机档的 guest 给不了：请改用本机执行环境"
                    .to_string(),
            );
        }
        let mut plan = AccessPlan::none();
        plan.net = base.net.clone();
        Ok(Some(plan))
    }

    /// 目的：客机隔离档（宿主侧不装围栏；网络按会话档位决定）。
    pub fn vm(allows_network: bool) -> AccessPlan {
        AccessPlan {
            isolation: Isolation::Vm,
            unfenced: false,
            requirements: AccessRequirements::default(),
            net: NetPolicy::from_flag(allows_network),
            allow_degraded: true,
        }
    }
}
