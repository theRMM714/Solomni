//! 目的：视图盘的纯值——预留字母的结果形状。
//! 管：`ViewLetterChange`（定下的字母、被换掉的旧字母、已标成待重建的容器内环境目录）。
//! 不管：换字母的实际动作与落盘（在 detail/view_drive 的 windows 后端）。
//! 联动：api.rs 重导出；启动相的换字母问答读它。

/// 目的：视图盘预留字母的结果——换过字母就带上旧字母与待重建的容器内环境目录。
/// 约束：只有 Windows 会产生换字母；其它平台没有盘符，恒为空结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewLetterChange {
    /// 目的：定下的字母。
    pub letter: String,
    /// 目的：被换掉的旧字母——没换过就是 `None`。
    pub replaced_from: Option<String>,
    /// 目的：已改名待重建的环境目录（工作区里 agent 私沙与产品内共享区的 `.venv` / `venv` / `node_modules`，相对工作区根）。
    pub retired: Vec<String>,
}
