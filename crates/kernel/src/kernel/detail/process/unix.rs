//! 目的：`process` 的非 Windows 后端——没有容器围栏准备，用进程组收树，shell 优先 bash、无 bash 回退 sh。
//! 管：进程组创建与按组杀树；把 shell 脚本经 stdin 交给 `bash -c` / `sh -c`。
//! 不管：一次执行的公共轮询与回执（在门面）；围栏策略与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/process.rs` 在非 Windows 目标选中。

use super::*;
use crate::kernel::ports::ShellRun;
use std::path::PathBuf;

/// 目的：非 Windows 没有需要随工具执行器一起保存的平台状态。
pub(super) struct State;

impl State {
    /// 目的：非 Windows 不保存产品安装根与授权步骤（没有容器围栏可装）。
    pub(super) fn new(_root: PathBuf, _dir: PathBuf, _acl: AclStep) -> State {
        State
    }
}

/// 目的：非 Windows 没有容器围栏，直接返回「未准备、无家目录」。
pub(super) fn prepare(ctx: PrepareCtx<'_>) -> Prepared {
    // 非 Windows 没有容器围栏准备：这些字段只在 Windows 后端被读，显式忽略以免被误读成漏用。
    let _ = (
        ctx.tools,
        &ctx.tools.platform,
        ctx.fence,
        ctx.policy,
        ctx.command,
        ctx.ask,
        ctx.gate,
        ctx.strict,
    );
    Prepared {
        stop: None,
        prepared: false,
        unfenced_note: None,
        root: None,
        ledger_dir: None,
    }
}

/// 目的：Unix 起独立进程组；其它非 Windows 目标不做额外配置。
pub(super) fn configure_spawn(cmd: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

/// 目的：按进程组杀整棵树；没有进程组语义的平台退回单进程终止。
pub(super) fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // 负 pid = 整个进程组（守门进程是组长，组员含 shell 与工具本身）。
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.wait();
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 目的：非 Windows 的 shell——外层守门进程本身就是 `sh -c`，这里再起一个 bash（没有就 sh）读 stdin。
/// 约束：脚本不会与命令的 stdin 抢同一条流；SHELL 与 npm 的 script-shell 指向真正执行它的那个解释器。
pub(super) fn run_shell(
    tools: &ProcTools,
    run: &ShellRun<'_>,
    policy: &crate::kernel::contracts::fence::FenceRunPolicy,
) -> RunOutcome {
    let command = r#"if command -v bash >/dev/null 2>&1; then SHELL=$(command -v bash); export SHELL; npm_config_script_shell="$SHELL"; export npm_config_script_shell; exec bash -c "$(cat)"; else SHELL=/bin/sh; export SHELL; npm_config_script_shell=/bin/sh; export npm_config_script_shell; exec sh -c "$(cat)"; fi"#;
    tools.run_inner(
        run.fence,
        policy,
        command,
        run.script,
        &[],
        run.path,
        run.ask,
        run.gate,
        RunPlan {
            timeout: run.timeout,
            shell: true,
            cancel: run.cancel,
        },
    )
}
