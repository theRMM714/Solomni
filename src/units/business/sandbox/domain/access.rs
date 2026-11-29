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
