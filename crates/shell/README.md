# solomni-shell

产品无关的 shell 库：平台解释器选择、POSIX/PowerShell 脚本包装、宿主 shell 描述，以及不套产品围栏的一次性执行 API。

## 边界

- 管：`posix_command()`、`pick_powershell()` / `pick_powershell_from_candidates()` / `pwsh_candidates()` / `ExeFact` / `exe_fact()` / `looks_like_app_exec_alias()` / `is_app_exec_link_tag()`、`write_script()`（Windows 临时 `.ps1`）、`host_shell_description()` 与 `run()`（直接起进程的一次性执行）。
- 不管：产品围栏、进程守门、沙箱可达范围、工具面、CLI shim、工具参数契约与回执文案；这些留在 `solomni-kernel`、`sandbox` 与各产品资源。
- 依赖：无产品业务单元依赖；内核与产品可依赖本库。
