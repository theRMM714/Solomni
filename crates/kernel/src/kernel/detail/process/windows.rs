//! 目的：`process` 的 Windows 后端——容器围栏准备、幂等收尾与 PowerShell shell。
//! 管：先授权可达范围再拉起守门进程；Job Object 收树；PowerShell 临时脚本与程序选择。
//! 不管：一次执行的公共轮询与回执（在门面）；围栏策略与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/process.rs` 按平台选中；围栏机制在 `confine`。

use super::*;
use crate::kernel::domain::render::render;
use crate::kernel::ports::{FenceCase, FenceVerdict, ShellRun};
#[cfg(test)]
pub(super) use solomni_shell::{ExeFact, looks_like_app_exec_alias, pick_powershell};
use solomni_shell::{ScriptError, pick_powershell_from_candidates, pwsh_candidates};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// 目的：围栏没装上时的收场——命令没有执行（正文为空，只有一条 `fence.failed` 说明）。
fn fence_not_entered() -> RunOutcome {
    RunOutcome {
        ok: false,
        severity: Severity::Error,
        output: String::new(),
        notes: vec![Note::error(codes::FENCE_FAILED)],
    }
}

/// 目的：Windows 侧需要随工具执行器一起持有的状态。
pub(super) struct State {
    root: PathBuf,
    dir: PathBuf,
    /// 目的：本执行器参不参与授权写 ACL——不参与时既不写 ACL，也不提示未授权。
    acl: AclStep,
    disclosed: Arc<AtomicBool>,
    shell_ps: Option<&'static str>,
}

impl State {
    /// 目的：保存组合根注入的产品安装根与授权步骤。
    pub(super) fn new(root: PathBuf, dir: PathBuf, acl: AclStep) -> State {
        State {
            root,
            dir,
            acl,
            disclosed: Arc::new(AtomicBool::new(false)),
            shell_ps: None,
        }
    }
}

/// 目的：Windows 的围栏准备——参与授权步骤时按用户授权写 ACL；参与但未授权时提示一次；不参与的执行器只做机制自检。
pub(super) fn prepare(ctx: PrepareCtx<'_>) -> Prepared {
    // 选了「无沙箱」的会话：不装任何 ACL，也不做机制自检——如实按无围栏跑。
    if ctx.policy.unfenced {
        return Prepared {
            stop: None,
            prepared: false,
            // 会话级选择在创建时已经确认过：正常无围栏执行不是每次调用都要提醒的异常，
            // 不往回执里塞说明，也不把 severity 抬成 warning（成功应保持绿色）。
            // 逐次「本轮无围栏跑一次」仍由下面的 gate 裁决给出 unfenced_note。
            unfenced_note: None,
            root: Some(ctx.tools.platform.root.clone()),
            ledger_dir: Some(ctx.tools.platform.dir.clone()),
        };
    }
    let tools = ctx.tools;
    let fence = ctx.fence;
    let mut prepared = false;
    let mut note: Option<String> = None;
    if tools.platform.acl.authorized() == Some(true) {
        // 围栏准备单独计时：首调用逐条写 ACL 常常占掉整次耗时的绝大部分，回执要能分辨它。
        let fence_started = Instant::now();
        let prep = confine::windows::prepare_fence_with_view(
            fence,
            ctx.command,
            &tools.platform.root,
            &tools.platform.dir,
            tools.log.as_ref(),
            ctx.shell,
        );
        let steps = prep.steps.clone();
        super::FENCE_PREP.with(|slot| {
            slot.set(Some(FenceTiming {
                total: fence_started.elapsed(),
                steps,
            }))
        });
        // 可选落点授不上只记事实（不牵动这次执行）：写进诊断日志，回执里不打扰模型。
        for n in &prep.notes {
            ctx.tools.log.info(
                "fence::windows",
                &render(
                    &Note::info(codes::FENCE_MECH_OPTIONAL_NOTE)
                        .arg("note", crate::kernel::domain::render::blocked(n)),
                ),
            );
        }
        // 必要落点授不上：机制只把事实交给裁决端口；没有端口就按 fail-closed 拒绝。
        if prep.ok() {
            prepared = true;
        } else if let Some(blocked) = &prep.blocked {
            let Some(gate) = ctx.gate else {
                return Prepared {
                    stop: Some(fence_not_entered()),
                    prepared: false,
                    unfenced_note: None,
                    root: None,
                    ledger_dir: None,
                };
            };
            let case = FenceCase {
                blocked,
                strict: ctx.strict,
                unfenced_possible: !fence.cwd.as_os_str().is_empty() && fence.cwd.is_dir(),
                tag: &fence.tag,
                ask: ctx.ask,
            };
            match gate.decide(&case) {
                FenceVerdict::Unfenced { note: n } => note = Some(n),
                FenceVerdict::Refused { output } => {
                    return Prepared {
                        stop: Some(RunOutcome::failed(output)),
                        prepared: false,
                        unfenced_note: None,
                        root: None,
                        ledger_dir: None,
                    };
                }
            }
        }
    } else if unauthorized_notice_once(&tools.platform.acl, &tools.platform.disclosed) {
        tools.log.warn(
            "fence::windows",
            &render(&Note::warning(codes::FENCE_MECH_UNAUTHORIZED)),
        );
    }
    if !prepared
        && note.is_none()
        && let Some(outcome) =
            refuse_when_broken(confine::verify(fence, ctx.command), ctx.tools.log.as_ref())
    {
        return Prepared {
            stop: Some(outcome),
            prepared: false,
            unfenced_note: None,
            root: None,
            ledger_dir: None,
        };
    }
    Prepared {
        stop: None,
        prepared,
        unfenced_note: note,
        root: Some(tools.platform.root.clone()),
        ledger_dir: Some(tools.platform.dir.clone()),
    }
}

impl ProcTools {
    /// 目的：强制 shell 用哪个 PowerShell（Windows 真机验 5.1 回退）；None = 自动。
    #[cfg(test)]
    pub(super) fn with_powershell(mut self, program: Option<&'static str>) -> ProcTools {
        self.platform.shell_ps = program;
        self
    }
}

/// 目的：Windows 的进程树由守门进程的 Job Object 兜住，拉起前不需要额外配置。
pub(super) fn configure_spawn(_cmd: &mut std::process::Command) {}

/// 目的：Windows 杀树——守门进程一死，它 Job Object 里的整棵树随之消亡。
pub(super) fn kill_tree(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// 目的：Windows 的 shell——把脚本写成临时 `.ps1` 交给 PowerShell 执行。
pub(super) fn run_shell(
    tools: &ProcTools,
    run: &ShellRun<'_>,
    policy: &crate::kernel::contracts::fence::FenceRunPolicy,
) -> RunOutcome {
    let (name, file) = match tools.shell_script_file(run) {
        Ok(v) => v,
        Err(e) => return RunOutcome::failed(e),
    };
    let command = solomni_shell::powershell_invocation(tools.powershell_program_for(policy), &name);
    // shell 的脚本不在命令行里，解释器基线看不到 node：Windows 容器里 node 需要跳过 realpath。
    let env = vec![(
        "NODE_OPTIONS".to_string(),
        confine::NODE_REALPATH_FLAGS.to_string(),
    )];
    let out = tools.run_inner(
        run.fence,
        policy,
        &command,
        "",
        &env,
        run.path,
        run.ask,
        run.gate,
        RunPlan {
            timeout: run.timeout,
            shell: true,
            cancel: run.cancel,
        },
    );
    let _ = std::fs::remove_file(&file);
    out
}

/// 目的：未授权时段遇到机制自检结论时的放行规矩——**只有本机装不上能降级**；
///   自检已确认机制有效却仍装不上 = 我们写错了，所以拒绝执行（命令不落进程）。
pub(crate) fn refuse_when_broken(
    verdict: confine::FenceVerdict,
    log: &(dyn crate::kernel::ports::Log + Send + Sync),
) -> Option<RunOutcome> {
    match verdict {
        confine::FenceVerdict::Broken(note) => {
            // 日志走开发者通道：只留码与字段，不进语言目录（文案由探针按源语言渲染）。
            log.error(
                "fence::windows",
                &format!(
                    "{} reason={} detail={}",
                    note.code,
                    note.args.get("reason").map(String::as_str).unwrap_or(""),
                    note.args.get("detail").map(String::as_str).unwrap_or("")
                ),
            );
            Some(fence_not_entered())
        }
        confine::FenceVerdict::Enforced | confine::FenceVerdict::EnvUnavailable(_) => None,
    }
}

impl ProcTools {
    /// 目的：按这次执行的围栏策略选 PowerShell——无沙箱档允许 Store 的 pwsh 7 应用执行别名，围栏档仍回退 5.1。
    pub(super) fn powershell_program_for(
        &self,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    ) -> &'static str {
        resolve_powershell(self, policy.unfenced)
    }

    /// 目的：把 shell 脚本写成临时 `.ps1`（shell 后端与测试共用）。
    pub(super) fn shell_script_file(
        &self,
        run: &ShellRun<'_>,
    ) -> Result<(String, PathBuf), String> {
        write_shell_script(run)
    }
}

/// 目的：这次 shell 用哪个 PowerShell：显式覆盖优先；否则从 PATH 候选里选——围栏档取第一个真身
///   （项目内补齐的 portable pwsh 在 PATH 最前），无沙箱档允许别名；都没有才回退 Windows PowerShell 5.1。
fn resolve_powershell(tools: &ProcTools, unfenced: bool) -> &'static str {
    let candidates = pwsh_candidates();
    pick_powershell_from_candidates(tools.platform.shell_ps, &candidates, unfenced)
}

/// 目的：把 shell 脚本写成临时 .ps1；临时文件格式与解释器规则在 solomni-shell，本处只做错误回执映射。
fn write_shell_script(run: &ShellRun<'_>) -> Result<(String, PathBuf), String> {
    let dir = if !run.fence.cwd.as_os_str().is_empty() {
        run.fence.cwd.clone()
    } else {
        run.fence.home.clone()
    };
    if dir.as_os_str().is_empty() {
        return Err(render(&Note::error(codes::SHELL_NO_SANDBOX)));
    }
    let locate_failed = render(
        &Note::info(codes::SHELL_PS_LOCATE_FAILED)
            .arg("p0", "{0}")
            .arg("p1", "{1}"),
    );
    solomni_shell::write_script(&dir, run.script, &locate_failed).map_err(|e| match e {
        ScriptError::NoDir => render(&Note::error(codes::SHELL_NO_SANDBOX)),
        ScriptError::Create(e) => {
            render(&Note::error(codes::SHELL_CREATE_SCRIPT_FAILED).arg("detail", e))
        }
        ScriptError::Write(e) => {
            render(&Note::error(codes::SHELL_WRITE_SCRIPT_FAILED).arg("detail", e))
        }
        ScriptError::Exhausted => render(&Note::error(codes::SHELL_CREATE_SCRIPT_EXHAUSTED)),
    })
}

#[cfg(test)]
mod tests;
