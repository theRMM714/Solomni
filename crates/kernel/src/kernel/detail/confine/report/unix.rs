//! 目的：结构化回报通道的 Unix 载体——父进程与守门进程之间一条 socketpair，写端在 spawn 时复制成固定 fd 3。
//! 管：建通道（`Channel::open`）、把写端接到守门进程上（`Channel::attach`）、守门进程侧接上写端（`open_writer`）、执行完读回事件（`Channel::events`）。
//! 不管：事件的形状与宽容读法（在 `crates/kernel/src/kernel/detail/confine/report.rs`）；回执说明怎么翻（在 `crates/kernel/src/kernel/detail/process.rs`）。
//! 联动：`crates/kernel/src/kernel/detail/confine/report.rs` 按后端选择暴露这里的 `Channel` 与 `open_writer`；`crates/kernel/src/kernel/detail/process.rs` 是父进程侧唯一调用方。

use std::io::Write;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::Command;

use super::{Event, parse};

/// 目的：父进程与守门进程约定的通道 fd——写端复制到这里，父进程用 `channel_field` 把这个号点名给守门进程。
const CHANNEL_FD: i32 = 3;

/// 目的：解析作业点名的通道形态 `fd:<n>`；认不出就是 None（按没有通道处理，不猜）。
fn channel_fd(spec: &str) -> Option<i32> {
    let mut parts = spec.splitn(2, ':');
    match (parts.next(), parts.next()) {
        (Some("fd"), Some(n)) => n.parse::<i32>().ok().filter(|n| *n >= 0),
        _ => None,
    }
}

/// 目的：守门进程侧接上通道，拿到写端。
/// 约束：**只接作业点名的通道**（形如 `fd:3`）——不探测、不因为某个 fd 号恰好可用就接手：本进程里那个号
///   很可能属于别的对象，接手就是把它关掉，原主随后 drop 触发二次关闭 → IO-safety abort 带走整个进程。
///   通道没点名或接不上时按点名的回报文件落笔（探针与跨平台测试没有父进程替它接 fd）；两者都没有就是 None。
///   接上后给 fd 加 close-on-exec，工具进程继承不到。
pub(crate) fn open_writer(
    report: Option<&str>,
    channel: Option<&str>,
) -> Option<Box<dyn Write + Send>> {
    if let Some(stream) = channel.and_then(channel_fd).and_then(adopt) {
        return Some(Box::new(stream) as Box<dyn Write + Send>);
    }
    let path = report?;
    let file = std::fs::OpenOptions::new().append(true).open(path).ok()?;
    Some(Box::new(file))
}

/// 目的：接手一条已经就位的 fd 作为通道写端，并给它加 close-on-exec。
/// 返回：None = 这条 fd 不存在（调用方不是从父进程的通道拉起来的，本次没有通道）。
/// 约束：加 close-on-exec 是契约的一部分——工具是任意第三方程序，能写就能伪造回报。
fn adopt(fd: i32) -> Option<UnixStream> {
    // SAFETY: F_GETFD 是纯查询：只读 fd 表项的标志位，不改任何对象；fd 号来自作业点名（channel_fd 解析且 >=0），
    //   无效或属于他人时仅回 EBADF，无副作用——这正是接手前的安全探测。
    if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        return None;
    }
    // SAFETY: 上一步 F_GETFD 已确认 fd 存在；按通道契约（见 open_writer 文档）这个号是父进程点名并 dup2 给本进程的
    //   socketpair 写端，本进程没有其它所有者；from_raw_fd 一次性接管所有权，此后由 UnixStream 的 drop 负责关闭
    //   （调用方不得再关）；F_SETFD 只置 close-on-exec 位。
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
        // SAFETY: pre_exec 闭包在 fork 后 exec 前的子进程单线程上下文运行：dup2 是异步信号安全系统调用，
        //   writer 按值捕获的原始 fd 号在子进程里继承有效，CHANNEL_FD=3 与 open_writer 的接手契约一致；
        //   失败只用 errno 构造 io::Error（无分配、无锁）。
        unsafe {
            cmd.pre_exec(move || {
                if libc::dup2(writer, CHANNEL_FD) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    /// 目的：作业里要交代的**回报文件**位置——Unix 的通道走 fd，没有文件可交代。
    /// 返回：恒为 None（通道本身由 `channel_field` 交代）。
    pub fn job_field(&self) -> Option<String> {
        None
    }

    /// 目的：作业里点名本次的回报通道，形如 `fd:3`——守门进程只接手被点名的号，不自己探测。
    /// 约束：与 `attach` 同步——写端没建成（`Channel::open` 失败）时既不 dup2 也不点名，
    ///   否则守门进程会去接手那个号上别人的 fd。
    pub fn channel_field(&self) -> Option<String> {
        self.writer.as_ref().map(|_| format!("fd:{}", CHANNEL_FD))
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
        // SAFETY: adopted 经 from_raw_fd 持有该 fd（原 writer 已 forget，不会二次关闭），as_raw_fd 在 adopted
        //   活着期间有效；F_GETFD 纯查询，无副作用。
        let flags = unsafe { libc::fcntl(adopted.as_raw_fd(), libc::F_GETFD) };
        assert!(
            flags >= 0 && flags & libc::FD_CLOEXEC != 0,
            "fd {} 没带 FD_CLOEXEC",
            adopted.as_raw_fd()
        );
    }

    /// 目的：验证「认不上一条不存在的 fd」——adopt 对无效 fd 返回 None（本次没有通道）。
    /// 约束：不拿「刚 drop 的 fd 号」试——并行测试会复用该号，fcntl 反而成功，adopt 接手别人的活 fd、
    ///   drop 时再关一次触发 IO-safety abort；改用远超任何 fd 上限、必然不存在的号，确定性走 EBADF → None。
    #[test]
    fn a_missing_fd_means_no_channel() {
        let missing = i32::MAX;
        assert!(
            adopt(missing).is_none(),
            "fd {} 不存在，不该接得上",
            missing
        );
    }
}
