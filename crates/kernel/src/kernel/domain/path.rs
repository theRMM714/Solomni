//! 目的：路径的对外书写形式——一律用 /；以及 Windows 扩展前缀的还原（纯逻辑）。
//! 管：把路径拼成跨平台可读的字符串（提示词、回执与 API 用）；\\?\ 前缀还原成用户能认的写法；共享区相对路径的校验与拼接（clean_rel / validate_paths / join_rel）。
//! 不管：真实文件系统访问（在 `solomni_fs` 与 `kernel::detail`）；把用户输入解析回路径；UNC 形态识别与落点身份（在 `solomni_fs::path` / `solomni_fs::locus`，本模块重导出）。
//! 联动：各处拼对外路径时调用 slash；native / is_unc / unc_parts 由绑定校验、围栏与路径桥共用（与 R9 同源）；
//!   clean_rel / join_rel 由 versions 工作区入口、tools 文件寻址与 work clone 共用（纯路径原语，跨单元不各写一份）。

use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as native_backend;
#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as native_backend;

pub use solomni_fs::locus::Locus;
pub use solomni_fs::path::{is_unc, unc_parts};

/// 目的：把路径写成对外形式——一律用 / 分隔（给模型看、进提示词与 JSON）。
/// 约束：Windows 的反斜杠在 JSON 字符串里是转义符（"D:\a" 会解析失败），所以对外只给 /——两边系统都认。
pub fn slash(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// 目的：把宿主真实路径还原成用户能认的写法——Windows 去掉 \\?\ 扩展前缀。
/// 约束：\\?\UNC\server\share\… 还原成 \\server\share\…（不是相对路径 UNC\server\…）；
///   \\?\C:\… 还原成 C:\…；\\?\Volume{…} 没有普通形态，原样保留，免得把不可还原的写法弄成错路径。
///   非 Windows 原样返回。
pub fn native(p: &std::path::Path) -> std::path::PathBuf {
    native_backend::native(p)
}

/// 目的：校验一条共享区相对路径：非空、以 `/` 分隔、无空段、无 `.` / `..`、无控制字符、无反斜杠。
///    只做路径本身的事；落在哪个根之内由调用方用 `join_rel` 之后再校验。
pub fn clean_rel(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("路径不能为空".to_string());
    }
    if raw.contains('\\') {
        return Err(format!("路径要用 / 分隔：{}", raw));
    }
    if raw.starts_with('/') {
        return Err(format!("路径必须是共享区内的相对路径：{}", raw));
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() {
            return Err(format!("路径不能有空段或首尾斜杠：{}", raw));
        }
        if seg == "." || seg == ".." {
            return Err(format!("路径不能包含 . 或 ..：{}", raw));
        }
        if seg.chars().any(|c| c.is_control()) {
            return Err(format!("路径不能包含控制字符：{}", raw));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// 目的：校验一组共享区相对路径：所有以共享区相对路径为入口的动作都先过这里。
///   非法路径整条拒绝，不再降级成 `missing`（否则“路径写错”会被误报成“上游没有”）。
pub fn validate_paths(paths: &[String]) -> Result<(), String> {
    for raw in paths {
        clean_rel(raw)?;
    }
    Ok(())
}

/// 目的：把一条已校验的相对路径拼到一个根下（一律用路径组件，禁止把分隔符写进字符串再拼）。
pub fn join_rel(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean = clean_rel(rel)?;
    let mut p = root.to_path_buf();
    for seg in clean.split('/') {
        p.push(seg);
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_api_rejects_aliases_and_joins_components() {
        assert_eq!(slash(Path::new("a\\b")), "a/b");
        for bad in ["", "/abs", "a//b", ".", "..", "a/../b", "a\\b", "a\u{7}b"] {
            assert!(clean_rel(bad).is_err(), "应拒绝：{bad:?}");
        }
        assert_eq!(clean_rel("a/b"), Ok("a/b".to_string()));
        assert!(validate_paths(&["a".to_string(), "b/c".to_string()]).is_ok());
        assert!(validate_paths(&["a".to_string(), "../b".to_string()]).is_err());
        let root = Path::new("root");
        assert_eq!(join_rel(root, "a/b").unwrap(), root.join("a").join("b"));
        assert!(join_rel(root, "../x").is_err());
        assert!(!is_unc(Path::new("plain/relative")));
        assert!(unc_parts(Path::new("plain/relative")).is_none());
    }
}
