//! 目的：PowerShell 语法的 shell-only shim 入口——Windows 宿主与 Windows guest 共用的函数定义前缀。
//! 管：函数定义前缀与 Python 路径引用。
//! 不管：何时选它（`detail::shell_control::prepare` 按实际执行目标的 OS 选）、队列与工具执行。
//! 联动：`detail::shell_control::prepare` 调它。
/// 目的：按 PowerShell 单引号规则引用 shim 路径，返回可直接拼在用户命令前的函数前缀。
/// 参数：`exe` = 本机档的真实 solomni 可执行文件；给定时 `filetools` 子命令直通它（不经过产品 CLI 队列），其余仍走 shim。
pub(crate) fn prefix(py: &str, exe: Option<&str>) -> String {
    let py = py.replace('\'', "''");
    if let Some(exe) = exe {
        let exe = exe.replace('\'', "''");
        return format!(
            "function global:solomni {{ if ($args.Count -gt 0 -and $args[0] -eq 'filetools') {{ & '{exe}' @args }} else {{ python '{py}' @args }} }}; "
        );
    }
    format!("function global:solomni {{ python '{py}' @args }}; ")
}
