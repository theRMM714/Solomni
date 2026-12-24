//! 目的：补齐的取数适配——目录页文本、文件摘要与下载单元之间的翻译。
//! 管：一块 ureq Agent 取文本、流式 SHA-256、把 Fetcher 的下载签名转给 download unit。
//! 不管：重试、续传、选源与镜像（在 download 单元与通用 crate）；装什么、装到哪（provision 的 service）。
//! 联动：组合根构造并注入；下载单元是唯一处理下载状态的实现，本文件不碰 `.part`。

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::units::business::download::api::Download;
use crate::units::business::provision::ports::Fetcher;

/// 目的：HTTP 取数适配器——读文本和摘要自己走 ureq，下载只委派下载单元。
pub struct HttpFetch {
    agent: ureq::Agent,
    download: Arc<dyn Download>,
}

impl HttpFetch {
    /// 目的：组合根把同一份 Agent 与下载单元注入；TLS、代理和超时由 Agent 决定。
    pub fn new(agent: ureq::Agent, download: Arc<dyn Download>) -> HttpFetch {
        HttpFetch { agent, download }
    }
}

impl Fetcher for HttpFetch {
    fn text(&self, url: &str) -> Result<String, String> {
        get_text(&self.agent, url)
    }

    fn digest(&self, path: &Path) -> Result<String, String> {
        sha256_file(path)
    }

    fn download(
        &self,
        url: &str,
        destination: &Path,
        expected_sha256: Option<&str>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        self.download
            .download(url, destination, expected_sha256, on_line)
            .map(|_| ())
    }
}

/// 目的：后台出站名额（目录页取文本不抢交互回合）；拒绝时把原因交给调用方。
fn background_permit(owner: &str) -> Result<crate::kernel::api::admit::Permit, String> {
    let wait = crate::kernel::api::admit::Wait::new(crate::kernel::api::admit::WAIT_BUDGET);
    crate::kernel::api::admit::acquire_outbound(
        crate::kernel::api::admit::Lane::Background,
        owner,
        &wait,
    )
    .map_err(|error| error.to_string())
}

/// 目的：一个文件的 SHA-256（小写十六进制）——依赖补齐的完整性判据。
/// 约束：流式读，不把大文件整份放进内存；摘要实现只取内核那份。
pub(crate) fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("读不了 {}：{}", path.display(), e))?;
    let mut hash = crate::kernel::api::hash::Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let got = file
            .read(&mut buf)
            .map_err(|e| format!("读不了 {}：{}", path.display(), e))?;
        if got == 0 {
            break;
        }
        hash.update(&buf[..got]);
    }
    Ok(hash.finish_hex())
}

/// 目的：取一个目录页的纯文本（列 Debian 包名用）。
fn get_text(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let _permit = background_permit("provision")?;
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("取 {} 失败：{}", url, e))?;
    if !resp.status().is_success() {
        return Err(format!("取 {} 返回 {}", url, resp.status().as_u16()));
    }
    let mut body = resp.into_body();
    body.read_to_string()
        .map_err(|e| format!("读 {} 响应失败：{}", url, e))
}
