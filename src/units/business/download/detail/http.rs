//! 目的：产品传输适配器——把下载 crate 的同步状态机接到内核装配的 ureq Agent 与后台出站名额上。
//! 管：测速、每次尝试的准入守卫、把库错误变成单元的错误文本。
//! 不管：候选源、镜像策略（service）、文件落点与解包（调用方）。
//! 联动：组合根用内核 `ureq` Agent 构造它；它通过 `solomni-download` 完成状态机与传输，并实现 `ports::Engine`。

use std::io::{self, Read};
use std::time::Instant;

use solomni_download::Guard;

use crate::units::business::download::ports::{Engine, Probe};

pub struct HttpEngine {
    agent: ureq::Agent,
}

impl HttpEngine {
    pub fn new(agent: ureq::Agent) -> Self {
        Self { agent }
    }

    fn probe_once(&self, url: &str) -> Result<Probe, String> {
        let _permit = background_permit()?;
        let started = Instant::now();
        let response = match self
            .agent
            .get(url)
            .header("Range", "bytes=0-2097151")
            .call()
        {
            Ok(response) => response,
            Err(ureq::Error::StatusCode(code)) => {
                return Ok(Probe {
                    code,
                    bytes_per_sec: 0.0,
                });
            }
            Err(_) => {
                return Ok(Probe {
                    code: 0,
                    bytes_per_sec: 0.0,
                });
            }
        };
        let code = response.status().as_u16();
        if !(200..300).contains(&code) {
            return Ok(Probe {
                code,
                bytes_per_sec: 0.0,
            });
        }
        let mut reader = response.into_body().into_reader().take(2 * 1024 * 1024);
        let bytes = io::copy(&mut reader, &mut io::sink()).unwrap_or(0);
        let secs = started.elapsed().as_secs_f64().max(0.001);
        Ok(Probe {
            code,
            bytes_per_sec: bytes as f64 / secs,
        })
    }
}

impl Engine for HttpEngine {
    fn probe(&self, url: &str) -> Result<Probe, String> {
        let first = self.probe_once(url)?;
        if (200..300).contains(&first.code) {
            return Ok(first);
        }
        // 受限网络上的瞬时重置很常见，只探一次会把可达源误杀。
        self.probe_once(url)
    }

    fn fetch(
        &self,
        sources: &[String],
        destination: &std::path::Path,
        expected_sha256: Option<&str>,
        on_progress: &mut dyn FnMut(solomni_download::Progress),
    ) -> Result<solomni_download::Downloaded, String> {
        let mut acquire = || -> Result<Guard, String> {
            let permit = background_permit()?;
            Ok(Box::new(permit))
        };
        let mut forward = |progress| on_progress(progress);
        let mut request = solomni_download::Request::new(sources.iter().cloned(), destination)
            .guard(&mut acquire)
            .on_progress(&mut forward);
        if let Some(expected) = expected_sha256 {
            request = request.expected_sha256(expected);
        }
        solomni_download::Downloader::new(self.agent.clone())
            .download(request)
            .map_err(|error| error.to_string())
    }
}

fn background_permit() -> Result<crate::kernel::api::admit::Permit, String> {
    let wait = crate::kernel::api::admit::Wait::new(crate::kernel::api::admit::WAIT_BUDGET);
    crate::kernel::api::admit::acquire_outbound(
        crate::kernel::api::admit::Lane::Background,
        "download",
        &wait,
    )
    .map_err(|error| error.to_string())
}
