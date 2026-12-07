//! 目的：结构化回报通道的 Unix 载体——父进程与守门进程之间一条 socketpair，写端在 spawn 时复制成固定 fd 3。
//! 管：建通道（`Channel::open`）、把写端接到守门进程上（`Channel::attach`）、守门进程侧接上写端（`open_writer`）、执行完读回事件（`Channel::events`）。
//! 不管：事件的形状与宽容读法（在 `src/kernel/detail/confine/report.rs`）；回执说明怎么翻（在 `src/kernel/detail/process.rs`）。
//! 联动：`src/kernel/detail/confine/report.rs` 按后端选择暴露这里的 `Channel` 与 `open_writer`；`src/kernel/detail/process.rs` 是父进程侧唯一调用方。

use std::io::Write;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::Command;

use super::{Event, parse};

/// 目的：父进程与守门进程约定的通道 fd——写端复制到这里，守门进程在 `open_writer` 里认它。
const CHANNEL_FD: i32 = 3;

/// 目的：守门进程侧接上通道，拿到写端。
/// 约束：计划里点名了回报文件就按文件落笔（探针与跨平台测试没有父进程替它接 fd），否则认 fd 3；
///   接不上就是 None（本次执行照跑，父进程按「未知」处理）；接上后给 fd 加 close-on-exec，工具进程继承不到。
pub(crate) fn open_writer(report: Option<&str>) -> Option<Box<dyn Write + Send>> {
    if let Some(path) = report {
        let file = std::fs::OpenOptions::new().append(true).open(path).ok()?;
        return Some(Box::new(file));
    }
    adopt(CHANNEL_FD).map(|stream| Box::new(stream) as Box<dyn Write + Send>)
}

/// 目的：接手一条已经就位的 fd 作为通道写端，并给它加 close-on-exec。
/// 返回：None = 这条 fd 不存在（调用方不是从父进程的通道拉起来的，本次没有通道）。
/// 约束：加 close-on-exec 是契约的一部分——工具是任意第三方程序，能写就能伪造回报。
fn adopt(fd: i32) -> Option<UnixStream> {
    if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        return None;
    }
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        Some(UnixStream::from_raw_fd(fd))
    }
}

/// 目的：父进程侧的通道端点：读端留在父进程，写端在拉起守门进程时复制成 `CHANNEL_FD`。
pub(crate) struct Channel {
    /// 目的：读端；守门进程退出后读到 EOF。
    reader: Option<UnixStream>,
    /// 目的：写端——spawn 时复制成 fd 3；读之前必须丢掉，否则读端等不到 EOF。
    writer: Option<UnixStream>,
}

impl Channel {
    /// 目的：建一条本次执行专用的通道；建不起来就是空通道（父进程按「未知」处理）。
    pub fn open() -> Channel {
        // 成对的两端都要留着：读端归父进程，写端在 spawn 时复制成 fd 3 交给守门进程。
        match UnixStream::pair() {
            Ok((reader, writer)) => Channel {
                reader: Some(reader),
                writer: Some(writer),
            },
            Err(_) => Channel {
                reader: None,
                writer: None,
            },
        }
    }

    /// 目的：把写端复制成约定的 fd 3 交给要拉起的守门进程。
    /// 约束：没有写端时什么都不做；复制失败让 spawn 直接失败（宁可起不来，也不让守门进程以为有通道）。
    pub fn attach(&self, cmd: &mut Command) {
        let Some(writer) = self.writer.as_ref() else {
            return;
        };
        let writer = writer.as_raw_fd();
        unsafe {
            cmd.pre_exec(move || {
                if libc::dup2(writer, CHANNEL_FD) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    /// 目的：本次计划里要交代的通道位置——Unix 走固定 fd，没有路径可交代。
    /// 返回：恒为 None。
    pub fn job_field(&self) -> Option<String> {
        None
    }

    /// 目的：读回本次执行的事件（守门进程已退出，通道里就是它的全部事实）。
    /// 约束：坏行 / 版本不符 / 不认识的事件跳过；读不到就是空——空不等于「没有降级」。
    pub fn events(mut self) -> Vec<Event> {
        use std::io::Read;
        // 写端在父进程里也有一份：先丢掉，否则读端永远等不到 EOF。
        let _ = self.writer.take();
        let Some(mut reader) = self.reader.take() else {
            return Vec::new();
        };
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        parse(&String::from_utf8_lossy(&buf))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adopted_fd_is_closed_before_exec() {
        // 工具是任意第三方程序：通道 fd 必须带 close-on-exec，否则它能读也能伪造回报。
        let (_reader, writer) = UnixStream::pair().unwrap();
        let fd = writer.as_raw_fd();
        let adopted = adopt(fd).expect("这条 fd 存在，应当接得上");
        std::mem::forget(writer); // fd 的所有权已经交给 adopted，不能再关一次
        let flags = unsafe { libc::fcntl(adopted.as_raw_fd(), libc::F_GETFD) };
        assert!(
            flags >= 0 && flags & libc::FD_CLOEXEC != 0,
            "fd {} 没带 FD_CLOEXEC",
            adopted.as_raw_fd()
        );
    }

    #[test]
    fn a_missing_fd_means_no_channel() {
        // 目的：验证「认不上一条不存在的 fd」——adopt 对无效 fd 返回 None（本次没有通道）。
        // 约束：不能拿「刚 drop 的 fd 号」试——并行测试会复用这个号，fcntl 反而成功，
        //   adopt 接手了别人的活 fd，drop 时又把它关一次，触发 IO-safety abort 搅乱整轮测试。
        //   用一个远超任何 fd 上限、必然不存在的号，确定性走 fcntl EBADF → None 这条契约。
        let missing = i32::MAX;
        assert!(
            adopt(missing).is_none(),
            "fd {} 不存在，不该接得上",
            missing
        );
    }
}
