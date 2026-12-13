//! 目的：Unix 的 shell-only shim 入口——shell 函数直接交给 Python。
//! 管：函数定义前缀。
//! 不管：队列与工具执行（在 common）。
//! 联动：`detail::shell_control::prepare` 调它。
use std::path::Path;

pub(crate) fn prepare(dir: &Path, _shim: &str) -> Result<String, String> {
    let py = dir.join("solomni.py");
    let py = py.to_string_lossy();
    Ok(format!(
        "solomni() {{ python '{}' \"$@\"; }}; if [ -n \"$BASH_VERSION\" ]; then export -f solomni; fi; ",
        py
    ))
}
