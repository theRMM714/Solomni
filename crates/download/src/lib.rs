//! 目的：产品无关的同步 HTTP 下载器——把一个资产可靠地下到本地文件。
//! 管：来源轮换、Range 续传、验证器与 `Content-Range` 校验、断线重试、进度/取消与摘要验证。
//! 不管：安装、解包、缓存落点、镜像名单、界面文案或任何具体产品。
//! 联动：传输由调用方给定的 `ureq::Agent` 提供（TLS、代理和超时时长由它决定）；摘要与跨进程锁来自 `solomni-kernel`。

mod engine;
mod error;
mod state;

pub use error::{Error, Result};

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// 同步下载器；保存调用方给的 Agent 与策略，不持有任何产品状态。
#[derive(Clone)]
pub struct Downloader {
    pub(crate) agent: ureq::Agent,
    pub(crate) policy: Policy,
}

/// 一次下载的重试与读超时策略。时间源由传输栈和标准时钟提供；这里只决定何时重试。
#[derive(Debug, Clone)]
pub struct Policy {
    /// 连续多少次尝试没有新增字节后放弃当前来源；任何新增字节都会把计数清零。
    pub max_failures_without_progress: u32,
    /// 第一次失败后的等待；之后每次乘二，封顶于 `retry_max_delay`。
    pub retry_base_delay: Duration,
    /// 指数退避的等待上限；服务端 `Retry-After` 优先。
    pub retry_max_delay: Duration,
    /// 单次传输读取的等待上限（实现为 ureq 的 `timeout_per_read`）；`None` 交给调用方的 Agent。
    pub read_timeout: Option<Duration>,
    /// 同一个目标的锁被另一个下载器占住时最多等多久。
    pub lock_wait: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            max_failures_without_progress: 5,
            retry_base_delay: Duration::from_millis(500),
            retry_max_delay: Duration::from_secs(30),
            read_timeout: Some(Duration::from_secs(30)),
            lock_wait: Duration::from_secs(10),
        }
    }
}

/// 一次已完成的下载。已存在的目标若摘要已验证相符，不再发请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downloaded {
    /// 最终目标（绝对路径）。
    pub path: PathBuf,
    /// 落盘文件的字节数。
    pub bytes: u64,
    /// 落盘文件的 SHA-256（小写十六进制）。
    pub sha256: String,
    /// 第一次尝试前已经可信复用的字节数；全新下载为 0。
    pub resumed_from: u64,
    /// 目标本来就在场且摘要相符，没有发网络请求。
    pub already_present: bool,
}

/// 流式进度：`downloaded` 是已经落盘的字节数（含本次复用），`total` 未知时为 `None`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// 一次下载请求。调用方给来源、目标与可选的期望摘要；所有输入都可脱离具体产品。
pub struct Request<'a> {
    pub(crate) sources: Vec<String>,
    pub(crate) destination: PathBuf,
    pub(crate) expected_sha256: Option<String>,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) progress: Option<&'a mut (dyn FnMut(Progress) + 'a)>,
    pub(crate) cancel: Option<&'a AtomicBool>,
    pub(crate) guard: Option<&'a mut dyn FnMut() -> std::result::Result<Guard, String>>,
}

/// 每次网络尝试开始时获取、这次尝试结束后释放的不透明守卫（例如调用方的并发许可）。
pub type Guard = Box<dyn std::any::Any + Send>;

impl<'a> Request<'a> {
    /// 目的：按优先级给出候选 URL 与目标文件；有多个来源时，当前来源失败后用下一个。
    pub fn new<I, S>(sources: I, destination: impl AsRef<Path>) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            sources: sources.into_iter().map(Into::into).collect(),
            destination: destination.as_ref().to_path_buf(),
            expected_sha256: None,
            headers: Vec::new(),
            progress: None,
            cancel: None,
            guard: None,
        }
    }

    /// 目的：给出整份文件的期望 SHA-256（64 位十六进制）；不符就不提交目标文件。
    pub fn expected_sha256(mut self, digest: impl Into<String>) -> Self {
        self.expected_sha256 = Some(digest.into());
        self
    }

    /// 目的：给每次 GET 追加请求头（例如鉴权）；`Accept-Encoding` 固定 identity，`Range` / `If-Range` 由状态机独占。
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// 目的：流式报告进度；回调里不要阻塞太久，读每块都会调一次。
    pub fn on_progress(mut self, callback: &'a mut (dyn FnMut(Progress) + 'a)) -> Self {
        self.progress = Some(callback);
        self
    }

    /// 目的：给一个可被其他线程置位的取消旗；取消后保留已落盘的分片与状态供下次续传。
    pub fn cancel_when(mut self, flag: &'a AtomicBool) -> Self {
        self.cancel = Some(flag);
        self
    }

    /// 目的：每次 HTTP 尝试前取一个调用方守卫（如并发许可），这次尝试及读体结束后释放；重试等待期间不占。
    pub fn guard(
        mut self,
        acquire: &'a mut dyn FnMut() -> std::result::Result<Guard, String>,
    ) -> Self {
        self.guard = Some(acquire);
        self
    }
}
