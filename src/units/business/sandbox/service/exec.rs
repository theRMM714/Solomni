//! 目的：执行服务——持有宿主进程执行、围栏释放与裁决端口，按调用跑模块工具与一次性 shell。
//! 管：`ExecutorService`（`ProcessRunner` / `FenceHost` / `FenceGate` 的唯一持有者、模块租约）与 `Executor` 的实现。
//! 不管：围栏怎么派生（`domain::fence`）、策略怎么写（`domain::host_exec` / `vm`）、工具声明与参数校验（各资源）。
//! 联动：组合根构造并作为 `Executor` 注入；`agentloop` 的宿主执行面、`runtime`、`lifecycle` 经本单元 `api` 取。

use crate::kernel::api::types::ToolOutcome;
use crate::kernel::ports::{FenceGate, FenceHost, ProcessRunner};
use crate::units::business::sandbox::api::Executor;
use crate::units::business::sandbox::service::fence::ToolFenceGate;
use crate::units::pure::exec_model::api::{Continuation, ResultBudget, cap_result_with};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

/// 目的：执行服务的状态与端口持有者。
pub struct ExecutorService {
    runner: Arc<dyn ProcessRunner>,
    fence: Arc<dyn FenceHost + Send + Sync>,
    gate: Arc<dyn FenceGate>,
    module_leases: Mutex<BTreeMap<String, Arc<RwLock<()>>>>,
}

impl ExecutorService {
    /// 目的：组合根专用构造——端口由组合根注入，裁决口使用产品围栏裁决。
    pub fn new(
        runner: Arc<dyn ProcessRunner>,
        fence: Arc<dyn FenceHost + Send + Sync>,
    ) -> ExecutorService {
        ExecutorService {
            runner,
            fence,
            gate: Arc::new(ToolFenceGate),
            module_leases: Mutex::new(BTreeMap::new()),
        }
    }

    /// 目的：取（或建）某个模块的进程租约；租约只在同一模块内生效。
    fn module_lease(&self, module: &str) -> Arc<RwLock<()>> {
        let mut leases = self.module_leases.lock().unwrap_or_else(|e| e.into_inner());
        leases
            .entry(module.to_string())
            .or_insert_with(|| Arc::new(RwLock::new(())))
            .clone()
    }
}

/// 目的：宿主执行端口的回执转成工具面回执。
fn host_outcome(out: crate::kernel::api::run::RunOutcome) -> ToolOutcome {
    ToolOutcome::from(out)
}

/// 目的：所有工具回执送回模型前都过同一个预算（head+tail + 按工具给的续读提示）。
fn within_budget(mut out: ToolOutcome, hint: Continuation, budget: ResultBudget) -> ToolOutcome {
    cap_result_with(&mut out, hint, budget);
    out
}

impl Executor for ExecutorService {
    fn run_module(
        &self,
        module: &str,
        fence: &crate::kernel::api::fence::FencePlan,
        policy: &crate::kernel::api::fence::FenceRunPolicy,
        command: &str,
        args_json: &str,
        env: &[(String, String)],
        path: Option<&std::ffi::OsStr>,
        parallel: bool,
        ask: Option<&dyn crate::kernel::ports::AskUser>,
        budget: ResultBudget,
    ) -> ToolOutcome {
        let lease = self.module_lease(module);
        if parallel {
            let _shared = lease.read().unwrap_or_else(|e| e.into_inner());
            within_budget(
                host_outcome(self.runner.run(
                    fence,
                    policy,
                    command,
                    args_json,
                    env,
                    path,
                    ask,
                    Some(self.gate.as_ref()),
                )),
                Continuation::Command,
                budget,
            )
        } else {
            let _exclusive = lease.write().unwrap_or_else(|e| e.into_inner());
            within_budget(
                host_outcome(self.runner.run(
                    fence,
                    policy,
                    command,
                    args_json,
                    env,
                    path,
                    ask,
                    Some(self.gate.as_ref()),
                )),
                Continuation::Command,
                budget,
            )
        }
    }

    fn run_shell(
        &self,
        run: &crate::kernel::ports::ShellRun<'_>,
        policy: &crate::kernel::api::fence::FenceRunPolicy,
        budget: ResultBudget,
    ) -> ToolOutcome {
        let run = crate::kernel::ports::ShellRun {
            fence: run.fence,
            script: run.script,
            timeout: run.timeout,
            cancel: run.cancel,
            path: run.path,
            ask: run.ask,
            gate: Some(self.gate.as_ref()),
        };
        within_budget(
            host_outcome(self.runner.run_shell(&run, policy)),
            Continuation::Command,
            budget,
        )
    }

    fn release_call(&self, spec: &crate::kernel::api::fence::FencePlan) -> Result<(), String> {
        self.fence.release_call(spec)
    }

    fn release_by_lease(&self, lease: &str) -> Result<(), String> {
        self.fence.release_by_lease(lease)
    }
}
