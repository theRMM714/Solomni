//! 目的：download 单元的产品策略与 content 的稳定下载暂存。
//! 管：候选源/镜像派生、测速选源顺序、失败不截断、固定下载落点；真实传输由 crate 的集成测试覆盖。
//! 不管：真实网络传输、范围校验与摘要重试（见 `crates/download/tests/transfer.rs`）；安装与解包。
//! 联动：被 `download::service` 的 `Download` 实现和 `content::service` 的 URL stage 消费。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::units::business::download::api::Download;
use crate::units::business::download::ports::{Engine, Probe};
use crate::units::business::download::service::{DownloadService, source_candidates};
use crate::units::resource::content::api::ContentInstall;
use crate::units::resource::content::detail::FsContentFs;
use crate::units::resource::content::service::ContentService;
use solomni_download::Progress;

struct FakeEngine {
    fetch_sources: Mutex<Option<Vec<String>>>,
    probe_calls: Mutex<usize>,
    probe_codes: Vec<(u16, f64)>,
}

impl Engine for FakeEngine {
    fn probe(&self, _url: &str) -> Result<Probe, String> {
        let index = {
            let mut calls = self.probe_calls.lock().unwrap();
            let index = *calls;
            *calls += 1;
            index
        };
        let (code, speed) = self
            .probe_codes
            .get(index)
            .copied()
            .unwrap_or((200, 1000.0));
        Ok(Probe {
            code,
            bytes_per_sec: speed,
        })
    }

    fn fetch(
        &self,
        sources: &[String],
        destination: &Path,
        _expected_sha256: Option<&str>,
        _on_progress: &mut dyn FnMut(Progress),
    ) -> Result<solomni_download::Downloaded, String> {
        *self.fetch_sources.lock().unwrap() = Some(sources.to_vec());
        Ok(solomni_download::Downloaded {
            path: destination.to_path_buf(),
            bytes: 42,
            sha256: "a".repeat(64),
            resumed_from: 0,
            already_present: false,
        })
    }
}

fn body_path(root: &Path) -> PathBuf {
    root.join("payload.bin")
}

#[test]
fn mirror_is_only_added_to_github_assets() {
    let upstream = "https://github.com/o/r/releases/download/v1/a.zip";
    assert_eq!(
        source_candidates(upstream, Some("https://mirror.test/")),
        vec![
            upstream.to_string(),
            "https://mirror.test/github.com/o/r/releases/download/v1/a.zip".to_string()
        ]
    );
    assert_eq!(
        source_candidates("https://example.test/a.zip", Some("https://mirror.test")),
        vec!["https://example.test/a.zip".to_string()]
    );
    assert_eq!(
        source_candidates(upstream, Some("  ")),
        vec![upstream.to_string()]
    );
}

#[test]
fn fastest_probe_is_first_and_all_sources_still_fallback_in_original_order() {
    let upstream = "https://github.com/o/r/releases/download/v1/a.zip";
    let mirror = "https://mirror.test/github.com/o/r/releases/download/v1/a.zip";
    let engine = Arc::new(FakeEngine {
        fetch_sources: Mutex::new(None),
        probe_calls: Mutex::new(0),
        probe_codes: vec![(200, 1000.0), (200, 5_120_000.0)],
    });
    let service = DownloadService::new(engine.clone(), Some("https://mirror.test".to_string()));
    let destination = body_path(&crate::tests::scratch("download-unit-order"));
    let mut lines = Vec::new();
    let result = service
        .download(upstream, &destination, None, &mut |line| {
            lines.push(line.to_string())
        })
        .expect("fake engine should succeed");
    assert_eq!(result.bytes, 42);
    let seen = engine.fetch_sources.lock().unwrap().clone().unwrap();
    assert_eq!(seen, vec![mirror.to_string(), upstream.to_string()]);
    assert!(
        lines
            .iter()
            .any(|line| line == "测速选源（2 个候选，各探 2 MB）...")
    );
    assert!(lines.iter().any(|line| line.contains("5000 KB/s")));
    assert!(lines.iter().any(|line| line == "下载完成：42 字节"));
}

#[test]
fn failed_probes_still_give_the_downloader_the_original_order() {
    let upstream = "https://github.com/o/r/releases/download/v1/a.zip";
    let mirror = "https://mirror.test/github.com/o/r/releases/download/v1/a.zip";
    let engine = Arc::new(FakeEngine {
        fetch_sources: Mutex::new(None),
        probe_calls: Mutex::new(0),
        probe_codes: vec![(500, 0.0), (0, 0.0)],
    });
    let service = DownloadService::new(engine.clone(), Some("https://mirror.test".to_string()));
    let destination = body_path(&crate::tests::scratch("download-unit-fallback"));
    service
        .download(upstream, &destination, None, &mut |_| {})
        .expect("fake engine should still get the candidates");
    assert_eq!(
        engine.fetch_sources.lock().unwrap().clone().unwrap(),
        vec![upstream.to_string(), mirror.to_string()]
    );
}

struct InterruptingDownload {
    seen: Arc<Mutex<Vec<PathBuf>>>,
}

impl Download for InterruptingDownload {
    fn download(
        &self,
        _url: &str,
        destination: &Path,
        _expected_sha256: Option<&str>,
        _on_line: &mut dyn FnMut(&str),
    ) -> Result<solomni_download::Downloaded, String> {
        self.seen.lock().unwrap().push(destination.to_path_buf());
        fs::create_dir_all(destination.parent().expect("archive parent"))
            .expect("make downloads dir");
        let mut part = destination.as_os_str().to_os_string();
        part.push(".part");
        fs::write(PathBuf::from(part), b"half a package").expect("write partial");
        Err("simulated network drop".to_string())
    }
}

#[test]
fn content_url_stage_keeps_the_same_download_destination_after_failure() {
    let root = crate::tests::scratch("download-content-stable-part");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let service = ContentService::new(&root, Box::new(FsContentFs)).with_download(Arc::new(
        InterruptingDownload {
            seen: Arc::clone(&seen),
        },
    ));
    let source = "https://example.invalid/packages/demo.tar.gz";
    assert!(service.stage(source, None).is_err());
    assert!(service.stage(source, None).is_err());

    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0], seen[1], "两次尝试必须复用同一下载目标");
    let mut part = seen[0].as_os_str().to_os_string();
    part.push(".part");
    assert_eq!(
        fs::read(PathBuf::from(part)).expect("partial survives stage cleanup"),
        b"half a package"
    );
    let staged_dirs: Vec<_> = fs::read_dir(root.join("data/runtimes/.staging"))
        .expect("read staging")
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "downloads")
        .collect();
    assert!(
        staged_dirs.is_empty(),
        "失败时一次性解压目录仍应清理：{staged_dirs:?}"
    );
}

// 用本机的一次性假源验证产品适配器：不是重复 crate 的范围状态机，而是准入与 ureq Agent 的接线。
fn serve_once(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
    let server = tiny_http::Server::http("127.0.0.1:0").expect("start local tiny server");
    let port = server.server_addr().to_ip().expect("tcp addr").port();
    let handle = std::thread::spawn(move || {
        let request = server.recv().expect("receive local request");
        request
            .respond(tiny_http::Response::from_data(body))
            .expect("respond local request");
    });
    (format!("http://127.0.0.1:{port}/asset.bin"), handle)
}

#[test]
fn http_engine_fetches_through_its_real_agent_and_returns_the_digest() {
    let data = b"small product download".to_vec();
    let expected = crate::kernel::api::hash::content_hash(&data);
    let (url, server) = serve_once(data.clone());
    let root = crate::tests::scratch("download-http-engine");
    let destination = root.join("asset.bin");
    let engine = crate::units::business::download::detail::HttpEngine::new(
        crate::kernel::api::net::client(15, 7200),
    );
    let mut updates = Vec::new();
    let got = engine
        .fetch(&[url], &destination, Some(&expected), &mut |snapshot| {
            updates.push(snapshot)
        })
        .expect("HttpEngine fetch through local source");
    server.join().expect("local server thread");
    assert!(
        updates
            .iter()
            .any(|snapshot| snapshot.total == Some(data.len() as u64)),
        "HttpEngine 必须把 crate 的总长进度转出来：{updates:?}"
    );
    assert_eq!(got.bytes, data.len() as u64);
    assert_eq!(got.sha256, expected);
    assert_eq!(fs::read(&destination).expect("read engine result"), data);
}

struct ProgressEngine {
    samples: Vec<Progress>,
}

impl Engine for ProgressEngine {
    fn probe(&self, _url: &str) -> Result<Probe, String> {
        Ok(Probe {
            code: 200,
            bytes_per_sec: 100.0,
        })
    }

    fn fetch(
        &self,
        _sources: &[String],
        destination: &Path,
        _expected_sha256: Option<&str>,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<solomni_download::Downloaded, String> {
        for sample in &self.samples {
            on_progress(*sample);
        }
        let bytes = self.samples.last().map_or(0, |sample| sample.downloaded);
        Ok(solomni_download::Downloaded {
            path: destination.to_path_buf(),
            bytes,
            sha256: "b".repeat(64),
            resumed_from: 0,
            already_present: false,
        })
    }
}

#[test]
fn progress_lines_are_throttled_to_twenty_known_total_buckets() {
    let engine = Arc::new(ProgressEngine {
        samples: [0, 100, 499, 500, 999, 1000]
            .into_iter()
            .map(|downloaded| Progress {
                downloaded,
                total: Some(1000),
            })
            .collect(),
    });
    let service = DownloadService::new(engine, None);
    let destination = body_path(&crate::tests::scratch("download-progress-known"));
    let mut lines = Vec::new();
    service
        .download("https://example.test/a", &destination, None, &mut |line| {
            lines.push(line.to_string())
        })
        .expect("fake progress engine");
    let progress: Vec<_> = lines
        .iter()
        .filter(|line| line.starts_with("下载中"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        progress,
        [
            "下载中 0%：0 B / 1000 B",
            "下载中 10%：100 B / 1000 B",
            "下载中 49%：499 B / 1000 B",
            "下载中 50%：500 B / 1000 B",
            "下载中 99%：999 B / 1000 B",
        ]
    );
    assert_eq!(
        lines.last().map(String::as_str),
        Some("下载完成：1000 字节")
    );
}

#[test]
fn progress_lines_for_an_unknown_total_advance_every_sixteen_mib() {
    let samples: Vec<Progress> = [
        0,
        1024,
        16 * 1024 * 1024,
        17 * 1024 * 1024,
        33 * 1024 * 1024,
    ]
    .into_iter()
    .map(|downloaded| Progress {
        downloaded,
        total: None,
    })
    .collect();
    let engine = Arc::new(ProgressEngine { samples });
    let service = DownloadService::new(engine, None);
    let destination = body_path(&crate::tests::scratch("download-progress-unknown"));
    let mut lines = Vec::new();
    service
        .download("https://example.test/a", &destination, None, &mut |line| {
            lines.push(line.to_string())
        })
        .expect("fake progress engine");
    let progress: Vec<_> = lines
        .iter()
        .filter(|line| line.starts_with("下载中"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        progress,
        [
            "下载中：已下 1.0 KB",
            "下载中：已下 16.0 MB",
            "下载中：已下 33.0 MB",
        ]
    );
}

#[test]
fn http_engine_probe_reads_a_bounded_range_and_reports_speed() {
    let (url, server) = serve_once(vec![7u8; 4096]);
    let engine = crate::units::business::download::detail::HttpEngine::new(
        crate::kernel::api::net::client(15, 7200),
    );
    let sample = engine.probe(&url).expect("probe through local source");
    server.join().expect("local server thread");
    assert_eq!(sample.code, 200);
    assert!(
        sample.bytes_per_sec > 0.0,
        "a served byte count must produce speed"
    );
}
