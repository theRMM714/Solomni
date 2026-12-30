//! 目的：进程的对外面——起一个长驻子进程、杀树、围栏准备的耗时交棒。
//! 管：`spawn`（`Spawn` → `Daemon`）、`run_to_end`（跑系统工具到结束）、`run_shell_to_end`（把模块 command 串交系统 shell 不走围栏直跑）、`FenceTiming` / `take_fence_prep`。
//! 不管：命令行怎么拼、就绪判据与停机语义（在单元）；父死子亡与账本的实现（在 `detail/procs`）。
//! 联动：单元侧与守门进程经本面取；内核内部直接取 `detail` 下的机制。

pub use crate::kernel::detail::process::{Done, Run, run_to_end, take_fence_prep};
pub use crate::kernel::detail::procs::ProcessBook;
pub use crate::kernel::detail::procs::daemon::Daemon;
pub use crate::kernel::detail::procs::pty::{Pty, Size as PtySize, open as open_pty};
pub use crate::kernel::detail::procs::spawn::{Spawn, Stream, spawn};
// 宿主 pwsh 候选事实：工具链回退报告与 shell 选择共用 solomni-shell 的同一份判据（不在业务层重写）。
pub use solomni_shell::{ExeFact, PwshCandidate, choose_pwsh, pwsh_candidates};

/// 目的：当前宿主实际会用的 shell 与版本——提示词环境块只写探到的事实（Windows PowerShell / pwsh / bash / sh）。
///   Windows 围栏档从 PATH 候选里取第一个真身（项目内补齐的 portable pwsh 优先），只有 MSIX 应用执行别名时
///   回退 Windows PowerShell 5.1 并在描述里说明原因；无沙箱档允许 Store 的 pwsh 7 应用执行别名。
/// 约束：结果按 unfenced 两个值缓存（探针不随每次提示词渲染重复起进程）。
pub fn host_shell_description(unfenced: bool) -> String {
    use std::sync::OnceLock;
    static FENCED: OnceLock<String> = OnceLock::new();
    static UNFENCED: OnceLock<String> = OnceLock::new();
    let slot = if unfenced { &UNFENCED } else { &FENCED };
    slot.get_or_init(|| crate::kernel::detail::process::host_shell_description(unfenced))
        .clone()
}

/// 目的：把一条由系统 shell 解释的命令串（`module.yaml` 的 `command`）跑到结束——只给无围栏的独立直跑器用。
/// 约束：不装围栏、不裁剪环境、不用产品根；子进程继承调用者当前权限与环境（独立直跑的明确降级）。
///   需要围栏的产品内调用走 `ProcessRunner`，不经过这里。`command` 必须是已按声明校验过的作者声明。
pub fn run_shell_to_end(
    command: &str,
    cwd: &std::path::Path,
    stdin: Option<&[u8]>,
    timeout: std::time::Duration,
    owner: &str,
) -> Result<Done, String> {
    let cmd = crate::kernel::detail::launch::shell_command(command);
    let program = cmd.get_program().to_os_string();
    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let run = Run {
        program: std::path::Path::new(&program),
        args: &args,
        env: &[],
        cwd: Some(cwd),
        timeout,
        stdin,
        owner,
    };
    run_to_end(&run)
}
