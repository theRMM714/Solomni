//! 目的：进程 runner 替身——记录命令与参数，按脚本回输出或失败。
//! 管：静默、记录、环境记录、shell、并发与提问型 runner。
//! 不管：通道（`chat.rs`）、执行入口（`exec.rs`）。
//! 联动：`crates/kernel/src/kernel/ports.rs` 的 `ProcessRunner`。

use super::*;

/// 目的：守护 runner：任何调用即失败（守护不该用工具的路径）。
pub(crate) struct SilentRunner;

impl ProcessRunner for SilentRunner {
    fn run(
        &self,
        _fence: &crate::kernel::api::fence::FencePlan,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
        _command: &str,
        _args: &str,
        _env: &[(String, String)],
        _path: Option<&std::ffi::OsStr>,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
        _gate: Option<&dyn crate::kernel::ports::FenceGate>,
    ) -> RunOutcome {
        panic!("不应调用工具");
    }

    fn run_shell(
        &self,
        _run: &crate::kernel::ports::ShellRun<'_>,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
    ) -> RunOutcome {
        panic!("不应调用 shell");
    }
}

/// 目的：记录型 runner：记录 (root, command, args)，回放固定输出。
pub(crate) struct RecordingRunner {
    pub(crate) calls: Mutex<Vec<(PathBuf, String, String)>>,
    pub(crate) out: String,
    pub(crate) ok: bool,
}

impl RecordingRunner {
    pub(crate) fn new(out: &str, ok: bool) -> RecordingRunner {
        RecordingRunner {
            calls: Mutex::new(Vec::new()),
            out: out.to_string(),
            ok,
        }
    }
}

/// 目的：记下每次调用注入项的 runner（断言隐私字段只经环境变量进工具进程）。
pub(crate) struct EnvRecordingRunner {
    pub(crate) envs: Mutex<Vec<Vec<(String, String)>>>,
    pub(crate) paths: Mutex<Vec<Option<std::ffi::OsString>>>,
}

impl EnvRecordingRunner {
    pub(crate) fn new() -> EnvRecordingRunner {
        EnvRecordingRunner {
            envs: Mutex::new(Vec::new()),
            paths: Mutex::new(Vec::new()),
        }
    }
}

impl ProcessRunner for EnvRecordingRunner {
    fn run(
        &self,
        _fence: &crate::kernel::api::fence::FencePlan,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
        _command: &str,
        args_json: &str,
        env: &[(String, String)],
        path: Option<&std::ffi::OsStr>,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
        _gate: Option<&dyn crate::kernel::ports::FenceGate>,
    ) -> RunOutcome {
        self.envs.lock().expect("锁").push(env.to_vec());
        self.paths
            .lock()
            .expect("锁")
            .push(path.map(|p| p.to_os_string()));
        RunOutcome::new(true, format!("跑完了 {}", args_json))
    }

    fn run_shell(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
    ) -> RunOutcome {
        self.paths
            .lock()
            .expect("锁")
            .push(run.path.map(|p| p.to_os_string()));
        RunOutcome::new(true, format!("shell {}", run.script))
    }
}

impl ProcessRunner for RecordingRunner {
    fn run(
        &self,
        fence: &crate::kernel::api::fence::FencePlan,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
        command: &str,
        args_json: &str,
        _env: &[(String, String)],
        _path: Option<&std::ffi::OsStr>,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
        _gate: Option<&dyn crate::kernel::ports::FenceGate>,
    ) -> RunOutcome {
        // 记下工具进程的工作目录（= 该模块的根）与命令、参数。
        self.calls.lock().expect("锁").push((
            fence.cwd.clone(),
            command.to_string(),
            args_json.to_string(),
        ));
        RunOutcome::new(self.ok, self.out.clone())
    }

    fn run_shell(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
    ) -> RunOutcome {
        // shell 也记进同一份 calls：cwd / "shell" / 脚本。
        self.calls.lock().expect("锁").push((
            run.fence.cwd.clone(),
            "shell".to_string(),
            run.script.to_string(),
        ));
        RunOutcome::new(self.ok, self.out.clone())
    }
}

/// 目的：并发记录型 runner：记录**同时在跑**的调用数峰值（模块工具是否真的并发，只有它能作证）。
pub(crate) struct ParallelRunner {
    pub(crate) active: AtomicUsize,
    pub(crate) peak: AtomicUsize,
    pub(crate) delay_ms: u64,
}

impl ParallelRunner {
    pub(crate) fn new(delay_ms: u64) -> ParallelRunner {
        ParallelRunner {
            active: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            delay_ms,
        }
    }

    /// 目的：同时在跑的峰值（串行恒为 1）。
    pub(crate) fn peak_concurrent(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

impl ProcessRunner for ParallelRunner {
    fn run(
        &self,
        _fence: &crate::kernel::api::fence::FencePlan,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
        command: &str,
        args_json: &str,
        _env: &[(String, String)],
        _path: Option<&std::ffi::OsStr>,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
        _gate: Option<&dyn crate::kernel::ports::FenceGate>,
    ) -> RunOutcome {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        if self.delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(self.delay_ms));
        }
        self.active.fetch_sub(1, Ordering::SeqCst);
        RunOutcome::new(true, format!("{} 跑完了 {}", command, args_json))
    }

    fn run_shell(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        _policy: &crate::kernel::api::fence::FenceRunPolicy,
    ) -> RunOutcome {
        RunOutcome::new(true, format!("shell 跑完了 {}", run.script))
    }
}
