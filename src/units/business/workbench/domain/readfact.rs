//! 目的：一次 `read` 的读取事实：哪个工作树、哪个路径、哪几行、当时的整份内容与行窗口指纹。
//! 管：事实的形状与随工具行落盘。
//!   只记"读的时候"的样子，不记"过期"这个状态——过期是派生的。
//! 不管：过期怎么判（在 `context` 单元）、占位符怎么换（`agentloop` 的发送视图）。
//! 联动：由 ObservationFact 派生；重建时从 ToolCallView.observations 装回读台账。

/// 目的：一条读取事实（由内置 `read` 产生，随工具行保存）。
/// 约束：`blob` 是整份内容的指纹；`window_digest` 是读到的那段行窗口的内容指纹——
///   版本变了之后凭它在当前文件里找同一段内容，不依赖版本库里的旧正文。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReadFact {
    /// 目的：读的是哪个工作树（当前模型：空 = 主副本，非空 = agent 沙箱名）。
    pub worktree: String,
    /// 目的：工作树内的相对路径（斜杠分隔）。
    pub path: String,
    /// 目的：读到的第一行（从 1 数起）。
    pub from: u64,
    /// 目的：读到的最后一行（含）。
    pub to: u64,
    /// 目的：读的那一刻整份内容的指纹。
    pub blob: String,
    /// 目的：读到的那段行窗口的指纹（SHA-256）；空 = 无法按内容判定，按过期处理。
    #[serde(default)]
    pub window_digest: String,
}
