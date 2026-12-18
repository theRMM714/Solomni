//! 目的：内容盘的出站端口（只有本单元 `service.rs` 持有，R12）。
//! 管：目录、文件、树摘要与解包这类文件机制；网络下载另有一个窄端口。
//! 不管：路径怎么派生（在 `domain/paths.rs`）；上层语义与是否允许写。
//! 联动：适配器在 `detail/fs_content.rs`，只由组合根构造。

use std::path::Path;
use std::time::Duration;

/// 目的：内容盘的文件系统动作（目录、文件、树、归档、锁）。
pub trait ContentFs: Send + Sync {
    /// 目的：确保目录存在（幂等）。
    /// 参数：`dir` 目录路径。
    /// 返回：`true` = 现在可用；`false` = 建不出来。
    fn ensure_dir(&self, dir: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn is_file(&self, path: &Path) -> bool;
    /// 目的：目录下的条目名（不递归）；读不动给原因。
    fn read_dir(&self, dir: &Path) -> Result<Vec<String>, String>;
    fn read_to_string(&self, path: &Path) -> Result<String, String>;
    /// 目的：写一个文件（父目录不存在时按需建）。
    fn write(&self, path: &Path, body: &[u8]) -> Result<(), String>;
    fn create_dir_all(&self, path: &Path) -> Result<(), String>;
    fn remove_dir_all(&self, path: &Path) -> Result<(), String>;
    fn remove_empty_dir(&self, path: &Path) -> bool;
    fn remove_file(&self, path: &Path) -> Result<(), String>;
    fn rename(&self, from: &Path, to: &Path) -> Result<(), String>;
    /// 目的：递归复制一棵目录（保留权限位；符号链接拒绝，免得越出源树）。
    fn copy_tree(&self, from: &Path, to: &Path) -> Result<(), String>;
    /// 目的：一棵内容树的确定性 sha256（相对路径 + 文件内容，不含 install.json）。
    fn tree_digest(&self, root: &Path) -> Result<String, String>;
    /// 目的：一棵内容树的 (字节数, 文件数)，与摘要同一排除口径。
    fn tree_stats(&self, root: &Path) -> Result<(u64, u32), String>;
    fn digest_file(&self, path: &Path) -> Result<String, String>;
    /// 目的：解包一个归档到目标目录（后缀识别与路径安全复用内核解包）。
    fn unpack(&self, archive: &Path, dest: &Path) -> Result<(), String>;
    /// 目的：有界等待的跨进程独占锁；guard drop 释放。
    fn lock(&self, path: &Path, wait: Duration, what: &str) -> Result<Box<dyn Send>, String>;
}

/// 目的：下载一个 URL 到本地文件（复用 provision 的 Fetcher 机制，经组合根适配注入）。
pub trait ContentFetch: Send + Sync {
    fn download(&self, url: &str, dest: &Path) -> Result<(), String>;
}
