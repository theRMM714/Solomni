//! 目的：下载单元的入站契约——一条 URL 到一个本地文件的可靠下载，结果只带事实。
//! 管：`Download` trait 与完成结果的重导出。
//! 不管：来源派生、挑源、传输、锁与重试（在 service / detail / 通用 crate）。
//! 联动：`service::DownloadService` 实现它；provision 的取数适配器与 content 的 URL stage 消费。

use std::path::Path;

pub use solomni_download::Downloaded;

/// 目的：下载一个资产；`expected_sha256` 有值时整份文件必须匹配才换入目标。
/// 约束：错误文本由实现给出；`on_line` 只收人类可读的进度行，不拿来传结构化进度。
pub trait Download: Send + Sync {
    fn download(
        &self,
        url: &str,
        destination: &Path,
        expected_sha256: Option<&str>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<Downloaded, String>;
}
