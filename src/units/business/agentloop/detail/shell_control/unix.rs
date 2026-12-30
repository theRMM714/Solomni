//! 目的：POSIX shell 的 shell-only shim 入口——Linux / macOS 宿主与 guest 共用的函数定义前缀。
//! 管：函数定义前缀与 Python 路径引用。
//! 不管：何时选它（`detail::shell_control::prepare` 按实际执行目标的 OS 选）、队列与工具执行。
//! 联动：`detail::shell_control::prepare` 调它。
/// 目的：按 POSIX 单引号规则引用 shim 路径，返回可直接拼在用户命令前的函数前缀。
/// 参数：`py` = shim 脚本路径；`exe` = 仅 guest 档的 `solomni-mini` 路径（给定时 `filetools` 直通它，其余仍走 shim）；`interp` = 执行 shim 的解释器名（guest 用 `python3`，宿主沿用 `python`）。
pub(crate) fn prefix(py: &str, exe: Option<&str>, interp: &str) -> String {
    let py = py.replace('\'', "'\\''");
    let interp = interp.replace('\'', "'\\''");
    if let Some(exe) = exe {
        let exe = exe.replace('\'', "'\\''");
        return format!(
            "solomni() {{ if [ \"${{1:-}}\" = \"filetools\" ]; then '{exe}' \"$@\"; else {interp} '{py}' \"$@\"; fi; }}; if [ -n \"$BASH_VERSION\" ]; then export -f solomni; fi; "
        );
    }
    format!(
        "solomni() {{ {interp} '{py}' \"$@\"; }}; if [ -n \"$BASH_VERSION\" ]; then export -f solomni; fi; "
    )
}
