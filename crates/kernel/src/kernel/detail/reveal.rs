//! 目的：拉起宿主文件管理器并定位到给定目录（一次性宿主交互：fire-and-forget）。
//! 管：目录存在且是目录的前置判定、命令参数拼装、拉起（不看退出码：explorer.exe 成功也退 1）。
//! 不管：进程账、父死子亡与输出收集—— opener 不是产品子进程；平台差异（程序名与收尸语义）在平台事实。
//! 联动：对外面 `crates/kernel/src/kernel/api/reveal.rs`；平台事实 `crates/kernel/src/kernel/domain/platform.rs`；消费方是 runtime 动作「在文件夹显示工作区根」。

use crate::kernel::domain::platform::{CHILD_REAP_NEEDED, FOLDER_OPENER};
use std::path::Path;
use std::process::{Command, Stdio};

/// 目的：opener 的命令映射（纯函数，供契约用例）：程序名 + 参数。
/// 约束：程序名取平台事实 `FOLDER_OPENER`；参数就是目录本身。
pub fn reveal_command(path: &Path) -> (&'static str, Vec<std::ffi::OsString>) {
    (FOLDER_OPENER, vec![path.as_os_str().to_os_string()])
}

/// 目的：拉起宿主文件管理器定位到 `path`（一次性交互，不等退出）。
/// 错误：前置不成立（不存在 / 不是目录）或拉不起进程时如实报错。
/// 约束：不看退出码（explorer.exe 成功也退 1）；Unix 用线程收尸避免僵尸，不阻塞调用方。
pub fn reveal_in_folder(path: &Path) -> Result<(), String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("打不开目录：{}（{}）", path.display(), e))?;
    if !meta.is_dir() {
        return Err(format!("不是目录：{}", path.display()));
    }
    let (program, args) = reveal_command(path);
    let mut child = Command::new(program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("拉起文件管理器 {program} 失败：{e}"))?;
    if CHILD_REAP_NEEDED {
        // opener 自己退出（或移交已有实例）：线程收尸避免僵尸。
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    } else {
        drop(child);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_maps_to_platform_file_manager_with_the_directory_as_argument() {
        let dir = Path::new("some-dir");
        let (program, args) = reveal_command(dir);
        let expect = if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        assert_eq!(program, expect);
        assert_eq!(args, vec![std::ffi::OsString::from("some-dir")]);
    }

    #[test]
    fn missing_path_and_plain_file_are_rejected_before_spawn() {
        let base = std::env::temp_dir().join(format!("solomni-reveal-test-{}", std::process::id()));
        std::fs::create_dir_all(&base).expect("scratch dir");
        let file = base.join("note.txt");
        std::fs::write(&file, b"x").expect("write file");
        let err = reveal_in_folder(&base.join("gone")).expect_err("missing dir must fail");
        assert!(err.starts_with("打不开目录"), "{err}");
        let err = reveal_in_folder(&file).expect_err("plain file must fail");
        assert!(err.starts_with("不是目录"), "{err}");
        std::fs::remove_dir_all(&base).ok();
    }
}
