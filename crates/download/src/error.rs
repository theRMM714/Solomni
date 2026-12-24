//! 目的：下载器的结构化错误；调用方据此判断是请求错、网络错、冲突还是内容不符。

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

pub type Result<T> = std::result::Result<T, Error>;

/// 一次下载失败的原因。错误不携带产品文案；`Display` 只给通用说明。
#[derive(Debug)]
pub enum Error {
    InvalidRequest(String),
    Cancelled,
    /// 调用方提供的每次请求守卫（例如并发许可）拒绝或获取失败。
    Guard(String),
    Busy {
        path: PathBuf,
        message: String,
    },
    Io {
        path: PathBuf,
        action: &'static str,
        source: std::io::Error,
    },
    Transport {
        url: String,
        message: String,
        retryable: bool,
    },
    Http {
        url: String,
        status: u16,
        retryable: bool,
        retry_after: Option<Duration>,
    },
    InvalidResponse {
        url: String,
        message: String,
    },
    DigestMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    AllSourcesFailed {
        tried: usize,
        last: Box<Error>,
    },
}

impl Error {
    /// 目的：这次失败是否值得对同一来源继续尝试；连续失败次数仍由下载策略限制。
    pub fn retryable(&self) -> bool {
        match self {
            Error::Transport { retryable, .. } | Error::Http { retryable, .. } => *retryable,
            Error::InvalidResponse { .. } => true,
            _ => false,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidRequest(s) => write!(f, "下载请求无效：{s}"),
            Error::Cancelled => write!(f, "下载已取消"),
            Error::Guard(message) => write!(f, "下载请求被准入守卫拒绝：{message}"),
            Error::Busy { path, message } => {
                write!(f, "目标被另一个下载占用（{}）：{message}", path.display())
            }
            Error::Io {
                path,
                action,
                source,
            } => write!(f, "{action} {} 失败：{source}", path.display()),
            Error::Transport { url, message, .. } => write!(f, "下载 {url} 失败：{message}"),
            Error::Http { url, status, .. } => write!(f, "下载 {url} 返回 HTTP {status}"),
            Error::InvalidResponse { url, message } => {
                write!(f, "{url} 的响应不能安全续传：{message}")
            }
            Error::DigestMismatch {
                path,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "{} 的 sha256 不符：期望 {expected}，实际 {actual}",
                    path.display()
                )
            }
            Error::AllSourcesFailed { tried, last } => {
                write!(f, "{tried} 个来源都下载失败：{last}")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            Error::AllSourcesFailed { last, .. } => Some(last.as_ref()),
            _ => None,
        }
    }
}
