//! 目的：权限语义的能力矩阵——策略声明自己会什么，呈现层与校验按它分支，不按策略 id 编话。
//! 管：`PolicyCapability`（文件范围、网络、进程树、环境白名单、客机等）与稳定字符串。
//! 不管：能力怎么实现（各策略）；本机是否可用（`Machine` 的前置要求）。
//! 联动：`PolicyDecl::capabilities` 带出去；`work` 的选择器与创建校验读它。

use serde::{Deserialize, Serialize};

/// 目的：一条策略声明自己具备的权限语义能力。
/// 约束：没实现的能力不写进声明——呈现层据此决定列不列出对应的参数与说明。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyCapability {
    /// 目的：这一侧真的有围栏（本机围栏或客机隔离）；没有围栏的策略固定无版本控制。
    Fenced,
    /// 目的：能把文件可达范围收窄到声明的根与路径。
    FsScope,
    /// 目的：能按黑名单拒绝读写。
    FsDeny,
    /// 目的：能强制断网。
    NetOff,
    /// 目的：能放行公网（受会话网络档位约束）。
    NetPublic,
    /// 目的：能只放行本机回环端口。
    NetLocalPorts,
    /// 目的：能按域名白名单放行出站。
    NetDomainAllowlist,
    /// 目的：能收进程树（子进程跟着一起受限/回收）。
    ProcessTree,
    /// 目的：能只注入白名单环境变量。
    EnvWhitelist,
    /// 目的：在客机里执行（虚拟根）。
    VmGuest,
    /// 目的：围栏靠对**目标目录**写访问控制项成立——只能授本产品拥有的目录（工作区里的树与共享区）；
    ///   外部目录不归本产品，这种围栏下不能把外部目录当共享区（选了就在创建时拒绝，提示改虚拟机档或无沙箱）。
    TargetAcls,
}

impl PolicyCapability {
    /// 目的：能力的稳定 id（`--print-host-capabilities` 与日志按它说话）。
    /// 约束：必须与序列化用的名字一致（`serde(rename_all = "snake_case")`）——由 `src/tests` 的断言钉住，
    ///   两处一旦分叉，界面与机器可读入口就会报出不同的能力名。
    pub fn id(self) -> &'static str {
        match self {
            PolicyCapability::Fenced => "fenced",
            PolicyCapability::FsScope => "fs_scope",
            PolicyCapability::FsDeny => "fs_deny",
            PolicyCapability::NetOff => "net_off",
            PolicyCapability::NetPublic => "net_public",
            PolicyCapability::NetLocalPorts => "net_local_ports",
            PolicyCapability::NetDomainAllowlist => "net_domain_allowlist",
            PolicyCapability::ProcessTree => "process_tree",
            PolicyCapability::EnvWhitelist => "env_whitelist",
            PolicyCapability::VmGuest => "vm_guest",
            PolicyCapability::TargetAcls => "target_acls",
        }
    }
}

/// 目的：能力表里有没有这一项（`Vec` 上直接读，避免每处写 `iter().any`）。
pub fn has(capabilities: &[PolicyCapability], want: PolicyCapability) -> bool {
    capabilities.contains(&want)
}
