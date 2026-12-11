//! 目的：`ShellRc` 端口的 unix 实现——按 `$HOME` 与 `$SHELL` 探测 rc 目标，读写与删除整份文件。
//! 管：目标探测（bash / zsh / fish / POSIX 回退）与 rc 文件的整读整写、按需创建、删除。
//! 不管：标记块内容与幂等（system 单元 `setup/path/posix.rs`）；Windows 的用户 PATH 形态（注册表走 `UserPath`）。
//! 联动：消费方是 `--setup` 的 POSIX 后端；用例经 `detect` 直测探测，替身直接实现端口不碰真实 HOME。

use crate::kernel::detail::fs;
use crate::kernel::detail::io::env;
use crate::kernel::domain::fs::Expect;
use crate::kernel::ports::{RcDialect, RcTarget, ShellRc};
use std::path::{Path, PathBuf};

/// 目的：rc 目标的真实实现（探测走进程环境的 HOME 与 SHELL 事实）。
pub struct UnixShellRc;

impl UnixShellRc {
    pub fn new() -> Self {
        Self
    }
}

impl Default for UnixShellRc {
    fn default() -> Self {
        Self::new()
    }
}

/// 目的：按用户目录与 `$SHELL` 基名探测唯一的 rc 目标。
/// 参数：`home` 是用户目录（生产传 `$HOME`）；`shell` 是 `$SHELL` 原值（None 或认不出走 POSIX 回退）。
/// 返回：bash→`~/.bashrc`、zsh→`~/.zshrc`、fish→`~/.config/fish/config.fish`、其余→`~/.profile`。
/// 约束：只认基名，不展开登录 shell 的 profile 链——status 会点名写到了哪个文件，用户自见。
pub(crate) fn detect(home: &Path, shell: Option<&str>) -> RcTarget {
    let name = shell
        .and_then(|s| {
            Path::new(s.trim())
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    match name.as_str() {
        "bash" => RcTarget {
            path: home.join(".bashrc"),
            dialect: RcDialect::Posix,
        },
        "zsh" => RcTarget {
            path: home.join(".zshrc"),
            dialect: RcDialect::Posix,
        },
        "fish" => RcTarget {
            path: home.join(".config").join("fish").join("config.fish"),
            dialect: RcDialect::Fish,
        },
        _ => RcTarget {
            path: home.join(".profile"),
            dialect: RcDialect::Posix,
        },
    }
}

impl ShellRc for UnixShellRc {
    fn targets(&self) -> Result<Vec<RcTarget>, String> {
        let raw = env::var("HOME").unwrap_or_default();
        let home = PathBuf::from(raw.trim());
        if home.as_os_str().is_empty() || !home.is_absolute() {
            return Err("取不到可用的 HOME，无法定位 shell rc".to_string());
        }
        let shell = env::var("SHELL");
        Ok(vec![detect(&home, shell.as_deref())])
    }

    fn read(&self, target: &RcTarget) -> Result<Option<String>, String> {
        match std::fs::read_to_string(&target.path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读 {} 失败：{e}", target.path.display())),
        }
    }

    fn write(&self, target: &RcTarget, text: &str) -> Result<(), String> {
        if let Some(dir) = target.path.parent() {
            fs::ensure_dir(dir).map_err(|fault| {
                format!("建 rc 目录失败（{}）：{}", dir.display(), fault.message)
            })?;
        }
        fs::write(None, &target.path, text.as_bytes(), Expect::Any)
            .map(|_| ())
            .map_err(|fault| format!("写 {} 失败：{}", target.path.display(), fault.message))
    }

    fn remove(&self, target: &RcTarget) -> Result<(), String> {
        if !target.path.exists() {
            return Ok(());
        }
        fs::remove_tree(&target.path)
            .map_err(|fault| format!("删 {} 失败：{}", target.path.display(), fault.message))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：探测表与回退各钉一次：基名大小写、空值与认不出的 shell 都落 POSIX 回退，fish 走多级落点。
    #[test]
    fn detect_covers_every_shell_and_the_fallback() {
        let home = Path::new("/home/u");
        assert_eq!(detect(home, Some("/bin/bash")).path, home.join(".bashrc"));
        assert_eq!(
            detect(home, Some("/usr/local/bin/zsh")).path,
            home.join(".zshrc")
        );
        let fish = detect(home, Some("/opt/homebrew/bin/fish"));
        assert_eq!(
            fish.path,
            home.join(".config").join("fish").join("config.fish")
        );
        assert_eq!(fish.dialect, RcDialect::Fish);
        assert_eq!(detect(home, Some("dash")).path, home.join(".profile"));
        assert_eq!(detect(home, None).path, home.join(".profile"));
        assert_eq!(detect(home, Some("  ")).path, home.join(".profile"));
        assert_eq!(
            detect(home, Some("/bin/BASH")).path,
            home.join(".profile"),
            "大小写不猜"
        );
    }

    /// 目的：读写删对一个临时目录里的真实文件走完整环：不存在是 None、写后可读、删除后不在。
    #[test]
    fn read_write_remove_roundtrip_on_temp_files() {
        let dir = std::env::temp_dir().join(format!("solomni-shellrc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let port = UnixShellRc::new();
        let target = RcTarget {
            path: dir.join("nested").join("config.fish"),
            dialect: RcDialect::Fish,
        };
        assert_eq!(
            port.read(&target).expect("读不存在"),
            None,
            "不存在不是错误"
        );
        port.write(&target, "set -gx PATH $PATH /x/bin\n")
            .expect("写");
        assert_eq!(
            port.read(&target).expect("读"),
            Some("set -gx PATH $PATH /x/bin\n".to_string())
        );
        port.remove(&target).expect("删");
        assert_eq!(port.read(&target).expect("再读"), None);
        port.remove(&target).expect("重复删幂等");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
