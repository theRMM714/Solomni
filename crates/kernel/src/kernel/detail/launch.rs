//! 目的：命令里的程序解析、解释器安装根、shell 启动与环境白名单——「这个命令要怎么起」的形状。
//! 管：PATH / PATHEXT 解析、安装目录上溯、围栏环境白名单、程序名改写（容器内的相对写法）；平台分支在 `launch/windows.rs` / `launch/unix.rs`。
//! 不管：围栏授权与台账（在 `acl` / `ledger`）、容器身份（在 `container`）、平台容器生命周期。
//! 联动：由 `confine` 的后端、`container` 的容器内启动、`process.rs` 与 `entry/toolchains.rs` 消费。

use crate::kernel::contracts::fence::FencePlan;
use crate::kernel::detail::io::env;
use std::ffi::OsString;
use std::process::Command;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as platform;

#[cfg(windows)]
pub(crate) use windows::{
    NODE_REALPATH_FLAGS, container_program_command, view_program_command,
    windows_program_separators,
};
#[cfg(all(windows, test))]
pub(super) use windows::{canonical_path_var, node_realpath_env_in};

/// 可执行扩展名：PATHEXT（若在场）**加**一份标准兜底，按小写去重。
/// 兜底不是装饰：PATHEXT 可能缺席（CI 的 runner 起 node 再起产品），
/// 那时只按 PATHEXT 找扩展名会一个解释器都解析不出来——容器里的工具连 python 都找不到。
fn exec_extensions(pathext: Option<&str>) -> Vec<String> {
    let mut exts: Vec<String> = Vec::new();
    let mut push = |ext: &str| {
        let ext = ext.trim().to_ascii_lowercase();
        if !ext.is_empty() && !exts.contains(&ext) {
            exts.push(ext);
        }
    };
    for ext in [".exe", ".cmd", ".bat", ".com"] {
        push(ext);
    }
    if let Some(text) = pathext {
        for ext in text.split(';') {
            push(ext);
        }
    }
    exts
}

/// 命令里出现的**程序**：按 PATH 解析出真实路径（解析不出的跳过，不猜）。
/// 约束：绝对路径的 token 一律不算——那可能是数据文件，把它当程序会连带把它放行（见 interpreter_sites 的用例）。
/// 约束：解释器目录与「命令用到了哪个解释器」都从这一份派生——两处各写一遍迟早会漏掉某一类。
fn command_programs_in(
    command: &str,
    path_var: &std::ffi::OsStr,
    pathext: Option<&str>,
) -> Vec<std::path::PathBuf> {
    let mut candidates: Vec<String> = Vec::new();
    for raw in command.split([' ', '\t', '&', '|', ';', '\n']) {
        let token = raw.trim_matches(|c| c == '"' || c == '\'' || c == '(' || c == ')');
        if token.is_empty()
            || token.starts_with('-')
            || token.starts_with('/')
            || token.starts_with('%')
            || std::path::Path::new(token).is_absolute()
        {
            continue;
        }
        candidates.push(token.to_string());
    }
    let exts = exec_extensions(pathext);
    let mut hits: Vec<std::path::PathBuf> = Vec::new();
    for name in candidates {
        for entry in std::env::split_paths(path_var) {
            // PATH 项可能带外层引号（手写的 PATH 常见）：带引号去 join 就永远找不到。
            let text = entry.to_string_lossy();
            let unquoted = text.trim_matches('"');
            let dir = if unquoted.len() == text.len() {
                entry
            } else {
                std::path::PathBuf::from(unquoted.to_string())
            };
            let mut tries: Vec<std::path::PathBuf> = vec![dir.join(&name)];
            for e in &exts {
                tries.push(dir.join(format!("{}{}", name, e)));
            }
            if let Some(hit) = tries
                .into_iter()
                .find(|p| p.is_file() && platform::is_executable(p))
            {
                hits.push(hit);
                break;
            }
        }
    }
    hits
}

/// 目的：命令里出现的程序：按 PATH 解析出真实路径（解析不出的跳过，不猜），给出（安装根，**程序文件**本身）。
///   安装根必须放行（只读+执行），否则受限进程连解释器都起不来——Windows 的目录 ACL 与 macOS 的 seatbelt 都靠它。
///   带上程序文件是为了核对 ACE 真落到文件上：目录上有允许项不代表文件拿得到读+执行（真机踩过：CI 上目录有、node.exe 没有）。
pub(crate) fn interpreter_sites(command: &str) -> Vec<(std::path::PathBuf, std::path::PathBuf)> {
    let path_var = env::path_var().unwrap_or_default();
    let pathext = env::pathext();
    interpreter_sites_in(command, &path_var, pathext.as_deref())
}

/// 目的：按调用方喂进来的环境形状解析（安装根，程序文件）对；同一安装根只留第一对。
pub(super) fn interpreter_sites_in(
    command: &str,
    path_var: &std::ffi::OsStr,
    pathext: Option<&str>,
) -> Vec<(std::path::PathBuf, std::path::PathBuf)> {
    let mut sites: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    for hit in command_programs_in(command, path_var, pathext) {
        for dir in interpreter_roots_for_exe(&hit) {
            if sites.iter().any(|(seen, _)| seen == &dir) {
                continue;
            }
            sites.push((dir, hit.clone()));
        }
    }
    sites.sort();
    sites
}

/// 目的：解释器程序 → 要授权的安装根（Windows 按真身；Unix 链接与真身都留）。
pub fn interpreter_roots_for_exe(exe: &std::path::Path) -> Vec<std::path::PathBuf> {
    platform::interpreter_roots_for_exe(exe)
}

/// 目的：程序所在目录 → 该程序的「安装目录」：<root>/bin|Scripts 这种布局上溯一层，其余就是所在目录。
pub(super) fn install_dir(bin: &std::path::Path) -> std::path::PathBuf {
    let leaf = bin
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if leaf == "bin" || leaf == "scripts" {
        // 绝不把「文件系统根」当安装目录：上溯到根等于把整盘放行。
        match bin.parent() {
            Some(up) if up.parent().is_some() => up.to_path_buf(),
            _ => bin.to_path_buf(),
        }
    } else {
        bin.to_path_buf()
    }
}

/// 目的：工具进程的启动命令：命令行由**模块作者**写在 module.yaml 里，交系统 shell 解释。
pub fn shell_command(command: &str) -> Command {
    platform::shell_command(command)
}

/// 目的：`fence_env` 给子进程的只读范围上下文（JSON：`read` / `write` 根）——只用来给越界回执分类，不是权限来源。
pub const FENCE_SCOPE_ENV: &str = "SOLOMNI_FENCE_SCOPE";

/// 目的：环境白名单：子进程只拿到这些（其余一律不继承——密钥与无关凭据不进工具进程）。
///   解释器需要 HOME/TEMP 这类落点：全部指到该 agent 的私有沙箱里。
pub fn fence_env(spec: &FencePlan, command: &str) -> Vec<(OsString, OsString)> {
    let keep = [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "ComSpec",
        "SYSTEMDRIVE",
        "LANG",
        "LC_ALL",
        "TZ",
    ];
    let mut out: Vec<(OsString, OsString)> = Vec::new();
    for k in keep {
        if let Some(v) = env::os(k) {
            if k == "PATH" {
                out.push((OsString::from(k), with_sandbox_bin(spec, v)));
            } else {
                out.push((OsString::from(k), v));
            }
        }
    }
    // 文本编码统一 UTF-8（Windows 上 Python 默认按系统代码页解 stdin，会把中文参数解坏）。
    out.push((OsString::from("PYTHONIOENCODING"), OsString::from("utf-8")));
    out.push((OsString::from("PYTHONUTF8"), OsString::from("1")));
    // 工作区内的落点：私有沙箱作为 HOME / TEMP（缓存与临时文件不出工作区）。
    let home = spec.home_or_cwd();
    out.push((OsString::from("HOME"), home.clone().into_os_string()));
    // Windows 建 AppContainer 进程要读它：白名单里没有它就 CreateProcessW 直接失败。
    out.push((
        OsString::from("LOCALAPPDATA"),
        home.clone().into_os_string(),
    ));
    out.push((OsString::from("USERPROFILE"), home.clone().into_os_string()));
    out.push((OsString::from("TEMP"), home.clone().into_os_string()));
    out.push((OsString::from("TMP"), home.clone().into_os_string()));
    // macOS / Linux 认 TMPDIR：不设的话进程会去读系统临时区（那不在可达范围内）。
    out.push((OsString::from("TMPDIR"), home.into_os_string()));
    // 只用于回执质量：围栏的 OS 拒绝会丢掉路径类别（Windows 越界写甚至报 183「已存在」），
    // filetools 用这份范围把明确的越界改判为 FS_OUTSIDE，并告诉调用方允许的根。
    out.push((
        OsString::from(FENCE_SCOPE_ENV),
        OsString::from(fence_scope_json(spec)),
    ));
    platform::adjust_env(&mut out, command);
    out
}

/// 目的：把本次围栏的读写根收成 JSON，传给 filetools 做越界失败分类。
/// 约束：权限永远由围栏落实；这里只是范围的只读快照（读根含写根、home 与 cwd）。
fn fence_scope_json(spec: &FencePlan) -> String {
    let mut read: Vec<String> = Vec::new();
    if !spec.home.as_os_str().is_empty() {
        read.push(spec.home.to_string_lossy().into_owned());
    }
    if !spec.cwd.as_os_str().is_empty() {
        read.push(spec.cwd.to_string_lossy().into_owned());
    }
    for grant in &spec.grants {
        read.push(grant.path.to_string_lossy().into_owned());
    }
    read.sort();
    read.dedup();
    let write: Vec<String> = spec
        .write_roots()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    serde_json::json!({ "read": read, "write": write }).to_string()
}

/// 目的：把沙箱私有的 `.work/bin` 放到工具进程 PATH 最前面——会话 work 的独立 CLI 从那里可达。
pub fn with_sandbox_bin(spec: &FencePlan, base: OsString) -> OsString {
    let bin = spec.home_or_cwd().join(".work").join("bin");
    let mut parts = vec![bin];
    parts.extend(std::env::split_paths(&base));
    std::env::join_paths(parts).unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn plan(home: &Path, cwd: &Path) -> FencePlan {
        FencePlan {
            tag: "launch-test".to_string(),
            lease: String::new(),
            home: home.to_path_buf(),
            cwd: cwd.to_path_buf(),
            grants: Vec::new(),
            net: crate::kernel::contracts::fence::NetPolicy::Off,
        }
    }

    #[test]
    fn exec_extensions_keeps_defaults_and_dedupes_pathext() {
        assert_eq!(exec_extensions(None), vec![".exe", ".cmd", ".bat", ".com"]);
        assert_eq!(
            exec_extensions(Some(".EXE;.CMD;.PHP; .php ;; .bat")),
            vec![".exe", ".cmd", ".bat", ".com", ".php"]
        );
    }

    #[test]
    fn with_sandbox_bin_prepends_the_session_bin_to_path() {
        let home = std::env::temp_dir().join("solomni-launch-home");
        let p = plan(&home, &home);
        let base = std::env::join_paths([Path::new("alpha"), Path::new("beta")]).unwrap();
        let joined = with_sandbox_bin(&p, base.clone());
        let parts: Vec<PathBuf> = std::env::split_paths(&joined).collect();
        assert_eq!(
            parts.first().map(PathBuf::as_path),
            Some(home.join(".work").join("bin").as_path())
        );
        let base_parts: Vec<PathBuf> = std::env::split_paths(&base).collect();
        assert_eq!(&parts[1..], &base_parts[..]);
    }

    #[test]
    fn fence_env_routes_path_through_the_sandbox_bin_prefix() {
        let home = std::env::temp_dir().join("solomni-launch-fence-home");
        let p = plan(&home, &home);
        let envs = fence_env(&p, "echo hi");
        let val = |name: &str| {
            envs.iter()
                .find(|(k, _)| k.to_string_lossy() == name)
                .map(|(_, v)| v.clone())
        };
        let original = crate::kernel::detail::io::env::os("PATH").expect("测试器有 PATH");
        let expected = with_sandbox_bin(&p, original);
        #[cfg(windows)]
        let expected = canonical_path_var(&expected);
        assert_eq!(val("PATH").unwrap(), expected);
        assert_eq!(val("HOME").unwrap(), home.as_os_str());
        assert_eq!(val("PYTHONUTF8").unwrap(), "1");
        assert_eq!(
            std::env::split_paths(&val("PATH").unwrap()).next(),
            Some(home.join(".work").join("bin"))
        );
        let scope_raw = val("SOLOMNI_FENCE_SCOPE").expect("范围上下文要随 fence_env 给子进程");
        let scope: serde_json::Value =
            serde_json::from_str(scope_raw.to_str().expect("范围上下文应是 UTF-8"))
                .expect("范围上下文是 JSON");
        assert!(
            scope["write"]
                .as_array()
                .is_some_and(|v| v.iter().any(|p| p == home.to_string_lossy().as_ref())),
            "允许写根要含私有沙箱：{scope}"
        );
        assert!(
            scope["read"]
                .as_array()
                .is_some_and(|v| v.iter().any(|p| p == home.to_string_lossy().as_ref())),
            "允许读根也含私有沙箱：{scope}"
        );
    }

    #[test]
    fn command_programs_resolve_quoted_names_and_skip_prefix_like_tokens() {
        let dir = crate::testkit::scratch("launch-command-programs");
        std::fs::create_dir_all(&dir).expect("建目录");
        let put = |name: &str, mode: u32| {
            let p = dir.join(name);
            std::fs::write(&p, b"#!/bin/sh\n").expect("写程序");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode))
                    .expect("设权限");
            }
            #[cfg(not(unix))]
            let _ = mode;
        };
        for name in ["dq", "sq", "paren", "plain", "-x", "%x"] {
            put(name, 0o755);
        }
        put("notexec", 0o644);
        let path = std::env::join_paths([dir.as_os_str()]).unwrap();
        let got = command_programs_in("\"dq\" 'sq' (paren) plain -x %x", &path, Some(""));
        assert_eq!(
            got,
            vec![
                dir.join("dq"),
                dir.join("sq"),
                dir.join("paren"),
                dir.join("plain")
            ],
            "引号括号要去掉；前置 -/% 的 token 不能当程序：{got:?}"
        );
        #[cfg(unix)]
        assert!(command_programs_in("notexec", &path, Some("")).is_empty());
        assert!(
            command_programs_in(&dir.join("plain").to_string_lossy(), &path, Some("")).is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn interpreter_sites_dedupes_repeated_install_roots() {
        use std::os::unix::fs::PermissionsExt;
        let root = crate::testkit::scratch("launch-interpreter-roots");
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).expect("建 bin");
        for name in ["one", "two"] {
            let p = bin.join(name);
            std::fs::write(&p, b"#!/bin/sh\n").expect("写程序");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("设权限");
        }
        let path = std::env::join_paths([bin.as_os_str()]).unwrap();
        let sites = interpreter_sites_in("one two", &path, Some(""));
        assert_eq!(sites.len(), 1, "同一安装根只留第一对：{sites:?}");
        assert_eq!(sites[0].0, root);
    }
}
