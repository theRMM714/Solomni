//! 目的：PowerShell 语法的 shell-only shim 入口——Windows 宿主与 Windows guest 共用的函数定义前缀。
//! 管：函数定义前缀与 Python 路径引用。
//! 不管：何时选它（`detail::shell_control::prepare` 按实际执行目标的 OS 选）、队列与工具执行。
//! 联动：`detail::shell_control::prepare` 调它。
/// 目的：按 PowerShell 单引号规则引用 shim 路径，返回可直接拼在用户命令前的函数前缀。
/// 约束：本机档与 Windows guest 都只走 shim（guest 的 filetools 由 guest 侧 `solomni-mini` 统一接），
///   不在此处直通宿主可执行文件。
pub(crate) fn prefix(py: &str) -> String {
    let py = py.replace('\'', "''");
    format!("function global:solomni {{ python '{py}' @args }}; ")
}
