//! 目的：下载状态机——每次 GET 只做一次尝试；失败分类、进度账与来源轮换在这里统一裁决。

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use solomni_kernel::kernel::api::lock::lock_within;

use crate::error::{Error, Result};
use crate::state::{
    ContentRange, PartialState, Validators, content_encoding, content_length, content_range,
    hash_file, load_state, part_exists_and_len, partial_paths, remove_if_exists, retry_after,
    save_state,
};
use crate::{Downloaded, Downloader, Guard, Policy, Progress, Request};

type ProgressCallback<'a> = &'a mut (dyn FnMut(Progress) + 'a);
type GuardCallback<'a> = &'a mut (dyn FnMut() -> std::result::Result<Guard, String> + 'a);

impl Downloader {
    /// 目的：用调用方的 `ureq::Agent` 建下载器；TLS、代理与全局超时归 Agent。
    pub fn new(agent: ureq::Agent) -> Self {
        Self::with_policy(agent, Policy::default())
    }

    /// 目的：使用明确的退避、读超时与锁等待策略；零值通常只用于测试。
    pub fn with_policy(agent: ureq::Agent, policy: Policy) -> Self {
        Self { agent, policy }
    }

    /// 目的：下载一个资产。分片与状态只在完整且摘要通过后换入目标，失败保留可续状态。
    pub fn download(&self, request: Request<'_>) -> Result<Downloaded> {
        let Request {
            sources,
            destination,
            expected_sha256,
            headers,
            mut progress,
            cancel,
            mut guard,
        } = request;
        let sources: Vec<String> = sources
            .into_iter()
            .map(|source| source.trim().to_owned())
            .collect();
        if sources.is_empty() || sources.iter().any(String::is_empty) {
            return Err(Error::InvalidRequest(
                "至少需要一个非空的下载来源".to_owned(),
            ));
        }
        let expected = normalize_digest(expected_sha256)?;
        let destination = std::path::absolute(&destination).map_err(|error| Error::Io {
            path: destination.clone(),
            action: "解析目标路径",
            source: error,
        })?;
        if destination.file_name().is_none() || destination.is_dir() {
            return Err(Error::InvalidRequest(format!(
                "下载目标必须是文件路径：{}",
                destination.display()
            )));
        }
        let (part, state_path, lock_path) = partial_paths(&destination);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error(parent, "创建下载目录", error))?;
        }
        let _lock =
            lock_within(&lock_path, self.policy.lock_wait, "下载目标").map_err(|message| {
                Error::Busy {
                    path: lock_path.clone(),
                    message,
                }
            })?;

        if let Some(expected) = expected.as_deref()
            && destination.is_file()
        {
            let actual = hash_file(&destination)
                .map_err(|error| io_error(&destination, "读取已有目标", error))?;
            if actual == expected {
                clear_partial(&part, &state_path)?;
                let bytes = fs::metadata(&destination)
                    .map_err(|error| io_error(&destination, "读取目标大小", error))?
                    .len();
                return Ok(Downloaded {
                    path: destination,
                    bytes,
                    sha256: actual,
                    resumed_from: 0,
                    already_present: true,
                });
            }
        }

        let mut state = load_state(&state_path).filter(|state| state.sha256 == expected);
        let mut part_len =
            part_exists_and_len(&part).map_err(|error| io_error(&part, "读取分片", error))?;
        if state.is_none() || part_len.unwrap_or(0) == 0 {
            if state.is_none() && part_len.unwrap_or(0) > 0 {
                clear_partial(&part, &state_path)?;
                part_len = None;
            } else if part_len == Some(0) {
                clear_partial(&part, &state_path)?;
                part_len = None;
                state = None;
            }
        }
        if state.as_ref().is_some_and(|state| {
            state
                .total
                .is_some_and(|total| part_len.unwrap_or(0) > total)
        }) {
            clear_partial(&part, &state_path)?;
            state = None;
            part_len = None;
        }

        let mut source_index = 0usize;
        if let Some(saved) = state.as_ref() {
            if expected.is_none() && !sources.iter().any(|url| url == &saved.source) {
                clear_partial(&part, &state_path)?;
                state = None;
                part_len = None;
            } else if let Some(index) = sources.iter().position(|url| url == &saved.source) {
                source_index = index;
            }
        }

        let can_reuse_partial = part_len.unwrap_or(0) > 0
            && (expected.is_some()
                || state
                    .as_ref()
                    .is_some_and(|state| state.validators.if_range().is_some()));
        let mut resumed_from = if can_reuse_partial {
            part_len.unwrap_or(0)
        } else {
            0
        };
        let mut high_water = resumed_from;
        let mut failures = 0u32;
        let mut checksum_restarts = 0u32;

        loop {
            if cancelled(cancel) {
                return Err(Error::Cancelled);
            }
            let current_len = part_exists_and_len(&part)
                .map_err(|error| io_error(&part, "读取分片", error))?
                .unwrap_or(0);
            emit(
                &mut progress,
                current_len,
                state.as_ref().and_then(|state| state.total),
            );

            if state
                .as_ref()
                .is_some_and(|state| state.total == Some(current_len))
            {
                match self.finish(&destination, &part, &state_path, expected.as_deref()) {
                    Ok(mut downloaded) => {
                        downloaded.resumed_from = resumed_from;
                        return Ok(downloaded);
                    }
                    Err(error) if matches!(error, Error::DigestMismatch { .. }) => {
                        clear_partial(&part, &state_path)?;
                        state = None;
                        high_water = 0;
                        failures = 0;
                        if checksum_restarts == 0 {
                            checksum_restarts = 1;
                            continue;
                        }
                        return Err(error);
                    }
                    Err(error) => return Err(error),
                }
            }

            let url = sources[source_index].clone();
            let attempt = self.attempt(
                &url,
                &expected,
                &headers,
                &part,
                &state_path,
                &mut state,
                &mut high_water,
                &mut progress,
                cancel,
                &mut guard,
            );
            // 任何一次重置都经 high_water=0 表达；重新下完的字节不算“续用了第一次的前缀”。
            if high_water == 0 {
                resumed_from = 0;
            }
            match attempt {
                Attempt::Complete => {
                    let len = part_exists_and_len(&part)
                        .map_err(|error| io_error(&part, "读取分片", error))?
                        .unwrap_or(0);
                    if let Some(state) = state.as_mut()
                        && state.total.is_none()
                    {
                        state.total = Some(len);
                    }
                    if len > high_water {
                        high_water = len;
                        failures = 0;
                    }
                    emit(&mut progress, len, Some(len));
                    continue;
                }
                Attempt::Partial => {
                    let len = part_exists_and_len(&part)
                        .map_err(|error| io_error(&part, "读取分片", error))?
                        .unwrap_or(0);
                    if len > high_water {
                        high_water = len;
                        failures = 0;
                    }
                    emit(
                        &mut progress,
                        len,
                        state.as_ref().and_then(|state| state.total),
                    );
                    continue;
                }
                Attempt::Retry { error, retry_after } => {
                    let len = part_exists_and_len(&part)
                        .map_err(|error| io_error(&part, "读取分片", error))?
                        .unwrap_or(0);
                    if len > high_water {
                        high_water = len;
                        failures = 0;
                        continue;
                    }
                    failures = failures.saturating_add(1);
                    if failures >= self.policy.max_failures_without_progress.max(1) {
                        if source_index + 1 < sources.len() {
                            source_index += 1;
                            failures = 0;
                            continue;
                        }
                        return Err(Error::AllSourcesFailed {
                            tried: sources.len(),
                            last: Box::new(error),
                        });
                    }
                    let delay = retry_after.unwrap_or_else(|| backoff(&self.policy, failures));
                    if !sleep_with_cancel(delay, cancel) {
                        return Err(Error::Cancelled);
                    }
                }
                Attempt::Fatal(error) => {
                    if source_index + 1 < sources.len() {
                        source_index += 1;
                        failures = 0;
                        continue;
                    }
                    return Err(Error::AllSourcesFailed {
                        tried: sources.len(),
                        last: Box::new(error),
                    });
                }
                Attempt::Local(error) => return Err(error),
                Attempt::Cancelled => return Err(Error::Cancelled),
            }
        }
    }

    fn finish(
        &self,
        destination: &Path,
        part: &Path,
        state_path: &Path,
        expected: Option<&str>,
    ) -> Result<Downloaded> {
        let actual = hash_file(part).map_err(|error| io_error(part, "计算下载摘要", error))?;
        if let Some(expected) = expected
            && actual != expected
        {
            return Err(Error::DigestMismatch {
                path: destination.to_path_buf(),
                expected: expected.to_owned(),
                actual,
            });
        }
        let bytes = fs::metadata(part)
            .map_err(|error| io_error(part, "读取分片大小", error))?
            .len();
        fs::rename(part, destination)
            .map_err(|error| io_error(destination, "换入下载目标", error))?;
        let _ = remove_if_exists(state_path);
        Ok(Downloaded {
            path: destination.to_path_buf(),
            bytes,
            sha256: actual,
            resumed_from: 0,
            already_present: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &self,
        url: &str,
        expected: &Option<String>,
        extra_headers: &[(String, String)],
        part: &Path,
        state_path: &Path,
        state: &mut Option<PartialState>,
        high_water: &mut u64,
        progress: &mut Option<ProgressCallback<'_>>,
        cancel: Option<&AtomicBool>,
        guard: &mut Option<GuardCallback<'_>>,
    ) -> Attempt {
        let mut offset = match part_exists_and_len(part) {
            Ok(len) => len.unwrap_or(0),
            Err(error) => return Attempt::Local(io_error(part, "读取分片", error)),
        };
        let mut if_range = None;

        if offset > 0 {
            let prepared = state.as_ref().map(|state| {
                (
                    state.source == url,
                    state.validators.if_range().map(str::to_owned),
                    state.total,
                )
            });
            let (same_source, validator, total) = match prepared {
                Some(value) => value,
                None => {
                    if let Err(error) = reset_partial(part, state_path, state, high_water) {
                        return Attempt::Local(error);
                    }
                    offset = 0;
                    (false, None, None)
                }
            };
            let can_resume = expected.is_some() || (same_source && validator.is_some());
            if offset > 0 && (!can_resume || total.is_some_and(|total| offset > total)) {
                if let Err(error) = reset_partial(part, state_path, state, high_water) {
                    return Attempt::Local(error);
                }
                offset = 0;
            } else if same_source {
                if_range = validator;
            }
        }

        let mut request = self.agent.get(url);
        for (name, value) in extra_headers {
            // 范围与编码头由状态机裁决，调用方的同名头不得改写偏移或压缩表示。
            if name.eq_ignore_ascii_case("accept-encoding")
                || name.eq_ignore_ascii_case("range")
                || name.eq_ignore_ascii_case("if-range")
            {
                continue;
            }
            request = request.header(name.as_str(), value.as_str());
        }
        request = request.header("Accept-Encoding", "identity");
        if offset > 0 {
            request = request.header("Range", format!("bytes={offset}-"));
            if let Some(validator) = if_range.as_deref() {
                request = request.header("If-Range", validator);
            }
        }
        let mut config = request.config().http_status_as_error(false);
        if let Some(timeout) = self.policy.read_timeout {
            config = config.timeout_per_read(Some(timeout));
        }
        let _guard = match guard.as_deref_mut() {
            Some(acquire) => match acquire() {
                Ok(guard) => Some(guard),
                Err(message) => return Attempt::Local(Error::Guard(message)),
            },
            None => None,
        };
        let response = config.build().call();
        let mut response = match response {
            Ok(response) => response,
            Err(ureq::Error::StatusCode(status)) => {
                return if retryable_status(status) {
                    Attempt::Retry {
                        error: Error::Http {
                            url: url.to_owned(),
                            status,
                            retryable: true,
                            retry_after: None,
                        },
                        retry_after: None,
                    }
                } else {
                    Attempt::Fatal(Error::Http {
                        url: url.to_owned(),
                        status,
                        retryable: false,
                        retry_after: None,
                    })
                };
            }
            Err(error) => {
                let retryable = retryable_transport(&error);
                let error = Error::Transport {
                    url: url.to_owned(),
                    message: error.to_string(),
                    retryable,
                };
                return if retryable {
                    Attempt::Retry {
                        error,
                        retry_after: None,
                    }
                } else {
                    Attempt::Fatal(error)
                };
            }
        };
        let status = response.status().as_u16();
        let headers = response.headers().clone();

        if status == 416 {
            if let Err(error) = reset_partial(part, state_path, state, high_water) {
                return Attempt::Local(error);
            }
            return Attempt::Retry {
                error: Error::InvalidResponse {
                    url: url.to_owned(),
                    message: "Range 不被满足，已丢弃分片并从头重试".to_owned(),
                },
                retry_after: None,
            };
        }
        if status != 200 && status != 206 {
            let retryable = retryable_status(status);
            let hint = if retryable {
                retry_after(&headers, SystemTime::now())
            } else {
                None
            };
            let error = Error::Http {
                url: url.to_owned(),
                status,
                retryable,
                retry_after: hint,
            };
            return if retryable {
                Attempt::Retry {
                    error,
                    retry_after: hint,
                }
            } else {
                Attempt::Fatal(error)
            };
        }
        if let Some(encoding) = content_encoding(&headers)
            && encoding != "identity"
        {
            return invalid_response(
                part,
                state_path,
                state,
                high_water,
                url,
                "内容编码不是 identity，字节范围不能安全复用",
            );
        }

        let validators = Validators::from_headers(&headers);
        let (total, append, expected_end) = if status == 206 {
            let Some(ContentRange::Bytes {
                start,
                end,
                total: Some(total),
            }) = content_range(&headers)
            else {
                return invalid_response(
                    part,
                    state_path,
                    state,
                    high_water,
                    url,
                    "206 缺少可用的 Content-Range",
                );
            };
            if start != offset || end < start || total <= end {
                return invalid_response(
                    part,
                    state_path,
                    state,
                    high_water,
                    url,
                    "206 的 Content-Range 与本地断点不符",
                );
            }
            let segment = end - start + 1;
            if content_length(&headers).is_some_and(|length| length != segment) {
                return invalid_response(
                    part,
                    state_path,
                    state,
                    high_water,
                    url,
                    "206 的 Content-Length 与 Content-Range 不符",
                );
            }
            if offset > 0
                && let Some(old) = state.as_ref()
            {
                if old.source == url
                    && !old.validators.is_empty()
                    && !old.validators.matches(&validators)
                {
                    return invalid_response(
                        part,
                        state_path,
                        state,
                        high_water,
                        url,
                        "验证器变了，拒绝拼接旧分片",
                    );
                }
                if old.total.is_some_and(|old_total| old_total != total) {
                    return invalid_response(
                        part,
                        state_path,
                        state,
                        high_water,
                        url,
                        "总长度变了，拒绝拼接旧分片",
                    );
                }
            }
            (Some(total), offset > 0, Some(end))
        } else {
            let total = content_length(&headers);
            if offset > 0 {
                // 200 表示服务端忽略了 Range：截断重下，新的进度必须从 0 计。
                *high_water = 0;
            }
            (total, false, None)
        };

        let mut file = match OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(part)
        {
            Ok(file) => file,
            Err(error) => return Attempt::Local(io_error(part, "打开下载分片", error)),
        };
        let next_state = PartialState::new(expected.clone(), url.to_owned(), total, validators);
        if let Err(error) = save_state(state_path, &next_state) {
            return Attempt::Local(io_error(state_path, "保存续传状态", error));
        }
        *state = Some(next_state);

        let base = if status == 206 { offset } else { 0 };
        let read_limit = total.map(|total| total.saturating_sub(base));
        let mut written = 0u64;
        let mut read_error = None;
        let mut buffer = [0u8; 64 * 1024];
        let mut reader = response.body_mut().as_reader();
        loop {
            if cancelled(cancel) {
                let _ = file.sync_all();
                return Attempt::Cancelled;
            }
            let remaining = match read_limit {
                Some(limit) if written >= limit => break,
                Some(limit) => (limit - written).min(buffer.len() as u64) as usize,
                None => buffer.len(),
            };
            match reader.read(&mut buffer[..remaining]) {
                Ok(0) => break,
                Ok(count) => {
                    if let Err(error) = file.write_all(&buffer[..count]) {
                        return Attempt::Local(io_error(part, "写入下载分片", error));
                    }
                    written += count as u64;
                    emit(progress, base + written, total);
                }
                Err(error) => {
                    read_error = Some(error);
                    break;
                }
            }
        }
        let synced = file.sync_all();
        drop(file);
        if let Err(error) = synced {
            return Attempt::Local(io_error(part, "落盘下载分片", error));
        }
        if let Some(error) = read_error {
            return Attempt::Retry {
                error: Error::Transport {
                    url: url.to_owned(),
                    message: error.to_string(),
                    retryable: true,
                },
                retry_after: None,
            };
        }

        let length = match part_exists_and_len(part) {
            Ok(Some(length)) => length,
            Ok(None) => 0,
            Err(error) => return Attempt::Local(io_error(part, "读取分片", error)),
        };
        if let Some(total) = total {
            if length == total {
                Attempt::Complete
            } else if length > total {
                invalid_response(
                    part,
                    state_path,
                    state,
                    high_water,
                    url,
                    "写入后分片超过已知总长",
                )
            } else if let Some(end) = expected_end
                && length == end + 1
            {
                Attempt::Partial
            } else {
                invalid_response(
                    part,
                    state_path,
                    state,
                    high_water,
                    url,
                    "响应体比声明的长度短",
                )
            }
        } else if status == 200 {
            Attempt::Complete
        } else {
            invalid_response(part, state_path, state, high_water, url, "206 缺少总长度")
        }
    }
}

enum Attempt {
    Complete,
    Partial,
    Retry {
        error: Error,
        retry_after: Option<Duration>,
    },
    Fatal(Error),
    Local(Error),
    Cancelled,
}

fn normalize_digest(raw: Option<String>) -> Result<Option<String>> {
    let Some(raw) = raw else { return Ok(None) };
    let digest = raw.trim().to_ascii_lowercase();
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::InvalidRequest(
            "expected_sha256 必须是 64 位十六进制 SHA-256".to_owned(),
        ));
    }
    Ok(Some(digest))
}

fn invalid_response(
    part: &Path,
    state_path: &Path,
    state: &mut Option<PartialState>,
    high_water: &mut u64,
    url: &str,
    message: &str,
) -> Attempt {
    if let Err(error) = reset_partial(part, state_path, state, high_water) {
        return Attempt::Local(error);
    }
    Attempt::Retry {
        error: Error::InvalidResponse {
            url: url.to_owned(),
            message: message.to_owned(),
        },
        retry_after: None,
    }
}

fn reset_partial(
    part: &Path,
    state_path: &Path,
    state: &mut Option<PartialState>,
    high_water: &mut u64,
) -> Result<()> {
    clear_partial(part, state_path)?;
    *state = None;
    *high_water = 0;
    Ok(())
}

fn clear_partial(part: &Path, state_path: &Path) -> Result<()> {
    remove_if_exists(part).map_err(|error| io_error(part, "删除下载分片", error))?;
    remove_if_exists(state_path).map_err(|error| io_error(state_path, "删除续传状态", error))?;
    Ok(())
}

fn backoff(policy: &Policy, failures: u32) -> Duration {
    let factor = 1u32
        .checked_shl(failures.saturating_sub(1).min(31))
        .unwrap_or(u32::MAX);
    policy
        .retry_base_delay
        .saturating_mul(factor)
        .min(policy.retry_max_delay)
}

fn sleep_with_cancel(delay: Duration, cancel: Option<&AtomicBool>) -> bool {
    let started = Instant::now();
    loop {
        if cancelled(cancel) {
            return false;
        }
        let remaining = delay.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(Duration::from_millis(50)));
    }
}

fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn emit(progress: &mut Option<ProgressCallback<'_>>, downloaded: u64, total: Option<u64>) {
    if let Some(callback) = progress.as_deref_mut() {
        callback(Progress { downloaded, total });
    }
}

fn retryable_status(status: u16) -> bool {
    matches!(status, 408 | 425 | 429 | 500..=599)
}

fn retryable_transport(error: &ureq::Error) -> bool {
    matches!(
        error,
        ureq::Error::Timeout(_)
            | ureq::Error::HostNotFound
            | ureq::Error::ConnectionFailed
            | ureq::Error::Io(_)
            | ureq::Error::Protocol(_)
            | ureq::Error::BodyStalled
    )
}

fn io_error(path: &Path, action: &'static str, source: io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        action,
        source,
    }
}
