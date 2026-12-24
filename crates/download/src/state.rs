//! 目的：分片旁的持久化状态、HTTP 响应头解析与摘要计算；状态损坏或版本不符时按“没有状态”处理。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use solomni_kernel::kernel::api::hash::Sha256;
use ureq::http::HeaderMap;

const STATE_FORMAT: u32 = 1;

/// 目的：同一条目标路径的三个伴随文件——分片、续传状态、单写者锁。
pub(crate) fn partial_paths(destination: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let with = |suffix: &str| {
        let mut name = destination.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    (with(".part"), with(".part.json"), with(".part.lock"))
}

pub(crate) fn part_exists_and_len(part: &Path) -> io::Result<Option<u64>> {
    match fs::metadata(part) {
        Ok(meta) if meta.is_file() => Ok(Some(meta.len())),
        Ok(_) => Err(io::Error::other(format!("{} 不是普通文件", part.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// 目的：可跨次复用的响应验证器。只有强 ETag 或 Last-Modified 能放进 If-Range。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Validators {
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
}

impl Validators {
    pub fn from_headers(headers: &HeaderMap) -> Self {
        Self {
            etag: header(headers, "etag"),
            last_modified: header(headers, "last-modified"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.etag.is_none() && self.last_modified.is_none()
    }

    /// 目的：If-Range 只接受强 ETag 或 Last-Modified（弱 ETag 按 RFC 不能做范围守卫）。
    pub fn if_range(&self) -> Option<&str> {
        match self.etag.as_deref() {
            Some(etag) if !etag.starts_with("W/") => Some(etag),
            _ => self.last_modified.as_deref(),
        }
    }

    /// 目的：同来源续传时，响应必须仍属于同一份内容；缺失旧验证器视为没验证过。
    pub fn matches(&self, now: &Validators) -> bool {
        if self.is_empty() {
            return false;
        }
        let mut etag_verified = false;
        match (self.etag.as_deref(), now.etag.as_deref()) {
            (Some(old), Some(new)) if old == new => etag_verified = true,
            (Some(_), _) => return false,
            _ => {}
        }
        match (self.last_modified.as_deref(), now.last_modified.as_deref()) {
            (Some(old), Some(new)) if old == new => {}
            (Some(_), _) if !etag_verified => return false,
            _ => {}
        }
        true
    }
}

/// 目的：续传状态——只记录与分片内容绑定的内容身份、来源、总长和验证器；偏移以分片文件长度为准。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PartialState {
    format: u32,
    pub sha256: Option<String>,
    pub source: String,
    pub total: Option<u64>,
    #[serde(flatten)]
    pub validators: Validators,
}

impl PartialState {
    pub fn new(
        sha256: Option<String>,
        source: String,
        total: Option<u64>,
        validators: Validators,
    ) -> Self {
        Self {
            format: STATE_FORMAT,
            sha256,
            source,
            total,
            validators,
        }
    }
}

pub(crate) fn load_state(path: &Path) -> Option<PartialState> {
    let bytes = fs::read(path).ok()?;
    let state: PartialState = serde_json::from_slice(&bytes).ok()?;
    (state.format == STATE_FORMAT).then_some(state)
}

/// 目的：状态先写同目录临时文件、落盘后改名；状态写失败不会把旧分片误指成新内容。
pub(crate) fn save_state(path: &Path, state: &PartialState) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let bytes = serde_json::to_vec(state).map_err(io::Error::other)?;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)?;
    Ok(())
}

/// 目的：按 64 KiB 块计算文件 SHA-256，不把整份文件读入内存。
pub(crate) fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finish_hex())
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_owned())
}

pub(crate) fn content_length(headers: &HeaderMap) -> Option<u64> {
    header(headers, "content-length").and_then(|value| value.parse().ok())
}

pub(crate) fn content_encoding(headers: &HeaderMap) -> Option<String> {
    header(headers, "content-encoding").map(|value| value.to_ascii_lowercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContentRange {
    Bytes {
        start: u64,
        end: u64,
        total: Option<u64>,
    },
    Unsatisfied {
        total: Option<u64>,
    },
}

/// 目的：解析 `Content-Range` 的两种形状；不认识的单位或缺字段一律当作没有，不猜。
pub(crate) fn content_range(headers: &HeaderMap) -> Option<ContentRange> {
    let value = header(headers, "content-range")?;
    let (unit, rest) = value.split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, total) = rest.trim().split_once('/')?;
    let total = match total.trim() {
        "*" => None,
        other => Some(other.parse().ok()?),
    };
    if range.trim() == "*" {
        return Some(ContentRange::Unsatisfied { total });
    }
    let (start, end) = range.trim().split_once('-')?;
    let start: u64 = start.trim().parse().ok()?;
    let end: u64 = end.trim().parse().ok()?;
    if end < start {
        return None;
    }
    Some(ContentRange::Bytes { start, end, total })
}

/// 目的：`Retry-After` 支持秒数与 HTTP-date；过去的时间视为立即重试。
pub(crate) fn retry_after(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
    let value = header(headers, "retry-after")?;
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let when = httpdate::parse_http_date(&value).ok()?;
    Some(when.duration_since(now).unwrap_or(Duration::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_byte_ranges_and_rejects_malformed_ones() {
        assert_eq!(
            content_range_value("bytes 10-19/100"),
            Some(ContentRange::Bytes {
                start: 10,
                end: 19,
                total: Some(100)
            })
        );
        assert_eq!(
            content_range_value("bytes */100"),
            Some(ContentRange::Unsatisfied { total: Some(100) })
        );
        assert_eq!(content_range_value("bytes 20-10/100"), None);
        assert_eq!(content_range_value("items 0-1/2"), None);
        assert_eq!(content_range_value("bytes 0-1/abc"), None);
    }

    fn content_range_value(value: &str) -> Option<ContentRange> {
        let mut headers = HeaderMap::new();
        headers.insert("content-range", value.parse().ok()?);
        content_range(&headers)
    }

    #[test]
    fn retry_after_accepts_seconds_and_http_dates() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "7".parse().unwrap());
        assert_eq!(
            retry_after(&headers, SystemTime::UNIX_EPOCH),
            Some(Duration::from_secs(7))
        );
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        headers.insert(
            "retry-after",
            httpdate::fmt_http_date(when).parse().unwrap(),
        );
        assert_eq!(retry_after(&headers, when), Some(Duration::ZERO));
    }
}
