//! 目的：文件工具自己的失败形状与稳定机器码——写路径错误、锚点错误与输入错误的统一回执。
//! 管：`Fault`（稳定码 + 中文原因）、`FS_ANCHOR_*` / `FS_INVALID_UTF8` / `FS_NOT_FILE` / `FS_NOT_DIR` 常量，以及从 `solomni_fs::fs::Fault` 的转换。
//! 不管：参数与用法错误（在 `api.rs` 按退出码 2 处理）；锁、暂存、发布与回滚（在 `solomni-fs`）。
//! 联动：读写编排在 `ops.rs`、`read.rs` 与 `grep.rs`；`api.rs` 把失败渲染成 `[错误] [码] 原因`。

use crate::paths;
use std::fmt;
use std::path::Path;

/// 目的：锚点在当前内容里找不到的稳定码。
pub(crate) const FS_ANCHOR_NOT_FOUND: &str = "FS_ANCHOR_NOT_FOUND";
/// 目的：锚点命中多处而本次要求唯一的稳定码。
pub(crate) const FS_ANCHOR_AMBIGUOUS: &str = "FS_ANCHOR_AMBIGUOUS";
/// 目的：文本目标含非法 UTF-8 字节、拒绝改写的稳定码。
pub(crate) const FS_INVALID_UTF8: &str = "FS_INVALID_UTF8";
/// 目的：目标是目录或链接等非普通文件的稳定码。
pub(crate) const FS_NOT_FILE: &str = "FS_NOT_FILE";
/// 目的：列目录时目标不是目录的稳定码。
pub(crate) const FS_NOT_DIR: &str = "FS_NOT_DIR";

/// 目的：一次文件工具失败的稳定形状：机器码分流，中文原因给人看。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fault {
    /// 目的：稳定失败码（`FS_*` 常量）。
    pub code: &'static str,
    /// 目的：中文原因，可含路径与底层错误。
    pub message: String,
}

impl Fault {
    /// 目的：按稳定码与原因造一个失败。
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Fault {
        Fault {
            code,
            message: message.into(),
        }
    }

    /// 目的：把一次系统调用失败包成 `FS_IO`，路径统一用 `/` 显示。
    /// 约束：Windows 上越出授权范围时 OS 会给 5 / 183 的原始错码（后者读起来像「已存在」）；
    ///   补一句边界提示，别让调用方把这种失败当成可重试的普通冲突。
    pub(crate) fn io(path: &Path, why: impl fmt::Display) -> Fault {
        let why = why.to_string();
        let hint = if why.contains("(os error 5)") || why.contains("(os error 183)") {
            "（这通常是路径在本次授权范围之外时的围栏拒绝；相同调用重试不会改变结果。）"
        } else {
            ""
        };
        Fault::new(
            solomni_fs::fs::FS_IO,
            format!("{} 读写失败：{}{}", paths::display(path), why, hint),
        )
    }

    /// 目的：目标不存在（`FS_MISSING`）。
    pub(crate) fn missing(path: &Path) -> Fault {
        Fault::new(
            solomni_fs::fs::FS_MISSING,
            format!("{} 不存在。", paths::display(path)),
        )
    }

    /// 目的：锁内当前版本与调用方给的版本不一致（`FS_STALE`），说明没有写盘。
    pub(crate) fn stale(path: &Path, expected: &str, current: &str) -> Fault {
        Fault::new(
            solomni_fs::fs::FS_STALE,
            format!(
                "{} 在你读过之后又被改动过（期望版本 {}，现在是 {}）：这次没有写盘；请重新 read 后按新版本再决定，不要凭记忆覆盖。",
                paths::display(path),
                expected,
                current
            ),
        )
    }

    /// 目的：文本目标含非法 UTF-8 字节（`FS_INVALID_UTF8`），不猜编码。
    pub(crate) fn invalid_utf8(path: &Path) -> Fault {
        Fault::new(
            FS_INVALID_UTF8,
            format!(
                "{} 含非法 UTF-8 字节；本工具按严格 UTF-8 处理，不猜编码，也没有写盘。",
                paths::display(path)
            ),
        )
    }

    /// 目的：目标不是普通文件（`FS_NOT_FILE`），说明是什么类型。
    pub(crate) fn not_file(path: &Path, kind: &str, hint: &str) -> Fault {
        Fault::new(
            FS_NOT_FILE,
            format!(
                "{} 不是普通文件（{}）；{}",
                paths::display(path),
                kind,
                hint
            ),
        )
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl From<solomni_fs::fs::Fault> for Fault {
    fn from(fault: solomni_fs::fs::Fault) -> Fault {
        Fault {
            code: fault.code,
            message: fault.message,
        }
    }
}

impl From<Fault> for solomni_fs::fs::Fault {
    fn from(fault: Fault) -> solomni_fs::fs::Fault {
        solomni_fs::fs::Fault::new(fault.code, fault.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_boundary_io_error_gets_the_non_retry_hint() {
        let fault = Fault::io(Path::new("x"), "拒绝访问。 (os error 5)");
        assert!(fault.message.contains("授权范围之外"));
        let fault = Fault::io(
            Path::new("x"),
            "当文件已存在时，无法创建该文件。 (os error 183)",
        );
        assert!(fault.message.contains("不会改变结果"));
        let ordinary = Fault::io(Path::new("x"), "意外断开了连接");
        assert!(!ordinary.message.contains("授权范围之外"));
    }
}
