//! 目的：上下文管理单元的入站面——写入门禁、约定文档变化判定；不依赖版本库。
//! 管：`Context` / `ContextHooks` 端口、`DocState` 与工作树根形状。
//! 不管：工具怎么落盘（在 `tools`）、消息怎么发送（在 `agentloop`）、版本历史（在 `versions`）。
//! 联动：`turn` / `runtime` 注入实现；`tools` 按本面问；判定只看当前工作树。

use std::path::PathBuf;
use std::sync::Arc;

pub use crate::units::business::workbench::api::{ObservationFact, WriteGate};

/// 目的：一席上下文能看到的共享工作树根：约定文档变化判定对照它。
#[derive(Debug, Clone)]
pub struct ContextRoots {
    /// 目的：共享工作树根（约定文档从这里读）。
    pub shared: PathBuf,
}

/// 目的：约定文档一次判定的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocState {
    /// 目的：整份指纹与记录一致。
    Same,
    /// 目的：与记录不同（含从未记录）：给出指纹、大小、可进上下文的正文与可选摘要。
    Changed {
        sha256: String,
        size: u64,
        text: Option<String>,
        complete: bool,
        diff: Option<String>,
    },
    /// 目的：文件已经不在。
    Gone,
}

/// 目的：上下文单元用例面：按工作树根造一个视图。
pub trait Context: Send + Sync {
    /// 目的：为一个会话的可见工作树造判定视图。
    fn view(&self, roots: ContextRoots) -> Arc<dyn ContextHooks>;
}

/// 目的：一席上下文的判定端口：写入门禁、约定文档。
pub trait ContextHooks: Send + Sync {
    /// 目的：按当前观察事实造写入门禁（判定只比对事实与当前版本，不读版本库）。
    fn gate(&self, facts: &[ObservationFact]) -> Arc<dyn WriteGate>;
    /// 目的：判约定文档相对上次记录变没变；读不动 = None。
    fn doc_state(&self, rel: &str, known: &str, old: Option<&str>, cap: u64) -> Option<DocState>;
}
