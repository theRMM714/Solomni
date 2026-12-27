//! 目的：`process` 的 Windows 后端——容器围栏准备、幂等收尾与 PowerShell shell。
//! 管：先授权可达范围再拉起守门进程；Job Object 收树；PowerShell 临时脚本与程序选择。
//! 不管：一次执行的公共轮询与回执（在门面）；围栏策略与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/process.rs` 按平台选中；围栏机制在 `confine`。

use super::*;
use crate::kernel::domain::render::render;
use crate::kernel::ports::{FenceCase, FenceVerdict, ShellRun};
use std::os::windows::fs::MetadataExt;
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
    let command = format!(
        "{} -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File {}",
        tools.powershell_program_for(policy),
        name
    );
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

/// 目的：一个候选解释器在 PATH 上是什么（判据在 `exe_fact`，决策在 `pick_powershell`——两者都便于三态覆盖）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExeFact {
    /// 目的：PATH 里找不到这个程序。
    Missing,
    /// 目的：真实可执行文件（本机安装的 pwsh 7）。
    Real,
    /// 目的：应用执行别名（Microsoft Store 的 0 字节重解析点）——cmd 起不来它，进不了围栏。
    AppAlias,
}

/// 目的：选这次 shell 的解释器：显式覆盖优先；无沙箱档允许 pwsh 别名（它能真起），围栏档只有真身才用。
/// 约束：纯函数——事实由 `exe_fact` 给出，这里不碰文件系统；显式覆盖不做判据（只给真机验 5.1 回退）。
fn pick_powershell(
    override_program: Option<&'static str>,
    pwsh: ExeFact,
    unfenced: bool,
) -> &'static str {
    if let Some(program) = override_program {
        return program;
    }
    match pwsh {
        ExeFact::Real => "pwsh",
        ExeFact::AppAlias if unfenced => "pwsh",
        ExeFact::Missing | ExeFact::AppAlias => "powershell",
    }
}

/// 目的：把 `find_exe` 的结果按「能不能真起进程」分类：应用执行别名不算解释器。
fn exe_fact(path: Option<&std::path::Path>) -> ExeFact {
    let Some(path) = path else {
        return ExeFact::Missing;
    };
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return ExeFact::Missing;
    };
    if looks_like_app_exec_alias(
        meta.file_attributes(),
        meta.file_type().is_symlink(),
        meta.len(),
    ) {
        ExeFact::AppAlias
    } else {
        ExeFact::Real
    }
}

/// 目的：应用执行别名的判据本体（纯函数）：带重解析点、不是符号链接、0 字节。
/// 约束：符号链接（同样是重解析点，但指向真身）按真身用；目录不会走到这里（`find_exe` 只认文件）。
fn looks_like_app_exec_alias(attributes: u32, is_symlink: bool, len: u64) -> bool {
    /// 目的：`FILE_ATTRIBUTE_REPARSE_POINT`——重解析点（应用执行别名与符号链接都有）。
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && !is_symlink && len == 0
}

/// 目的：这次 shell 用哪个 PowerShell：显式覆盖优先，否则 pwsh 7 优先、powershell 5.1 回退（围栏档别名不算 pwsh 7）。
fn resolve_powershell(tools: &ProcTools, unfenced: bool) -> &'static str {
    let found = crate::kernel::detail::host_probe::find_exe("pwsh");
    pick_powershell(
        tools.platform.shell_ps,
        exe_fact(found.as_deref()),
        unfenced,
    )
}

/// 目的：当前宿主实际会用哪个 PowerShell、版本多少——提示词环境块只说事实，不再猜“可能是 5.1”。
/// 约束：与 `pick_powershell` 同一条判据；版本探测失败只如实写“版本未探明”，不虚构版本号。
pub(super) fn host_shell_description(unfenced: bool) -> String {
    let found = crate::kernel::detail::host_probe::find_exe("pwsh");
    let program = pick_powershell(None, exe_fact(found.as_deref()), unfenced);
    let version = probe_powershell_version(program);
    match (program, version) {
        ("pwsh", Some(v)) => format!("PowerShell {v}（pwsh；支持 `&&` / `||`）"),
        ("pwsh", None) => "PowerShell 7（pwsh；版本未探明；支持 `&&` / `||`）".to_string(),
        (_, Some(v)) => format!(
            "Windows PowerShell {v}（powershell；不支持 `&&` / `||`，用 `;` 或 `if (...)`）"
        ),
        (_, None) => {
            "Windows PowerShell（powershell；版本未探明；不支持 `&&` / `||`，用 `;` 或 `if (...)`）"
                .to_string()
        }
    }
}

/// 目的：跑一次只读版本探针（pwsh --version / powershell $PSVersionTable）；失败返回 None。
fn probe_powershell_version(program: &str) -> Option<String> {
    let args: Vec<String> = if program == "pwsh" {
        vec!["--version".to_string()]
    } else {
        vec![
            "-NoLogo".to_string(),
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string(),
            "$PSVersionTable.PSVersion.ToString()".to_string(),
        ]
    };
    let found = crate::kernel::detail::host_probe::find_exe(program);
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(p) = found {
        candidates.push(p);
    }
    // 别名路径若在探针进程起不来，退回按 PATH 名字再试一次；真起不来就返回 None。
    candidates.push(std::path::PathBuf::from(program));
    for path in candidates {
        let run = super::Run {
            program: &path,
            args: &args,
            env: &[],
            cwd: None,
            timeout: std::time::Duration::from_secs(8),
            stdin: None,
            owner: "shell-version",
        };
        let Ok(done) = super::run_to_end(&run) else {
            continue;
        };
        if !done.ok() {
            continue;
        }
        let text = done.stdout_text();
        let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
        let version = if program == "pwsh" {
            line.strip_prefix("PowerShell")
                .unwrap_or(line)
                .trim()
                .to_string()
        } else {
            line.to_string()
        };
        if !version.is_empty() {
            return Some(version);
        }
    }
    None
}

/// 目的：PowerShell 脚本前导的固定头部——Windows PowerShell 5.1 在容器里自动加载内核模块会带非终止错误；
///   先按 Continue 载入常用模块，再开 Stop（否则 Stop 会把加载错误变终止，Set-Location 之类就成了「命令不存在」）。
///   当前定位切不过去的报告行在写脚本时由回执码 shell.ps-locate-failed 渲染，嵌在 HEAD 与 TAIL 之间。
const PS_PRELUDE_HEAD: &str = concat!(
    "try { Import-Module Microsoft.PowerShell.Management, Microsoft.PowerShell.Utility -ErrorAction SilentlyContinue } catch { }\n",
    "$ErrorActionPreference = 'Stop'\n",
    // UTF8 必须无 BOM：Windows PowerShell 5.1 的 [Text.Encoding]::UTF8 带 BOM，管道给原生程序会污染输入。
    "try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false) } catch { }\n",
    "$OutputEncoding = New-Object System.Text.UTF8Encoding($false)\n",
    // 当前定位必须落在脚本所在目录（即工具进程的工作目录）：切不过去就如实报到 stderr。
    "try { Set-Location -LiteralPath $PSScriptRoot -ErrorAction Stop }\n",
    "catch {\n",
    "    if ((Get-Location).Path -ne $PSScriptRoot) {\n",
);

/// 目的：前导里当前定位切换失败分支的收尾；中间报告行的 {0}/{1} 由 PowerShell 的 -f 在运行时填
///   （$PSScriptRoot / 异常消息）。
const PS_PRELUDE_TAIL: &str = concat!("    }\n", "}\n");

/// 目的：PowerShell 脚本的退出码尾巴——原生进程的码原样带出。
const PS_TAIL: &str = "\nif ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }\n";

/// 目的：把 shell 脚本写进 cwd 下的临时 .ps1（UTF-8 BOM + 错误即止 / 输出编码前导 + 退出码尾巴）；返回相对名与全路径。
/// 约束：create_new 防跟随同名符号链接；名字由本进程生成，不含模型内容。
fn write_shell_script(run: &ShellRun<'_>) -> Result<(String, PathBuf), String> {
    let dir = if !run.fence.cwd.as_os_str().is_empty() {
        run.fence.cwd.clone()
    } else {
        run.fence.home.clone()
    };
    if dir.as_os_str().is_empty() {
        return Err(render(&Note::error(codes::SHELL_NO_SANDBOX)));
    }
    let pid = std::process::id();
    for n in 0..100u32 {
        let name = format!(".solomni-shell-{}-{}.ps1", pid, n);
        let path = dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                // 未处理错误由包装器收成 exit 1：不依赖宿主进程对"未捕获终止错误"的收场路径。
                // 当前定位失败报告行按回执码渲染；渲染出的 {0}/{1} 嵌进脚本由 PowerShell 的 -f 填。
                let locate_failed = render(
                    &Note::info(codes::SHELL_PS_LOCATE_FAILED)
                        .arg("p0", "{0}")
                        .arg("p1", "{1}"),
                );
                let prelude = format!(
                    "{}        [Console]::Error.WriteLine((\"{}\" -f $PSScriptRoot, $_.Exception.Message))\n{}",
                    PS_PRELUDE_HEAD, locate_failed, PS_PRELUDE_TAIL
                );
                let body = format!(
                    "{}try {{\n{}\n}} catch {{\n    [Console]::Error.WriteLine(($_ | Out-String))\n    exit 1\n}}\n{}",
                    prelude, run.script, PS_TAIL
                );
                let mut bytes = vec![0xEF, 0xBB, 0xBF];
                bytes.extend_from_slice(body.as_bytes());
                if let Err(e) = f.write_all(&bytes) {
                    let _ = std::fs::remove_file(&path);
                    return Err(render(
                        &Note::error(codes::SHELL_WRITE_SCRIPT_FAILED).arg("detail", e),
                    ));
                }
                return Ok((name, path));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(render(
                    &Note::error(codes::SHELL_CREATE_SCRIPT_FAILED).arg("detail", e),
                ));
            }
        }
    }
    Err(render(&Note::error(codes::SHELL_CREATE_SCRIPT_EXHAUSTED)))
}

#[cfg(test)]
mod tests;
