mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use solomni_download::{Downloader, Error, Guard, Policy, Progress, Request};
use solomni_kernel::kernel::api::hash::content_hash;
use solomni_kernel::kernel::api::lock::lock_within;
use support::{Reply, RequestRecord, start};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "solomni-download-{tag}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test temp dir");
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().build().into()
}

fn fast_policy() -> Policy {
    Policy {
        max_failures_without_progress: 5,
        retry_base_delay: Duration::ZERO,
        retry_max_delay: Duration::ZERO,
        read_timeout: Some(Duration::from_secs(5)),
        lock_wait: Duration::from_secs(2),
    }
}

fn sample(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

fn appended(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 目的：按请求的 Range 回放数据；没有 Range 就回整份。另一侧的断流由 `.cut()` 叠加。
fn range_reply(request: &RequestRecord, data: &[u8], etag: &str) -> Reply {
    if let Some(range) = request.header("range") {
        let start: usize = range
            .strip_prefix("bytes=")
            .and_then(|rest| rest.strip_suffix('-'))
            .and_then(|start| start.parse().ok())
            .expect("test server only accepts open-ended byte ranges");
        if start >= data.len() {
            return Reply::new(416, Vec::new())
                .header("Content-Range", format!("bytes */{}", data.len()))
                .header("ETag", etag);
        }
        Reply::new(206, data[start..].to_vec())
            .header("ETag", etag)
            .header(
                "Content-Range",
                format!("bytes {}-{}/{}", start, data.len() - 1, data.len()),
            )
    } else {
        Reply::new(200, data.to_vec()).header("ETag", etag)
    }
}

fn assert_gone(path: &Path) {
    assert!(!path.exists(), "{} 应已清理", path.display());
}

#[test]
fn request_guard_is_taken_per_attempt_and_released_before_retry() {
    struct Held(Arc<AtomicUsize>);
    impl Drop for Held {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    let data = sample(200_000);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, index| {
        let reply = range_reply(request, &served, "\"v1\"");
        if index == 0 {
            reply.cut(32 * 1024)
        } else {
            reply
        }
    });
    let temp = TempRoot::new("guard");
    let destination = temp.join("artifact.bin");
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let acquired = Arc::new(AtomicUsize::new(0));
    let held = Arc::clone(&active);
    let seen_peak = Arc::clone(&peak);
    let count = Arc::clone(&acquired);
    let mut take_guard = move || -> std::result::Result<Guard, String> {
        count.fetch_add(1, Ordering::SeqCst);
        let now = held.fetch_add(1, Ordering::SeqCst) + 1;
        seen_peak.fetch_max(now, Ordering::SeqCst);
        Ok(Box::new(Held(Arc::clone(&held))) as Guard)
    };

    let downloaded = Downloader::with_policy(agent(), fast_policy())
        .download(
            Request::new([server.url()], &destination)
                .expected_sha256(expected)
                .guard(&mut take_guard),
        )
        .expect("download should complete with guards");

    assert_eq!(downloaded.bytes, 200_000);
    assert_eq!(acquired.load(Ordering::SeqCst), 2, "两次尝试各取一次守卫");
    assert_eq!(peak.load(Ordering::SeqCst), 1, "一次只应持有一个守卫");
    assert_eq!(active.load(Ordering::SeqCst), 0, "返回前必须释放守卫");
}

#[test]
fn caller_supplied_range_headers_are_ignored_and_custom_headers_survive() {
    let data = sample(1000);
    let served = data.clone();
    let server = start(move |request, _| range_reply(request, &served, "\"v1\""));
    let temp = TempRoot::new("caller-range");
    let destination = temp.join("artifact.bin");

    let downloaded = Downloader::new(agent())
        .download(
            Request::new([server.url()], &destination)
                .expected_sha256(content_hash(&data))
                .header("Range", "bytes=500-")
                .header("If-Range", "\"stale\"")
                .header("X-Test", "kept"),
        )
        .expect("caller range headers must not move the download offset");

    assert_eq!(downloaded.bytes, 1000);
    let request = &server.requests()[0];
    assert_eq!(request.header("range"), None);
    assert_eq!(request.header("if-range"), None);
    assert_eq!(request.header("x-test"), Some("kept"));
}

#[test]
fn downloads_verifies_digest_and_reports_progress() {
    let data = sample(200_000);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, _| range_reply(request, &served, "\"etag-1\""));
    let temp = TempRoot::new("complete");
    let destination = temp.join("artifact.bin");

    let mut seen = Vec::new();
    let mut callback = |progress: Progress| seen.push(progress);
    let downloaded = Downloader::new(agent())
        .download(
            Request::new([server.url()], &destination)
                .expected_sha256(expected.clone())
                .on_progress(&mut callback),
        )
        .expect("download should complete");
    drop(callback);

    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    assert_eq!(downloaded.sha256, expected);
    assert_eq!(downloaded.bytes, 200_000);
    assert!(!downloaded.already_present);
    assert!(!seen.is_empty());
    assert_eq!(
        seen.first().copied(),
        Some(Progress {
            downloaded: 0,
            total: None
        })
    );
    assert!(seen.iter().any(|progress| progress.total == Some(200_000)));
    assert_eq!(
        seen.last().copied(),
        Some(Progress {
            downloaded: 200_000,
            total: Some(200_000)
        })
    );
    assert_gone(&appended(&destination, ".part"));
    assert_gone(&appended(&destination, ".part.json"));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].header("accept-encoding"), Some("identity"));
    assert_eq!(requests[0].header("range"), None);
}

#[test]
fn mid_body_disconnect_retries_and_resumes_within_same_call() {
    let data = sample(200_000);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, index| {
        let reply = range_reply(request, &served, "\"v1\"");
        if index == 0 {
            reply.cut(32 * 1024)
        } else {
            reply
        }
    });
    let temp = TempRoot::new("disconnect");
    let destination = temp.join("artifact.bin");

    let downloaded = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(expected));

    assert!(
        downloaded.is_ok(),
        "断线后应在同一次调用内续传完成：{downloaded:?}"
    );
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 2, "只应重试一次");
    assert_eq!(requests[0].header("range"), None);
    assert_eq!(requests[1].header("range"), Some("bytes=32768-"));
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
}

#[test]
fn cancellation_keeps_the_partial_for_a_later_resume() {
    let data = sample(100_000);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, index| {
        let reply = range_reply(request, &served, "\"v1\"");
        if index == 0 { reply.cut(20) } else { reply }
    });
    let temp = TempRoot::new("resume");
    let destination = temp.join("artifact.bin");
    let part = appended(&destination, ".part");
    let cancel = AtomicBool::new(false);

    let mut stop_after_first_chunk = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .expected_sha256(expected.clone())
            .on_progress(&mut stop_after_first_chunk)
            .cancel_when(&cancel),
    );
    assert!(
        matches!(first, Err(Error::Cancelled)),
        "意外结果：{first:?}"
    );
    assert_eq!(fs::metadata(&part).expect("partial remains").len(), 20);

    let second = Downloader::new(agent())
        .download(Request::new([server.url()], &destination).expected_sha256(expected))
        .expect("second call should resume");
    assert_eq!(second.resumed_from, 20);
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("range"), Some("bytes=20-"));
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
}

#[test]
fn changed_validator_on_206_discards_the_partial_instead_of_splicing() {
    let first_version = sample(100);
    let second_version: Vec<u8> = first_version
        .iter()
        .map(|byte| byte.wrapping_add(1))
        .collect();
    let expected = content_hash(&second_version);
    let served_first = first_version.clone();
    let served_second = second_version.clone();
    let server = start(move |request, index| {
        if index == 0 {
            range_reply(request, &served_first, "\"v1\"").cut(20)
        } else {
            range_reply(request, &served_second, "\"v2\"")
        }
    });
    let temp = TempRoot::new("changed-validator");
    let destination = temp.join("artifact.bin");
    let cancel = AtomicBool::new(false);

    let mut stop = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .expected_sha256(expected.clone())
            .on_progress(&mut stop)
            .cancel_when(&cancel),
    );
    assert!(matches!(first, Err(Error::Cancelled)));

    let second = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(expected))
        .expect("换验证器后应安全重下");
    assert_eq!(second.resumed_from, 0, "换验证器后旧分片没有复用");
    assert_eq!(
        fs::read(&destination).expect("read downloaded file"),
        second_version
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[1].header("range"), Some("bytes=20-"));
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
    assert_eq!(requests[2].header("range"), None);
}

#[test]
fn server_ignoring_range_replaces_the_partial_from_zero() {
    let data = sample(100);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, index| {
        if index == 0 {
            range_reply(request, &served, "\"v1\"").cut(20)
        } else {
            Reply::new(200, served.clone()).header("ETag", "\"v1\"")
        }
    });
    let temp = TempRoot::new("ignored-range");
    let destination = temp.join("artifact.bin");
    let cancel = AtomicBool::new(false);
    let mut stop = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .expected_sha256(expected.clone())
            .on_progress(&mut stop)
            .cancel_when(&cancel),
    );
    assert!(matches!(first, Err(Error::Cancelled)));

    let second = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(expected))
        .expect("200 response should be restarted from zero");
    assert_eq!(second.resumed_from, 0, "200 重下没有复用旧分片");
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("range"), Some("bytes=20-"));
}

#[test]
fn wrong_content_range_start_resets_and_replays_without_range() {
    let data = sample(100);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, index| match index {
        0 => range_reply(request, &served, "\"v1\"").cut(20),
        1 => Reply::new(206, served.clone())
            .header("ETag", "\"v1\"")
            .header("Content-Range", format!("bytes 0-99/{}", served.len())),
        _ => range_reply(request, &served, "\"v1\""),
    });
    let temp = TempRoot::new("bad-range");
    let destination = temp.join("artifact.bin");
    let cancel = AtomicBool::new(false);
    let mut stop = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .expected_sha256(expected.clone())
            .on_progress(&mut stop)
            .cancel_when(&cancel),
    );
    assert!(matches!(first, Err(Error::Cancelled)));

    let second = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(expected))
        .expect("错误 Content-Range 后应丢弃分片重下");
    assert_eq!(second.resumed_from, 0, "错范围重下没有复用旧分片");
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[1].header("range"), Some("bytes=20-"));
    assert_eq!(requests[2].header("range"), None);
}

#[test]
fn unsatisfied_range_resets_the_partial_and_fetches_from_zero() {
    let data = sample(100);
    let expected = content_hash(&data);
    let served = data.clone();
    let server = start(move |request, index| match index {
        0 => range_reply(request, &served, "\"v1\"").cut(20),
        1 => Reply::new(416, Vec::new())
            .header("ETag", "\"v1\"")
            .header("Content-Range", format!("bytes */{}", served.len())),
        _ => range_reply(request, &served, "\"v1\""),
    });
    let temp = TempRoot::new("416");
    let destination = temp.join("artifact.bin");
    let cancel = AtomicBool::new(false);
    let mut stop = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .expected_sha256(expected.clone())
            .on_progress(&mut stop)
            .cancel_when(&cancel),
    );
    assert!(matches!(first, Err(Error::Cancelled)));

    let second = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(expected))
        .expect("416 后应重来而不是拼字节");
    assert_eq!(second.resumed_from, 0, "416 后重下没有复用旧分片");
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].header("range"), None);
}

#[test]
fn retryable_statuses_back_off_and_honor_retry_after() {
    let data = b"eventually good".to_vec();
    let served = data.clone();
    let server = start(move |request, index| match index {
        0 => Reply::new(500, b"server hiccup".to_vec()),
        1 => Reply::new(429, b"slow down".to_vec()).header("Retry-After", "1"),
        _ => range_reply(request, &served, "\"v1\""),
    });
    let temp = TempRoot::new("retry");
    let destination = temp.join("artifact.bin");
    let started = Instant::now();

    let downloaded = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(content_hash(&data)));

    assert!(downloaded.is_ok(), "可重试状态后应成功：{downloaded:?}");
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    assert_eq!(server.requests().len(), 3);
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "应遵守 Retry-After"
    );
}

#[test]
fn not_found_switches_to_the_next_source_without_retrying_it() {
    let data = b"mirror content".to_vec();
    let served = data.clone();
    let server = start(move |request, _| {
        if request.target == "/first" {
            Reply::new(404, b"missing".to_vec())
        } else {
            range_reply(request, &served, "\"v1\"")
        }
    });
    let temp = TempRoot::new("failover");
    let destination = temp.join("artifact.bin");
    let sources = [server.at("first"), server.at("second")];

    let downloaded = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new(sources, &destination).expected_sha256(content_hash(&data)))
        .expect("第二个来源应成功");
    assert_eq!(downloaded.sha256, content_hash(&data));
    let requests = server.requests();
    assert_eq!(
        requests
            .iter()
            .map(|r| r.target.as_str())
            .collect::<Vec<_>>(),
        ["/first", "/second"]
    );
}

#[test]
fn digest_mismatch_retries_once_from_zero_and_never_commits() {
    let actual = b"actual bytes".to_vec();
    let expected = content_hash(b"expected bytes");
    let served = actual.clone();
    let server = start(move |request, _| range_reply(request, &served, "\"v1\""));
    let temp = TempRoot::new("digest");
    let destination = temp.join("artifact.bin");

    let error = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination).expected_sha256(expected))
        .expect_err("digest mismatch must fail");

    assert!(
        matches!(error, Error::DigestMismatch { .. }),
        "意外错误：{error:?}"
    );
    assert!(!destination.exists(), "摘要不符的字节不能换入目标");
    assert_gone(&appended(&destination, ".part"));
    assert_eq!(server.requests().len(), 2, "摘要不符后只再从头试一次");
}

#[test]
fn already_present_destination_with_matching_digest_makes_no_request() {
    let data = b"already here".to_vec();
    let temp = TempRoot::new("present");
    let destination = temp.join("artifact.bin");
    fs::write(&destination, &data).expect("write existing destination");
    let server = start(|_, _| Reply::new(500, Vec::new()));

    let downloaded = Downloader::new(agent())
        .download(Request::new([server.url()], &destination).expected_sha256(content_hash(&data)))
        .expect("matching destination is already complete");

    assert!(downloaded.already_present);
    assert_eq!(downloaded.sha256, content_hash(&data));
    assert_eq!(downloaded.bytes, data.len() as u64);
    assert!(server.requests().is_empty(), "已完整的目标不应发请求");
}

#[test]
fn mismatched_existing_destination_is_replaced_after_the_new_download() {
    let data = b"new content".to_vec();
    let served = data.clone();
    let server = start(move |request, _| range_reply(request, &served, "\"v2\""));
    let temp = TempRoot::new("replace-destination");
    let destination = temp.join("artifact.bin");
    fs::write(&destination, b"old content").expect("write old destination");

    let downloaded = Downloader::new(agent())
        .download(Request::new([server.url()], &destination).expected_sha256(content_hash(&data)))
        .expect("mismatched destination should be replaced");

    assert!(!downloaded.already_present);
    assert_eq!(
        fs::read(&destination).expect("read replaced destination"),
        data
    );
}

#[test]
fn validators_alone_allow_a_resume_without_an_expected_digest() {
    let data = sample(100_000);
    let served = data.clone();
    let server = start(move |request, index| {
        let reply = range_reply(request, &served, "\"v1\"");
        if index == 0 { reply.cut(20) } else { reply }
    });
    let temp = TempRoot::new("validator-resume");
    let destination = temp.join("artifact.bin");
    let cancel = AtomicBool::new(false);
    let mut stop = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .on_progress(&mut stop)
            .cancel_when(&cancel),
    );
    assert!(matches!(first, Err(Error::Cancelled)));

    let second = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination))
        .expect("validators should allow resume without a digest");
    assert_eq!(second.resumed_from, 20);
    assert_eq!(second.sha256, content_hash(&data));
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("range"), Some("bytes=20-"));
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
}

#[test]
fn missing_validators_and_digest_refuse_to_append_to_an_untrusted_partial() {
    let data = sample(100);
    let served = data.clone();
    let server = start(move |_request, index| {
        if index == 0 {
            Reply::new(200, served.clone()).cut(20)
        } else {
            Reply::new(200, served.clone())
        }
    });
    let temp = TempRoot::new("untrusted-partial");
    let destination = temp.join("artifact.bin");
    let cancel = AtomicBool::new(false);
    let mut stop = |progress: Progress| {
        if progress.downloaded > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let first = Downloader::new(agent()).download(
        Request::new([server.url()], &destination)
            .on_progress(&mut stop)
            .cancel_when(&cancel),
    );
    assert!(matches!(first, Err(Error::Cancelled)));

    let second = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination))
        .expect("restart should still complete");
    assert_eq!(second.resumed_from, 0);
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].header("range"),
        None,
        "无验证器且无摘要时不得 Range 续传"
    );
}

#[test]
fn unknown_total_without_content_length_finishes_in_one_request() {
    let data = sample(12_345);
    let served = data.clone();
    let server = start(move |_request, _| Reply::new(200, served.clone()).without_length());
    let temp = TempRoot::new("unknown-total");
    let destination = temp.join("artifact.bin");

    let downloaded = Downloader::with_policy(agent(), fast_policy())
        .download(Request::new([server.url()], &destination))
        .expect("close-delimited body with unknown total should finish");

    assert_eq!(downloaded.bytes, 12_345);
    assert_eq!(downloaded.sha256, content_hash(&data));
    assert_eq!(fs::read(&destination).expect("read downloaded file"), data);
    assert_eq!(server.requests().len(), 1, "未知总长完成后不应再次请求");
}

#[test]
fn a_second_writer_gets_busy_while_the_lock_is_held() {
    let temp = TempRoot::new("busy");
    let destination = temp.join("artifact.bin");
    let lock = appended(&destination, ".part.lock");
    let _held = lock_within(&lock, Duration::from_millis(100), "test download").expect("take lock");
    let mut policy = fast_policy();
    policy.lock_wait = Duration::from_millis(100);

    let error = Downloader::with_policy(agent(), policy)
        .download(Request::new(["http://127.0.0.1:1/asset"], &destination))
        .expect_err("lock must reject the second writer");

    assert!(matches!(error, Error::Busy { .. }), "意外错误：{error:?}");
}

#[test]
fn empty_response_body_is_a_valid_zero_byte_download() {
    let data = Vec::new();
    let server = start(|request, _| range_reply(request, &[], "\"empty\""));
    let temp = TempRoot::new("empty");
    let destination = temp.join("artifact.bin");

    let downloaded = Downloader::new(agent())
        .download(Request::new([server.url()], &destination).expected_sha256(content_hash(&data)))
        .expect("zero-byte body should succeed");

    assert_eq!(downloaded.bytes, 0);
    assert_eq!(downloaded.sha256, content_hash(&data));
    assert_eq!(fs::read(&destination).expect("read empty file"), data);
}
