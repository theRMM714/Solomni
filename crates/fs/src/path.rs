//! 目的：Windows 路径形态的纯判断——UNC 形态识别与拆分（纯逻辑）。
//! 管：`is_unc`（\\server\share 或 //server/share，含 verbatim 写法）、`unc_parts`（拆出服务器、共享名与共享内相对路径）。
//! 不管：真实文件系统访问与落点身份（在 `crate::locus`）；路径的对外书写形式与产品根的布局（在 `solomni-kernel` 的 `domain::path`）。
//! 联动：`crate::locus` 的 Windows 后端与 `solomni-kernel::api::path` 的调用方经本面判 UNC。

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};

/// 目的：判定路径是不是 UNC（\\server\share 或 //server/share，含 verbatim 写法）。
/// 约束：只有 Windows 的路径才有 Prefix 段，非 Windows 恒为 false——那里的 //x 是普通绝对路径。
pub fn is_unc(p: &Path) -> bool {
    unc_prefix(p).is_some()
}

/// 目的：拆出 UNC 的（服务器，共享名，共享内的相对路径）。
/// 返回：不是 UNC 给 None；共享根本身的相对路径为空。
pub fn unc_parts(p: &Path) -> Option<(OsString, OsString, PathBuf)> {
    let (server, share) = unc_prefix(p)?;
    let mut rest = PathBuf::new();
    for c in p.components().skip(2) {
        match c {
            Component::Normal(s) => rest.push(s),
            Component::ParentDir => rest.push(".."),
            Component::RootDir | Component::CurDir => {}
            Component::Prefix(_) => return None,
        }
    }
    Some((server, share, rest))
}

/// 目的：取 UNC 前缀的（服务器，共享名）；不是 UNC 给 None。
fn unc_prefix(p: &Path) -> Option<(OsString, OsString)> {
    let Component::Prefix(prefix) = p.components().next()? else {
        return None;
    };
    match prefix.kind() {
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            Some((server.to_os_string(), share.to_os_string()))
        }
        _ => None,
    }
}
