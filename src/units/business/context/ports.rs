//! 目的：上下文单元的出站端口——读当前工作树里的文件内容与指纹（不读版本库历史）。
//! 管：`FileContent` 与 `ContentReader`。
//! 不管：实现（在 `detail`）、判定算法（在 `service` / `domain`）。
//! 联动：`ContextService` 构造时收 `Arc<dyn ContentReader>`，组合根注入 `FsContentReader`。

use std::path::Path;

/// 目的：一次文件读取的当前内容：整份指纹、大小、上限内正文与是否截断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileContent {
    /// 目的：整份内容的 SHA-256。
    pub hash: String,
    /// 目的：整份内容的字节数。
    pub size: u64,
    /// 目的：上限内可解码的正文；非 UTF-8 或含 NUL = None。
    pub text: Option<String>,
    /// 目的：正文是否只是开头（文件比上限长）。
    pub truncated: bool,
}

/// 目的：读一个工作树内文件的端口。
pub trait ContentReader: Send + Sync {
    /// 目的：读 `root` 下 `rel` 的当前内容；不存在 = Ok(None)。
    /// 参数：`cap` = 正文最多取多少字节（整份指纹仍按全长算）。
    fn read(&self, root: &Path, rel: &str, cap: u64) -> Result<Option<FileContent>, String>;
}
