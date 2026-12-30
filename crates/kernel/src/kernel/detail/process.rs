//! 目的：工具执行适配器——把本单元放行的工具命令拉进围栏里跑（实现 kernel 共享的 ProcessRunner 端口）。
//! 管：外层拉起守门进程（本程序的 --fence-run 模式）；由它把围栏与环境白名单装进真正的工具进程；stdin 送参、stdout/stderr 截获、超时连根杀树、输出截断。
//! 不管：命令行与可达范围的策略（由调用方派生后传入）；命令来自 module.yaml，JSON 参数走 stdin（不进命令行）。
//! 联动：围栏机制在 confine；ProcessRunner 端口形状见 crates/kernel/src/kernel/ports.rs。

use crate::kernel::contracts::fence::{Access, FencePlan, NetPolicy};
use crate::kernel::contracts::note::{Note, Severity, codes, severity_of};
use crate::kernel::contracts::run::RunOutcome;
use crate::kernel::detail::confine;
use crate::kernel::detail::io::admit;
use crate::kernel::ports::{FenceGate, ProcessRunner};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(windows)]
pub(crate) use windows::refuse_when_broken;
#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as platform;

// 围栏准备的耗时经同线程交棒给回执：run_inner 的 Windows 分支写入，调用方读过即清（见 take_fence_prep）。
// 不走 RunOutcome：端口只陈述成功与输出（kernel/contracts/run.rs）；thread_local! 不产文档，注释用 //。
thread_local! {
    static FENCE_PREP: std::cell::Cell<Option<FenceTiming>> = const { std::cell::Cell::new(None) };
}

/// 目的：一次围栏准备的耗时交棒：总耗时 + 真写 ACL 的分步明细（每条授权一条；纯命中时为空）。
/// 约束：分步明细只用于解释「时间花在哪」，不改回执行文——回执仍只读总秒数（`total`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FenceTiming {
    /// 目的：整段 prepare_fence 的墙钟耗时（回执的「其中围栏准备 N 秒」用它）。
    pub total: Duration,
    /// 目的：真写 ACL 的步骤（解释器目录 / 祖先链 / 受保护根 / 可信基座），纯命中为空。
    pub steps: Vec<confine::FenceStep>,
}

/// 目的：读走本次 shell 执行的围栏准备耗时（读即清：同一线程的下一趟不会读到这一趟的值）。
/// 约束：只有 Windows 且真的走到围栏准备时才有值；其它平台 / 未授权写权限 / 参数拒绝都恒为 None。
pub fn take_fence_prep() -> Option<FenceTiming> {
    FENCE_PREP.with(|slot| slot.take())
}

/// 目的：每趟执行开始前把交棒位置清空——上一趟没被取走的值不会漏给这一趟。
/// 约束：在 `run_inner` 入口调用（各平台都清，成本是一次线程本地写）；不判断有没有围栏准备。
fn reset_fence_prep() {
    FENCE_PREP.with(|slot| slot.set(None));
}

/// 目的：一次执行器是否参与「用户授权写本机目录 ACL」这一步。
/// 约束：`Machine` 读的是运行中的授权事实（设置热更新）；`NotApplicable` 是**设计上的不适用**——
///   构建是系统动作，AppContainer 的临时目录写不了文件，故构建执行器永不装容器围栏，与用户是否授权无关。
// 只有 Windows 的围栏准备读它：Unix 没有要写 ACL 的步骤，非 Windows 构建上如实放行死代码。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone)]
pub enum AclStep {
    /// 用机器级授权开关：true = 已授权，prepare 时先写 ACL。
    Machine(std::sync::Arc<std::sync::atomic::AtomicBool>),
    /// 本执行器不做授权步骤：不写 ACL，也不提示「未授权」。
    NotApplicable,
}

// 同上：非 Windows 构建上没有读授权位的地方。
#[cfg_attr(not(windows), allow(dead_code))]
impl AclStep {
    /// 目的：这一刻的授权事实——`Some(true)` 已授权、`Some(false)` 未授权，`None` 表示本执行器不参与这一步。
    /// 约束：`None` 不能读成「未授权」：不参与的执行器既不该写 ACL，也不该报授权提示。
    pub fn authorized(&self) -> Option<bool> {
        match self {
            AclStep::Machine(flag) => Some(flag.load(std::sync::atomic::Ordering::Relaxed)),
            AclStep::NotApplicable => None,
        }
    }
}

/// 目的：未授权提示的判据——只对参与授权步骤的执行器提示，且每个执行器只提示一次。
/// 约束：不参与的执行器不占用 `disclosed`，将来接上真正的授权开关也不会漏掉提示。
// 未授权提示只属于 Windows 的围栏准备；非 Windows 构建上它没有调用点。
#[cfg_attr(not(windows), allow(dead_code))]
fn unauthorized_notice_once(acl: &AclStep, disclosed: &std::sync::atomic::AtomicBool) -> bool {
    acl.authorized() == Some(false) && !disclosed.swap(true, std::sync::atomic::Ordering::Relaxed)
}

pub struct ProcTools {
    /// 目的：守门进程用的可执行文件（组合根注入当前程序路径）。
    pub exe: PathBuf,
    /// 目的：单次工具执行的超时（到时连根杀掉整棵树，ok = false）。
    pub timeout: Duration,
    /// 目的：本机围栏能力；这一趟要不要真强制由 `FenceRunPolicy` 给。
    pub mode: std::sync::Arc<crate::kernel::domain::fence::FenceMode>,
    /// 目的：平台侧状态——Windows 持有产品安装根、授权步骤与 PowerShell 覆盖；其余平台为空。
    platform: platform::State,
    /// 目的：测试注入的本地准入实例；`None` = 全局那一份（组合根按设置装配）。
    admission: Option<std::sync::Arc<admit::Admission>>,
    /// 目的：围栏准备的诊断日志；组合根注入，测试与未注入的组合走 `NoopLog`。
    log: std::sync::Arc<dyn crate::kernel::ports::Log + Send + Sync>,
}

impl ProcTools {
    /// 目的：组合根注入：当前可执行文件（守门进程就是它自己）、产品安装根与授权步骤。
    /// 约束：安装根不是台账目录——台账（`data/state`）由内核机制自己从它派生；
    ///   不写 ACL 的执行器给 `AclStep::NotApplicable`，别用「未授权的开关」冒充。
    pub fn new(exe: PathBuf, root: PathBuf, dir: PathBuf, acl: AclStep) -> ProcTools {
        ProcTools {
            exe,
            timeout: Duration::from_secs(30),
            mode: std::sync::Arc::new(crate::kernel::domain::fence::FenceMode::permissive()),
            platform: platform::State::new(root, dir, acl),
            admission: None,
            log: std::sync::Arc::new(crate::kernel::ports::NoopLog),
        }
    }

    /// 目的：测试注入一份本地准入实例（生产恒用全局那一份，随设置热更新）。
    #[cfg(test)]
    pub fn with_admission(mut self, admission: std::sync::Arc<admit::Admission>) -> ProcTools {
        self.admission = Some(admission);
        self
    }

    /// 目的：组合根注入本机围栏能力；缺省是“无要求”的测试替身。
    pub fn with_mode(
        mut self,
        mode: std::sync::Arc<crate::kernel::domain::fence::FenceMode>,
    ) -> ProcTools {
        self.mode = mode;
        self
    }

    /// 目的：组合根注入诊断日志；不注入时走 `NoopLog`。
    pub fn with_log(
        mut self,
        log: std::sync::Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    ) -> ProcTools {
        self.log = log;
        self
    }
}

/// 目的：只有 ShellRun 才把当前视图盘传给守门进程——模块/文件工具走宿主 cwd，不能沿用 shell 的视图盘。
fn view_for_job(shell: bool) -> Option<crate::kernel::contracts::view::ViewSpec> {
    if shell {
        crate::kernel::contracts::view::active()
    } else {
        None
    }
}

impl ProcessRunner for ProcTools {
    fn run(
        &self,
        fence: &FencePlan,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
        command: &str,
        args_json: &str,
        env: &[(String, String)],
        path: Option<&std::ffi::OsStr>,
        ask: Option<&dyn crate::kernel::ports::AskUser>,
        gate: Option<&dyn FenceGate>,
    ) -> RunOutcome {
        self.run_inner(
            fence,
            policy,
            command,
            args_json,
            env,
            path,
            ask,
            gate,
            RunPlan {
                timeout: self.timeout,
                shell: false,
                cancel: None,
            },
        )
    }

    fn run_shell(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    ) -> RunOutcome {
        self.run_shell_impl(run, policy)
    }
}

/// 目的：一次进程执行的机制选项——模块工具用默认超时与降级策略；shell 用按次超时、严格围栏与取消。
struct RunPlan<'a> {
    timeout: Duration,
    shell: bool,
    cancel: Option<&'a std::sync::atomic::AtomicBool>,
}

/// 目的：一次执行交给平台后端的上下文——围栏准备与进程收尾只看这些事实。
struct PrepareCtx<'a> {
    tools: &'a ProcTools,
    fence: &'a FencePlan,
    policy: &'a crate::kernel::contracts::fence::FenceRunPolicy,
    command: &'a str,
    ask: Option<&'a dyn crate::kernel::ports::AskUser>,
    gate: Option<&'a dyn FenceGate>,
    strict: bool,
    /// 目的：这是不是 ShellRun（视图盘只给 shell 型 cwd=home 的调用用；模块/文件工具走宿主 cwd）。
    #[cfg_attr(not(windows), allow(dead_code, reason = "只有 Windows 的围栏准备读它"))]
    shell: bool,
}

/// 目的：平台后端对「是否已准备围栏」的裁决：继续执行，或由裁决端口 / 机制错误直接收场。
struct Prepared {
    stop: Option<RunOutcome>,
    prepared: bool,
    unfenced_note: Option<String>,
    root: Option<std::path::PathBuf>,
    ledger_dir: Option<std::path::PathBuf>,
}

/// 目的：一次 shell 执行交回的原始事实——回执拼装只读这一包，参数表不随事实增多而变长。
struct ShellDone {
    out: String,
    err: String,
    timed_out: bool,
    cancelled: bool,
    code: Option<i32>,
}

/// 目的：守门进程这次交回的围栏事实：事件（装上 / 降级 / 拒绝 / 跑过）与这次申请的授权清单。
/// 约束：只是两个借用，按值传等于复制两个指针（回执拼装要多处读取同一份事实）。
#[derive(Clone, Copy)]
struct FenceTrace<'a> {
    events: &'a [confine::Event],
    plan: &'a FencePlan,
}

impl ProcTools {
    /// 目的：一次进程执行的公共体（准备围栏、拉起守门进程、送 stdin、等待/取消/超时、拼回执）。
    /// 参数：`plan` 区分模块工具与 shell；strict = 围栏必须真强制，由裁决端口按该事实处理。
    #[allow(clippy::too_many_arguments)]
    fn run_inner(
        &self,
        fence: &FencePlan,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
        command: &str,
        stdin_payload: &str,
        env: &[(String, String)],
        path: Option<&std::ffi::OsStr>,
        ask: Option<&dyn crate::kernel::ports::AskUser>,
        gate: Option<&dyn FenceGate>,
        plan: RunPlan<'_>,
    ) -> RunOutcome {
        // 上一趟的交棒只对那一趟有效：新一趟先清空，这趟没走到围栏准备就保持空（读即清见 take_fence_prep）。
        reset_fence_prep();
        // 进程名额先取：拒绝时连围栏准备都不做（零副作用），等待者可被本趟的停止位打断。
        let admission: &admit::Admission = match &self.admission {
            Some(local) => local,
            None => admit::global(),
        };
        let stop = || {
            plan.cancel
                .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
        };
        let wait = admit::Wait::new(admit::WAIT_BUDGET).cancel_with(&stop);
        let owner = if !fence.lease.is_empty() {
            fence.lease.as_str()
        } else if !fence.tag.is_empty() {
            fence.tag.as_str()
        } else {
            "process"
        };
        let _permit = match admission.acquire_process(admit::Lane::Interactive, owner, &wait) {
            Ok(permit) => permit,
            Err(e) => return RunOutcome::failed(e.to_string()),
        };
        // 平台后端决定要不要先准备围栏：Windows 的容器围栏要先把可达范围授权给容器 SID；
        // 其余平台没有这一步，直接返回「未准备、无家目录」。
        let Prepared {
            stop,
            prepared,
            unfenced_note,
            root,
            ledger_dir,
        } = platform::prepare(PrepareCtx {
            tools: self,
            fence,
            policy,
            command,
            ask,
            gate,
            strict: (policy.require_fs || policy.require_net) && !policy.allow_degraded,
            shell: plan.shell,
        });
        if let Some(outcome) = stop {
            return outcome;
        }
        // 这一趟的围栏要求：机制不可用且本次不允许降级时，工具**不执行**。
        // shell 严格模式不看本进程降级：它的围栏要求恒为真，由守门进程按 FENCE_FAILED 拒绝。
        if unfenced_note.is_none()
            && let Err(note) = self.mode.check_run(policy, fence, prepared)
        {
            return RunOutcome {
                ok: false,
                severity: Severity::Error,
                output: String::new(),
                notes: vec![note],
            };
        }
        // 结构化回报通道：守门进程把「哪块围栏没装上 / 按本次要求拒绝执行 / 命令真的起了」写成事件交回来，
        // 与工具自己的输出流物理分离（见 confine::report）。先建再组作业：Windows 的落点要随作业过去。
        let channel = confine::Channel::open();
        let job = confine::FenceJob {
            plan: fence.clone(),
            prepared,
            product_home: root,
            ledger_dir,
            // 视图盘只给 shell：同一 cwd 的模块/文件工具走宿主 cwd，否则相对 helper 程序名在容器里解析不到。
            view: view_for_job(plan.shell),
            policy: *policy,
            report: channel.job_field(),
            channel: channel.channel_field(),
            env_keys: env.iter().map(|(k, _)| k.clone()).collect(),
        };
        let mut cmd = confine::launcher(&self.exe, &job, command);
        channel.attach(&mut cmd);
        cmd.current_dir(&fence.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // 环境白名单：不继承父进程环境（密钥与无关凭据不进工具进程）；HOME/TEMP 落进该 agent 的私有沙箱。
        cmd.env_clear();
        for (k, v) in confine::fence_env(fence, command) {
            cmd.env(k, v);
        }
        if policy.unfenced {
            cmd.env_remove(crate::kernel::detail::launch::FENCE_SCOPE_ENV);
        }
        // 本机档运行包的生效 PATH：只覆盖这一趟，不改进程全局。
        if let Some(p) = path {
            cmd.env("PATH", confine::with_sandbox_bin(fence, p.to_os_string()));
        }
        // 该模块隐私字段的注入项：只走环境，不进命令行（值也不进提示词 / 转录 / 日志）。
        for (k, v) in env {
            cmd.env(k, v);
        }
        // 独立进程组：Unix 上超时/停止能杀整棵树；Windows 侧由守门进程的 Job Object 兜住。
        platform::configure_spawn(&mut cmd);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return RunOutcome {
                    ok: false,
                    severity: Severity::Error,
                    output: String::new(),
                    notes: vec![Note::error(codes::RUN_SPAWN_FAILED).arg("error", e)],
                };
            }
        };
        // stdin 独立线程送参：参数再大也不与 stdout 读取互锁。
        let mut stdin = child.stdin.take().expect("stdin 已声明管道");
        let payload = format!("{}\n", stdin_payload);
        let writer = thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(payload.as_bytes());
            let _ = stdin.flush();
        });
        let mut stdout_pipe = child.stdout.take().expect("stdout 已声明管道");
        let mut stderr_pipe = child.stderr.take().expect("stderr 已声明管道");
        let out_reader = thread::spawn(move || read_to_string(&mut stdout_pipe));
        let err_reader = thread::spawn(move || read_to_string(&mut stderr_pipe));

        // 轮询等待至截止；取消旗先看（停止要立刻生效），到点再杀整棵树。
        let deadline = Instant::now() + plan.timeout;
        let mut timed_out = false;
        let mut cancelled = false;
        loop {
            if let Some(flag) = plan.cancel
                && flag.load(std::sync::atomic::Ordering::Relaxed)
            {
                cancelled = true;
                kill_tree(&mut child);
                break;
            }
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        kill_tree(&mut child);
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        let _ = writer.join();
        let out = out_reader.join().unwrap_or_default();
        let err = err_reader.join().unwrap_or_default();
        let code = child.try_wait().ok().flatten().and_then(|s| s.code());
        // 守门进程退出后再读：通道里就是它这次交回的全部事实（写端已随它关闭）。
        let events = channel.events();
        // 用户已裁决「本轮无围栏跑一次」（unfenced_note）：同一件事不再由机制事件说第二遍；
        // 拒绝仍要如实交回——那是矛盾，不是重复。
        let events = if unfenced_note.is_some() {
            events
                .into_iter()
                .filter(|event| {
                    !matches!(
                        event,
                        confine::Event::Degraded {
                            piece: confine::Piece::Fs | confine::Piece::Net,
                            ..
                        }
                    )
                })
                .collect()
        } else {
            events
        };
        let trace = FenceTrace {
            events: &events,
            plan: fence,
        };
        let mut outcome = if plan.shell {
            self.assemble_shell(
                ShellDone {
                    out,
                    err,
                    timed_out,
                    cancelled,
                    code,
                },
                plan.timeout,
                trace,
            )
        } else {
            self.assemble(out, err, timed_out, code, trace)
        };
        // 用户裁决"本轮无围栏跑一次"：这次执行在回执里**如实标为无围栏**（模型与用户都看得到）。
        // 说明文本来自裁决端口（业务文案，见 tests/gaps.yaml 的 P1 缺口）；轻重是机制事实：围栏收窄 = 需留意。
        if let Some(note) = unfenced_note {
            if !outcome.output.is_empty() {
                outcome.output.push('\n');
            }
            outcome.output.push_str(&note);
            outcome.severity = outcome.severity.max(Severity::Warning);
        }
        outcome
    }

    /// 目的：本机 shell 的启动方式：Windows 用 PowerShell（-File 临时脚本），其它平台用 sh（脚本走 stdin）。
    /// 约束：脚本是数据，不拼进命令行；Windows 的临时脚本落在 shell 的 cwd（私有沙箱）里，跑完删掉。
    fn run_shell_impl(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    ) -> RunOutcome {
        platform::run_shell(self, run, policy)
    }

    /// 目的：拼 shell 回执：正文分区 + 退出码 / 超时 / 用户停止 / 围栏失败。
    /// 约束：形状与本机/guest 共用（见 kernel::domain::receipt）；cwd 与耗时由工具层追加；
    ///   这里不截断——超限由送回模型前的唯一预算（units::business::tools::domain::budget）收口。
    fn assemble_shell(
        &self,
        done: ShellDone,
        timeout: Duration,
        trace: FenceTrace<'_>,
    ) -> RunOutcome {
        let ShellDone {
            out,
            err,
            timed_out,
            cancelled,
            code,
        } = done;
        let end = if cancelled {
            crate::kernel::domain::receipt::ShellEnd::Cancelled
        } else if timed_out {
            crate::kernel::domain::receipt::ShellEnd::TimedOut {
                secs: timeout.as_secs(),
            }
        } else {
            crate::kernel::domain::receipt::ShellEnd::Exit(code)
        };
        let receipt = crate::kernel::domain::receipt::shell_receipt(&out, &err, end);
        let mut notes = receipt.notes;
        // 正向声明只在「工具自己以非零码结束」时有意义：超时与用户停止没有工具自己的退出码可解释。
        let failed = !cancelled && !timed_out && matches!(code, Some(code) if code != 0);
        notes.extend(fence_notes(trace, failed));
        if fence_refused_to_run(trace.events, code) {
            notes.push(Note::error(codes::FENCE_FAILED));
        }
        RunOutcome {
            ok: !timed_out && !cancelled && code == Some(0),
            severity: severity_of(&notes),
            output: receipt.payload,
            notes,
        }
    }
}

/// 目的：杀掉整棵进程树——工具进程 fork 出来的子孙一并收掉（不留孤儿）。
pub(crate) fn kill_tree(child: &mut std::process::Child) {
    platform::kill_tree(child);
}

/// 目的：把守门进程交回的事实翻成回执说明——降级与拒绝各自一条（码 + 机器可读参数，人话在边缘渲染）。
/// 约束：只在**真的收到**事件时出说明；收不到事件就一个字都不编（未知就是未知）。
fn fence_notes(trace: FenceTrace<'_>, failed: bool) -> Vec<Note> {
    let events = trace.events;
    let mut notes = Vec::new();
    let mut relay_reason = false;
    for event in events {
        if let confine::Event::Refused { piece, cause } = event {
            notes.push(
                Note::error(codes::FENCE_REFUSED)
                    .arg("piece", piece.id())
                    .arg("cause", cause.id()),
            );
            // 回环中继落不下去是**本机环境**的结论，不是这次调用写错了：补一条机制原因，让用户看得见
            //   为什么拒绝与怎么办（原因与出路都在 locales 的 `enum-reason-*`，代码里不编第二份句子）。
            if *cause == confine::Cause::NoRelay && !relay_reason {
                relay_reason = true;
                notes.push(
                    Note::error(codes::FENCE_MECH_UNAVAILABLE)
                        .arg("reason", confine::local_relay_reason())
                        .arg("detail", ""),
                );
            }
        }
    }
    for event in events {
        if let confine::Event::Degraded { piece, cause } = event {
            let code = match piece {
                confine::Piece::Fs => codes::FENCE_DEGRADED_FS,
                confine::Piece::Net => codes::FENCE_DEGRADED_NET,
                confine::Piece::Tree => codes::FENCE_DEGRADED_TREE,
            };
            notes.push(Note::warning(code).arg("cause", cause.id()));
        }
    }
    // 正向边界声明：只有守门进程说「要求的围栏都装上了」，且工具又确实失败时，才附可达范围。
    // 这里不解释失败原因（围栏里的越界与普通失败仍是同一件事），只把「可达哪里」交成机器可读字段。
    if failed
        && events
            .iter()
            .any(|event| matches!(event, confine::Event::Enforced))
    {
        notes.push(
            Note::info(codes::FENCE_SCOPE)
                .arg("write", write_roots_text(trace.plan))
                .arg("read", read_roots(trace.plan).to_string())
                .arg("net", net_scope(&trace.plan.net)),
        );
    }
    notes
}

/// 目的：可达范围里的可写根——与授权同一份清单（`FencePlan::write_roots`：私有沙箱 + 写授予）。
/// 约束：多条用 `;` 连成一条字符串（说明参数只放数据，形状稳定）；没有可写根时写 `none`，免得文案里空一格。
fn write_roots_text(fence: &FencePlan) -> String {
    let roots = fence.write_roots();
    if roots.is_empty() {
        return "none".to_string();
    }
    roots
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<String>>()
        .join(";")
}

/// 目的：可达范围里的只读根个数——与授权同一份清单（`Grant::access` 为 `Read` 的条数）。
fn read_roots(fence: &FencePlan) -> usize {
    fence
        .grants
        .iter()
        .filter(|grant| grant.access == Access::Read)
        .count()
}

/// 目的：网络档的稳定 id（说明参数只放机器可读值，人话在边缘渲染）。
fn net_scope(net: &NetPolicy) -> &'static str {
    match net {
        NetPolicy::Off => "off",
        NetPolicy::Public => "public",
        NetPolicy::Local { .. } => "local",
    }
}

/// 目的：这才是「守门进程没把命令跑起来」的判据：固定退出码 + 没有 exec 事件 + 没有拒绝事件。
/// 约束：工具自己退出 111 时已经交过 exec，不能再说成"命令未执行"；没有通道（探针直调）时退回只看退出码。
fn fence_refused_to_run(events: &[confine::Event], code: Option<i32>) -> bool {
    if code != Some(confine::FENCE_FAILED) || events.is_empty() {
        return code == Some(confine::FENCE_FAILED);
    }
    !events.iter().any(|event| match event {
        confine::Event::Exec | confine::Event::Refused { .. } => true,
        confine::Event::Degraded { .. } | confine::Event::Enforced => false,
    })
}

fn read_to_string(r: &mut impl std::io::Read) -> String {
    let mut buf = Vec::new();
    let _ = r.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

impl ProcTools {
    /// 把工具进程的原始输出与事实拼成回执：成功与否看退出码；
    /// 超时与「围栏没装上」只产出结构化说明（码 + 参数），文案在边缘按语言渲染；
    /// 输出原样交出，超限由工具预算统一收口。
    fn assemble(
        &self,
        out: String,
        err: String,
        timed_out: bool,
        code: Option<i32>,
        trace: FenceTrace<'_>,
    ) -> RunOutcome {
        let ok = !timed_out && code == Some(0);
        let mut notes = Vec::new();
        if timed_out {
            notes.push(Note::error(codes::RUN_TIMEOUT));
        }
        let failed = !timed_out && matches!(code, Some(code) if code != 0);
        notes.extend(fence_notes(trace, failed));
        // 只有「守门进程没把命令跑起来」才是围栏没进入：它自己退 111 不算（见 fence_refused_to_run）。
        if fence_refused_to_run(trace.events, code) {
            notes.push(Note::error(codes::FENCE_FAILED));
        }
        let severity = if notes.is_empty() {
            if ok { Severity::Info } else { Severity::Error }
        } else {
            severity_of(&notes)
        };
        // 说明的轻重不能把失败说成「只是提示」：围栏范围声明（fence.scope）是 info，
        // 但跟随一次非零退出时整条回执仍然失败，至少是 warning（呈现层再按 ok 上红色）。
        let severity = if ok {
            severity
        } else {
            severity.max(Severity::Warning)
        };
        RunOutcome {
            ok,
            severity,
            output: crate::kernel::domain::receipt::shell_payload(&out, &err),
            notes,
        }
    }
}

/// 目的：跑一个宿主程序到结束（无围栏）——给安装器、镜像构造、压缩这类"调系统工具"的活。
/// 参数：`program` 是要跑的可执行文件；`args` 逐项传参；`env` 只补额外变量（其余继承本进程）；`cwd` 省缺用本进程目录；
///   `timeout` 到点连根杀树；`stdin` 有则接管道送进去，无则接空设备（工具不会读住终端）。
/// 返回：退出码与两路原始字节；超时被杀时 `timed_out` 为真、`code` 可能是 None。
/// 错误：程序拉不起来（缺这个系统工具、没有执行位）时给一句人话。
/// 约束：不做围栏（要读写安装根这类项目内目录）；命令是数据，不拼进 shell；输出保留字节（tar 这类是二进制）。
pub struct Run<'a> {
    pub program: &'a Path,
    pub args: &'a [String],
    pub env: &'a [(String, String)],
    pub cwd: Option<&'a Path>,
    pub timeout: Duration,
    pub stdin: Option<&'a [u8]>,
    /// 目的：并发准入的 owner 标签（后台车道；同一 owner 超预算时拒绝并点名）。
    pub owner: &'a str,
}

/// 目的：一次宿主程序执行的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
}

impl Done {
    /// 目的：成功 = 没超时且退出码为 0。
    pub fn ok(&self) -> bool {
        !self.timed_out && self.code == Some(0)
    }

    /// 目的：stdout 按文本读（给 JSON / 人话输出的工具；二进制场景直接用 `stdout`）。
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// 目的：stderr 按文本读（失败文案里那一行原因通常在这里）。
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// 目的：把宿主程序跑到底并收齐输出（见 `Run` 的参数与约束）。
pub fn run_to_end(run: &Run<'_>) -> Result<Done, String> {
    run_to_end_with(admit::global(), run)
}

/// 目的：当前宿主实际会用的 shell 与版本——提示词环境块用它说事实，不再用“可能是 5.1”。
/// 约束：只读探针；无沙箱档允许 Store 的 pwsh 7 别名，围栏档从候选里取第一个真身，只有别名时回退 5.1。
pub(crate) fn host_shell_description(unfenced: bool) -> String {
    solomni_shell::host_shell_description(unfenced)
}

/// 目的：`run_to_end` 的实现体；准入实例可注入，测试据此验证排队与拒绝而不动全局配额。
fn run_to_end_with(admission: &admit::Admission, run: &Run<'_>) -> Result<Done, String> {
    let wait = admit::Wait::new(admit::WAIT_BUDGET);
    let _permit = admission
        .acquire_process(admit::Lane::Background, run.owner, &wait)
        .map_err(|e| e.to_string())?;
    let mut cmd = Command::new(run.program);
    cmd.args(run.args);
    for (k, v) in run.env {
        cmd.env(k, v);
    }
    if let Some(cwd) = run.cwd {
        cmd.current_dir(cwd);
    }
    cmd.stdin(if run.stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    platform::configure_spawn(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("跑不了 {}：{}", run.program.display(), e))?;
    let payload = run.stdin.map(|b| b.to_vec());
    let writer = match (payload, child.stdin.take()) {
        (Some(bytes), Some(mut pipe)) => Some(thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(&bytes);
            let _ = pipe.flush();
        })),
        _ => None,
    };
    let mut stdout_pipe = child.stdout.take().expect("stdout 已声明管道");
    let mut stderr_pipe = child.stderr.take().expect("stderr 已声明管道");
    let out_reader = thread::spawn(move || read_bytes(&mut stdout_pipe));
    let err_reader = thread::spawn(move || read_bytes(&mut stderr_pipe));
    let deadline = Instant::now() + run.timeout;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    kill_tree(&mut child);
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
    if let Some(w) = writer {
        let _ = w.join();
    }
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    let code = child.try_wait().ok().flatten().and_then(|s| s.code());
    Ok(Done {
        code,
        stdout,
        stderr,
        timed_out,
    })
}

fn read_bytes(r: &mut impl std::io::Read) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = r.read_to_end(&mut buf);
    buf
}
#[cfg(test)]
mod tests;
