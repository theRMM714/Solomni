//! 目的：工作区两条线之间的行级差异——请求 / 报告形状与内容来源无关的差异类型。
//! 管：`DiffRequest` / `DiffReport` / `DiffEntry` 的纯数据，并重导出共享的行级差异算法与 hunk 形状。
//! 不管：取内容（走 `WorkStore`）、权限与回执文案（在 `service` 与 `work_tools`）、行级算法本体（在 `workbench`）。
//! 联动：`service/diff.rs` 取两侧树与对象、`domain/work_tools.rs` 渲染。

use super::ChangeKind;
pub use crate::units::business::workbench::api::{DiffSign, Hunk, diff_text};

/// 目的：单文件参与行级比较的字节上限；超过只报大小与指纹，不展开 hunk。
pub const DIFF_MAX_BYTES: u64 = 1024 * 1024;

/// 目的：一次 `work_diff` 的请求：`from` 缺省为工作线头，`to` 缺省为沙箱；`paths` 为空 = 全部。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRequest {
    /// 目的：起始提交号（缺省 = 该 agent 的工作线头）。
    pub from: Option<u64>,
    /// 目的：目标提交号（缺省 = 沙箱当前内容）。
    pub to: Option<u64>,
    /// 目的：只比这些路径（工作树相对路径）。
    pub paths: Vec<String>,
}

/// 目的：一条路径的差异：路径 + 变更类型 + 是否二进制 / 过大 + hunk 列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    pub path: String,
    pub kind: ChangeKind,
    pub binary: bool,
    pub too_large: bool,
    pub hunks: Vec<Hunk>,
}

/// 目的：一次比较的结果：两侧标签 + 逐路径差异；`truncated` = 行级内容超出预算被截。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffReport {
    pub from: String,
    pub to: String,
    pub entries: Vec<DiffEntry>,
    pub truncated: bool,
}
