//! 目的：下载单元的出站端口——把网络传输交给可替换的引擎，service 只认这里的语义。
//! 管：`Probe` 纯值与 `Engine` trait（测速 probe、按优先级取 fetch）。
//! 不管：候选源生成、测速排序（在 service）；真实 HTTP 与准入（在 detail）。
//! 联动：`service::DownloadService` 持有它；`detail::HttpEngine` 实现它。

use std::path::Path;

use solomni_download::{Downloaded, Progress};

/// 目的：一条候选源的探测结果；`code == 0` 表示网络层失败（与 curl 的 000 同观感）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probe {
    pub code: u16,
    pub bytes_per_sec: f64,
}

/// 目的：真实下载/测速的边界；实现只在 `detail`，由组合根注入。
pub trait Engine: Send + Sync {
    /// 目的：对一条源做一次 2 MB 范围 GET 的测速；非 2xx 如实返回状态码。
    fn probe(&self, url: &str) -> Result<Probe, String>;

    /// 目的：按优先级给的源下载到目标；`expected_sha256` 有值则整份必须匹配；进度经回调逐块上报。
    fn fetch(
        &self,
        sources: &[String],
        destination: &Path,
        expected_sha256: Option<&str>,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<Downloaded, String>;
}
