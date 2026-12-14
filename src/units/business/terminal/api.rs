//! 目的：终端的入站面——托管交互式 PTY 终端的统一管理 API（开/写/resize/关/列/取输出），行编辑语义共享。
//! 管：TerminalOps 与 DTO（TerminalInfo / OutputChunk）；未注入时的空实现 NoTerminals；Editor/Key/Step 重导出。
//! 不管：PTY 机制（内核 open_pty）、VT 屏幕模型（emulator 子业务）、shell 选择（domain/shell）。
//! 联动：实现见 service.rs；组合根注入 Faces.terminal；web / CLI / 桌面经 TerminalOps 调用，共用行编辑语义。

pub use crate::kernel::api::process::PtySize;
pub use crate::units::business::terminal::domain::editor::{Editor, Key, Step};
pub use crate::units::business::terminal::emulator::Screen;

#[cfg(test)]
pub use crate::units::business::terminal::domain::editor::clear_history;

/// 目的：一个托管终端的视图（呈现层列表用）。
#[derive(Debug, Clone)]
pub struct TerminalInfo {
    pub id: String,
    pub cwd: String,
    pub owner: String,
    pub pid: u32,
    pub alive: bool,
    pub cols: u16,
    pub rows: u16,
}

/// 目的：一段输出增量——`since` 之后的字节 + 头部（累计字节）+ 最老还留着的序号 + 是否已 EOF。
/// 约束：`since < oldest` 说明那段已裁掉，调用方据此重置终端（与事件台裁剪重对齐同一套语义）。
#[derive(Debug, Clone)]
pub struct OutputChunk {
    pub bytes: Vec<u8>,
    pub head: u64,
    pub oldest: u64,
    pub eof: bool,
}

/// 目的：托管终端的唯一管理 API——整个项目只从这里调用。
pub trait TerminalOps: Send + Sync {
    /// 目的：在工作目录 cwd 开一个交互终端（默认 shell 按平台选），返回终端 id。
    fn open(&self, cwd: &std::path::Path, size: PtySize, owner: &str) -> Result<String, String>;
    /// 目的：把输入字节写进终端（用户 keystroke）。
    fn write(&self, id: &str, bytes: &[u8]) -> Result<(), String>;
    /// 目的：按新行列 resize。
    fn resize(&self, id: &str, size: PtySize) -> Result<(), String>;
    /// 目的：关闭并杀终端进程（幂等）。
    fn close(&self, id: &str) -> Result<(), String>;
    /// 目的：当前托管的终端清单。
    fn list(&self) -> Vec<TerminalInfo>;
    /// 目的：阻塞等待 since 之后的新输出，最多到 deadline；有新字节由通知立即唤醒。
    fn wait_output(
        &self,
        id: &str,
        since: u64,
        deadline: std::time::Instant,
    ) -> Result<OutputChunk, String>;
    /// 目的：取服务端 VT 屏幕快照（TUI 窗格 / 桌面 / 回放用；Web 用 xterm.js 自模拟）。
    fn screen(&self, id: &str) -> Result<Screen, String>;
    /// 目的：停服时收掉所有终端（杀树）。
    fn close_all(&self);
}

/// 目的：未注入终端时的空实现（测试 / 无终端场景）：如实拒绝，不假装可用。
pub struct NoTerminals;

impl TerminalOps for NoTerminals {
    fn open(&self, _cwd: &std::path::Path, _size: PtySize, _owner: &str) -> Result<String, String> {
        Err("终端未接入".to_string())
    }
    fn write(&self, _id: &str, _bytes: &[u8]) -> Result<(), String> {
        Err("终端未接入".to_string())
    }
    fn resize(&self, _id: &str, _size: PtySize) -> Result<(), String> {
        Err("终端未接入".to_string())
    }
    fn close(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }
    fn list(&self) -> Vec<TerminalInfo> {
        Vec::new()
    }
    fn wait_output(
        &self,
        _id: &str,
        _since: u64,
        _deadline: std::time::Instant,
    ) -> Result<OutputChunk, String> {
        Err("终端未接入".to_string())
    }
    fn screen(&self, _id: &str) -> Result<Screen, String> {
        Err("终端未接入".to_string())
    }
    fn close_all(&self) {}
}
