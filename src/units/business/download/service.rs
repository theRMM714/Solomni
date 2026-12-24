//! 目的：下载用例——候选源派生、测速选源、把多条源按优先级交给传输，并把结果说成一行。
//! 管：镜像前缀候选、2 MB 测速排序、失败探测时保原顺序、完成与续传行。
//! 不管：HTTP 传输与真实响应（在 detail）、下载状态机（在通用 crate）、落盘位置。
//! 联动：`api::Download` 的实现；经 `ports::Engine` 调用 `detail::HttpEngine`。

use std::path::Path;
use std::sync::Arc;

use crate::units::business::download::api::{Download, Downloaded};
use crate::units::business::download::ports::{Engine, Probe};

/// 目的：实现下载单元；镜像前缀来自装配，不在这里读环境。
pub struct DownloadService {
    engine: Arc<dyn Engine>,
    mirror: Option<String>,
}

impl DownloadService {
    pub fn new(engine: Arc<dyn Engine>, mirror: Option<String>) -> Self {
        Self { engine, mirror }
    }

    fn probe_and_order(
        &self,
        candidates: Vec<String>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<Vec<String>, String> {
        if candidates.len() <= 1 {
            return Ok(candidates);
        }
        on_line(&format!(
            "测速选源（{} 个候选，各探 2 MB）...",
            candidates.len()
        ));
        let mut probes = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            let probe = self.engine.probe(candidate)?;
            let shown = if probe.code == 0 {
                "000".to_string()
            } else {
                probe.code.to_string()
            };
            on_line(&format!(
                "  {:.0} KB/s  [http {}]  {}",
                probe.bytes_per_sec / 1024.0,
                shown,
                candidate
            ));
            probes.push(probe);
        }
        let Some(best) = fastest(&probes) else {
            // 没有可用测速也不截断：让下载器按原顺序兜底并吃自己的重试/判错。
            return Ok(candidates);
        };
        let mut ordered = Vec::with_capacity(candidates.len());
        ordered.push(candidates[best].clone());
        for (index, candidate) in candidates.into_iter().enumerate() {
            if index != best {
                ordered.push(candidate);
            }
        }
        Ok(ordered)
    }
}

impl Download for DownloadService {
    fn download(
        &self,
        url: &str,
        destination: &Path,
        expected_sha256: Option<&str>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<Downloaded, String> {
        let candidates = source_candidates(url, self.mirror.as_deref());
        let ordered = self.probe_and_order(candidates, on_line)?;
        let outcome = self.engine.fetch(&ordered, destination, expected_sha256)?;
        if outcome.already_present {
            on_line(&format!("已有完整文件，摘要相符：{} 字节", outcome.bytes));
        } else if outcome.resumed_from > 0 {
            on_line(&format!(
                "续传完成：断点 {} 字节 + 新增 {} 字节",
                outcome.resumed_from,
                outcome.bytes.saturating_sub(outcome.resumed_from)
            ));
        } else {
            on_line(&format!("下载完成：{} 字节", outcome.bytes));
        }
        Ok(outcome)
    }
}

/// 目的：候选源——上游在前；有镜像时只对 GitHub 资产追加一条前缀镜像。
pub(crate) fn source_candidates(upstream: &str, mirror: Option<&str>) -> Vec<String> {
    let mut out = vec![upstream.to_string()];
    if let Some(mirror) = mirror.and_then(|mirror| mirror_of(upstream, mirror)) {
        out.push(mirror);
    }
    out
}

/// 目的：前缀镜像的写法 `<镜像根>/github.com/<owner>/<repo>/...`；不是 GitHub 资产或没配就不加。
pub(crate) fn mirror_of(upstream: &str, mirror: &str) -> Option<String> {
    let root = mirror.trim().trim_end_matches('/');
    let rest = upstream.strip_prefix("https://github.com/")?;
    if root.is_empty() {
        return None;
    }
    Some(format!("{}/github.com/{}", root, rest))
}

/// 目的：给用例用的小工具——按探测结果挑出最快的候选（无可用返回 None）。
pub(crate) fn fastest(samples: &[Probe]) -> Option<usize> {
    samples
        .iter()
        .enumerate()
        .filter(|(_, sample)| (200..300).contains(&sample.code) && sample.bytes_per_sec > 0.0)
        .max_by(|(_, a), (_, b)| a.bytes_per_sec.total_cmp(&b.bytes_per_sec))
        .map(|(index, _)| index)
}
