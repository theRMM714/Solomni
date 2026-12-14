//! 目的：上下文管理单元的入站面——读取事实的过期判定、写入门禁、约定文档变化判定；不依赖版本库。
//! 管：`Context` / `ContextHooks` 端口、`ReadVerdict` / `DocState`、行窗口摘要与工作树根形状。
//! 不管：工具怎么落盘（在 `tools`）、消息怎么发送（在 `agentloop`）、版本历史（在 `versions`）。
//! 联动：`turn` / `runtime` 注入实现；`agentloop` 与 `tools` 按本面问；判定只看当前工作树。

use std::path::PathBuf;
use std::sync::Arc;

use crate::kernel::api::hash::content_hash;
pub use crate::units::business::workbench::api::{ObservationFact, ReadFact, WriteGate};

/// 目的：一席上下文能看到的两个工作树根（当前模型：共享主副本与本 agent 私沙；后续收敛为活动工作树）。
#[derive(Debug, Clone)]
pub struct ContextRoots {
    /// 目的：共享工作树根（空 tree 的读事实对照它）。
    pub shared: PathBuf,
    /// 目的：本会话私有工作树根（非空 tree 且等于 `private_id` 时对照它）。
    pub private: PathBuf,
    /// 目的：本会话私有工作树在事实里的标识（当前 = agent 实例名）。
    pub private_id: String,
}

/// 目的：上下文过期判定的三态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadVerdict {
    /// 读的就是当前版本。
    SameVersion,
    /// 版本变了，但读过的那段行内容原样还在。
    Shifted,
    /// 读过的行内容被改过或删掉了。
    Changed,
}

impl ReadVerdict {
    /// 目的：占位符策略：只有内容真的变了才算过期。
    pub fn is_stale(self) -> bool {
        matches!(self, ReadVerdict::Changed)
    }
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

/// 目的：一席上下文的判定端口：写入门禁、过期读取、约定文档。
pub trait ContextHooks: Send + Sync {
    /// 目的：按当前观察事实造写入门禁（判定只比对事实与当前版本，不读版本库）。
    fn gate(&self, facts: &[ObservationFact]) -> Arc<dyn WriteGate>;
    /// 目的：逐条判定读取事实是否过期；顺序与输入一致。
    fn stale_reads(&self, reads: &[ReadFact]) -> Vec<ReadVerdict>;
    /// 目的：判约定文档相对上次记录变没变；读不动 = None。
    fn doc_state(&self, rel: &str, known: &str, old: Option<&str>, cap: u64) -> Option<DocState>;
}

/// 目的：把一段完整行窗口压成内容指纹——读事实与过期判定共用这一份算法。
pub fn window_digest(lines: &[&str]) -> String {
    content_hash(lines.join("\n").as_bytes())
}
