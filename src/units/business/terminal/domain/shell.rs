//! 目的：交互终端的默认 shell 选择（平台事实，不用 cfg 分支）。
//! 管：按平台给交互 shell 的程序与参数（Windows PowerShell，Unix $SHELL 或 /bin/sh）。
//! 不管：一次性命令的 shell（内核 launch）、PTY 拉起（内核 open_pty）。
//! 联动：service 开终端时取它；平台事实来自 kernel::api::platform，环境经 kernel::api::env。

use std::ffi::OsString;
use std::path::PathBuf;

use crate::kernel::api::platform::IS_WINDOWS;

/// 目的：本平台交互终端的默认 shell（程序 + 参数）。
pub fn default_shell() -> (PathBuf, Vec<OsString>) {
    if IS_WINDOWS {
        (
            PathBuf::from("powershell.exe"),
            vec![OsString::from("-NoLogo"), OsString::from("-NoExit")],
        )
    } else {
        let sh = crate::kernel::api::env::var("SHELL").unwrap_or_else(|| "/bin/sh".to_string());
        (PathBuf::from(sh), vec![OsString::from("-i")])
    }
}
