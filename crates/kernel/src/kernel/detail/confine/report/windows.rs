//! 目的：结构化回报通道的 Windows 载体——父进程在临时目录建一个只留读权限的回报文件，路径经作业 JSON 交给守门进程。
//! 管：建回报文件（`Channel::open`）、路径交接（`Channel::job_field`）、执行完读回并删除（`Channel::events`）、守门进程侧独占写端（`open_writer`）。
//! 不管：事件的形状与宽容读法（在 `crates/kernel/src/kernel/detail/confine/report.rs`）；回执说明怎么翻（在 `crates/kernel/src/kernel/detail/process.rs`）。
//! 联动：`crates/kernel/src/kernel/detail/confine/report.rs` 按后端选择暴露这里的 `Channel` 与 `open_writer`；`crates/kernel/src/kernel/detail/confine/job.rs` 把路径装进作业 JSON。

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::kernel::detail::io::env;

use super::{Event, parse};

/// 目的：其他进程只能读这个文件，写会被共享冲突挡下——工具进程写不进回报通道。
const SHARE_READ: u32 = 0x0000_0001;

/// 目的：守门进程侧按计划里的路径打开回报文件，拿到写端。
/// 约束：路径由父进程建好（守门进程可能已在受限身份里，建文件不一定成）；打不开就退化成没有通道。
///   `channel`（Unix 的 fd 通道点名）在这里没有含义，恒忽略。
pub(crate) fn open_writer(
    report: Option<&str>,
    _channel: Option<&str>,
) -> Option<Box<dyn Write + Send>> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .append(true)
        .share_mode(SHARE_READ)
        .open(report?)
        .ok()?;
    Some(Box::new(file))
}

/// 目的：父进程侧的通道端点：临时目录里的回报文件，路径随作业 JSON 交给守门进程。
pub(crate) struct Channel {
    /// 目的：回报文件路径；读后删除，建不起来就是 None。
    path: Option<PathBuf>,
}

impl Channel {
    /// 目的：在临时目录里建好本次执行专用的回报文件。
    /// 约束：建文件之后立刻关掉句柄——守门进程要以「只许别人读」的方式独占它。
    pub fn open() -> Channel {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "solomni-fence-report-{}-{}.jsonl",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let path = env::temp_dir().join(name);
        match std::fs::File::create(&path) {
            Ok(_) => Channel { path: Some(path) },
            Err(_) => Channel { path: None },
        }
    }

    /// 目的：把通道接到要拉起的守门进程上——Windows 走作业 JSON 里的路径，命令本身不用改。
    pub fn attach(&self, _cmd: &mut Command) {}

    /// 目的：本次计划里要交代的**回报文件**位置（守门进程按它打开回报文件——Windows 的通道就是这个文件）。
    /// 返回：回报文件路径；没有通道时为 None。
    pub fn job_field(&self) -> Option<String> {
        self.path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
    }

    /// 目的：作业里点名的 fd 通道——Windows 没有这个形态，通道走 `job_field` 的文件路径。
    /// 返回：恒为 None。
    pub fn channel_field(&self) -> Option<String> {
        None
    }

    /// 目的：读回本次执行的事件，并把回报文件删掉。
    /// 约束：读不到就是空——空不等于「没有降级」。
    pub fn events(self) -> Vec<Event> {
        let Some(path) = self.path else {
            return Vec::new();
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        parse(&text)
    }
}
