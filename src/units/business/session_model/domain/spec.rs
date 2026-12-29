//! 目的：一条会话落盘的工具面快照——会话不再有类型，只保留创建时定稿的工具清单与注入工具。
//! 管：`ServiceSpec` 的形状（`tools` / `injected_tools`）。
//! 不管：工具从哪来（登记处的内置预设或基座工具面）；装配（`turn` / `agentloop`）。
//! 联动：`session_ops` 创建时解析；`history` 持快照；`agentloop` 按快照装配。

use serde::{Deserialize, Serialize};

/// 目的：一条会话落盘的**工具快照**：创建时定稿，整场不变。
/// 约束：不记会话类型；内置预设与用户 agent 的差异只体现在 `tools` 的内容里。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServiceSpec {
    /// 目的：这条会话的工具面（创建时从所选 agent 预设或标准基座快照）。
    #[serde(default)]
    pub tools: Vec<String>,
    /// 目的：创建者（例如 multi-node 编排工具）在创建这条会话时注入的协议工具。
    /// 约束：创建时定稿；与工具面一起进工具集，整场不变。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub injected_tools: Vec<String>,
}

impl ServiceSpec {
    /// 目的：造一份只有工具面、没有注入工具的声明。
    pub fn with_tools(tools: Vec<String>) -> ServiceSpec {
        ServiceSpec {
            tools,
            injected_tools: Vec::new(),
        }
    }
}
