//! 目的：便携启动的 unix shim——`<root>/bin/solomni`，从任意 cwd 都把产品根固定成安装根。
//! 管：`#!/bin/sh` 脚本渲染（单引号转义）、执行位、按需创建/刷新与新鲜度判定。
//! 不管：PATH 段写到哪（path 后端）、注册表与 `.cmd`（Windows 后端）。
//! 联动：path/unix.rs 的 `path` 模式先 ensure 本 shim 再写 rc；门面在 `setup/shim.rs`。

use crate::kernel::api::env;
use crate::kernel::api::fs;
use std::path::{Path, PathBuf};

/// 目的：shim 的落点：产品根的 bin 目录里的 `solomni`（与 Windows 的 `solomni.cmd` 同目录不同名）。
pub(crate) fn shim_path(root: &Path) -> PathBuf {
    crate::units::pure::layout::api::bin(root).join("solomni")
}

/// 目的：路径 → POSIX 单引号串（路径可能含空格与引号）。
/// 约束：单引号内除 `'` 外一切皆字面；`'` 以 `'\''` 收尾-转义-重开。
fn quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// 目的：shim 内容：调用本程序并固定 `--root`，其余参数原样透传（`"$@"`）。
pub(crate) fn render(exe: &Path, root: &Path) -> String {
    format!(
        "#!/bin/sh\nexec {} --root {} \"$@\"\n",
        quote(exe),
        quote(root)
    )
}

/// 目的：本程序的 exe 路径；取不到时退回产品根下的 `solomni`（shim 仍可按安装布局解释执行）。
pub(crate) fn exe_path(root: &Path) -> PathBuf {
    env::current_exe().unwrap_or_else(|_| root.join("solomni"))
}

/// 目的：两个路径是否同一落点（能规范化就比规范化，否则比原形）——shim exec 自己会无限循环，必须拒写。
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// 目的：确保 shim 存在、内容最新且带执行位。
/// 返回：shim 路径 + 是否真的改了文件（false = 本来就最新）。
/// 错误：真身与 shim 同址（如实拒绝并说明）、建目录或写文件失败。
pub(crate) fn ensure(root: &Path) -> Result<(PathBuf, bool), String> {
    let path = shim_path(root);
    let exe = exe_path(root);
    if same_path(&exe, &path) {
        return Err(format!(
            "真身与 shim 同址（{}）：把真二进制从 bin 目录挪走再跑，否则 shim 会 exec 自己",
            path.display()
        ));
    }
    let want = render(&exe, root);
    let current = std::fs::read_to_string(&path).ok();
    if current.as_deref() == Some(want.as_str()) && fs::is_executable(&path) {
        return Ok((path, false));
    }
    if let Some(dir) = path.parent() {
        fs::ensure_dir(dir)
            .map_err(|fault| format!("建 bin 目录失败（{}）：{}", dir.display(), fault.message))?;
    }
    fs::write_executable(&path, &want)
        .map_err(|e| format!("写 shim 失败（{}）：{e}", path.display()))?;
    Ok((path, true))
}

/// 目的：shim 现状：在不在、内容与执行位是否就是当前该有的样子（根搬过、exe 变了或位被剥掉都是 stale）。
pub(crate) fn inspect(root: &Path) -> (bool, bool) {
    let path = shim_path(root);
    match std::fs::read_to_string(&path) {
        Ok(text) => (
            true,
            text == render(&exe_path(root), root) && fs::is_executable(&path),
        ),
        Err(_) => (false, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：渲染固定 `--root` 与 `"$@"` 透传；含空格与单引号的路径按 POSIX 规则转义。
    #[test]
    fn render_pins_root_escapes_quotes_and_passes_args() {
        let root = Path::new("/opt/my dir/sol'omni");
        let exe = Path::new("/opt/my dir/sol'omni/platform/linux/solomni");
        let text = render(exe, root);
        assert!(text.starts_with("#!/bin/sh\n"), "{text}");
        assert!(
            text.contains(r#"'/opt/my dir/sol'\''omni/platform/linux/solomni' --root "#),
            "{text}"
        );
        assert!(text.contains(r#"'/opt/my dir/sol'\''omni' "$@""#), "{text}");
    }

    /// 目的：同址判定两档都准：同一文件（含不同写法）为真，父子目录为假。
    #[test]
    fn same_path_compares_same_file_not_spelling() {
        let dir = crate::tests::scratch("shim-same-path");
        let file = dir.join("solomni");
        std::fs::create_dir_all(&dir).expect("建目录");
        std::fs::write(&file, "").expect("建文件");
        assert!(same_path(&file, &dir.join("solomni")));
        assert!(same_path(&file, &dir.join(".").join("solomni")));
        assert!(!same_path(&file, &dir.join("other")));
        assert!(!same_path(&dir, &file));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
