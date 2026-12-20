//! 目的：multi_node 工具的运行记录——一次工具调用 = 一组带依赖的节点 + 各自的子会话。
//! 管：节点状态、子会话映射与运行记录的形状。
//! 不管：调度规则与建会话（在 turn 的 service::multi）、IO 与流程驱动。
//! 联动：Turn 持有一份 MultiBook；子会话生成收尾按 by_child 找回来推进；父会话 meta 的 multi_nodes 存运行快照。

use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

/// 目的：一个节点在编排运行里的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MultiStatus {
    /// 目的：依赖还没全部完成。
    Pending,
    /// 目的：已派发，子会话正在跑。
    Running,
    /// 目的：子会话跑完一次，产出已记下。
    Done,
    /// 目的：子会话失败或依赖失败，未交付；说明在 note 里。
    Failed,
}

/// 目的：一个节点：要谁做、做什么、等谁。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiNode {
    pub id: String,
    pub agent: String,
    pub task: String,
    pub deps: Vec<String>,
    /// 目的：为这个节点建出的子会话名（建好即记账，派发与完成都沿它寻址）。
    pub child: String,
    pub status: MultiStatus,
    /// 目的：子会话这一次的产出摘要（submit_report / 最后一行）。
    pub note: String,
}

/// 目的：一次 multi_node 调用的完整运行：主会话、节点表、是否已通知。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiRun {
    pub parent: String,
    pub nodes: Vec<MultiNode>,
    pub notified: bool,
}

/// 目的：Turn 上的一张运行表：按运行号存运行、按子会话名反查。
#[derive(Default)]
pub struct MultiBook {
    pub runs: BTreeMap<u64, MultiRun>,
    pub by_child: BTreeMap<String, (u64, usize)>,
    pub next: u64,
}
