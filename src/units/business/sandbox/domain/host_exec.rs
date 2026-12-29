//! 目的：本机执行环境——不套客机，直接在这一侧跑（策略登记项与执行句柄都在这里）。
//! 管：`HostPolicy`（登记项、参数校验、事实、开句柄）、`HostSandbox`（按端口跑 shell 与模块工具）。
//! 不管：本机侧怎么隔离（内核围栏）；客机怎么跑（`vm`）。
//! 联动：组合根把 `host_policy` 登记进注册表；`agentloop` 只经 `sandbox::api::Sandbox` 调它。

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::kernel::api::fence::FenceMode;
use crate::kernel::api::types::ToolOutcome;
use crate::kernel::ports::ShellRun;
use crate::units::business::sandbox::api::{
    AccessPlan, ExecKind, ExecOutcome, ExecRequest, HOST_POLICY, NONE_POLICY, OpenRequest,
    PolicyCapability, PolicyDecl, Sandbox, SandboxDecl, SandboxFacts, SandboxPolicy,
};
use crate::units::business::sandbox::domain::exec::Executor;

/// 目的：直接造一个本机执行面（不经策略表）：给只建工具面、不建会话的装配与测试用。
#[cfg(test)]
pub fn host_sandbox(tools: Arc<dyn Executor + Send + Sync>) -> Arc<dyn Sandbox> {
    Arc::new(HostSandbox {
        tools,
        runtime_path: None,
    })
}

/// 目的：本机围栏策略的实例（注册表里的一项，不是缺省项）。
/// 参数：`mode` = 本机四种围栏机制的能力事实，决定这一项可不可选（不可用时界面禁选并说明）。
pub fn host_policy(
    tools: Arc<dyn Executor + Send + Sync>,
    mode: Arc<FenceMode>,
) -> Arc<dyn SandboxPolicy> {
    Arc::new(HostPolicy {
        tools,
        unfenced: false,
        mode,
    })
}

/// 目的：无沙箱策略——同一侧直接跑，但不装任何 OS 围栏；它是显式选择，不是降级。
pub fn none_policy(tools: Arc<dyn Executor + Send + Sync>) -> Arc<dyn SandboxPolicy> {
    Arc::new(HostPolicy {
        tools,
        unfenced: true,
        mode: Arc::new(FenceMode::permissive()),
    })
}

/// 目的：「本机围栏」策略声明的能力清单——`HostPolicy::decl` 与机器可读入口 `--print-host-capabilities` 共用这一份。
/// 约束：`net_local_ports` 是按**本机**判的能力（Linux 要看这台机器建不建得出网络命名空间），不是按平台写死的常量；
///   落不下去时守门进程按 `no-relay` 拒绝执行（同一处判据：`kernel::api::fence::local_relay_available`）。
pub fn host_capabilities() -> Vec<PolicyCapability> {
    let mut capabilities = vec![
        PolicyCapability::Fenced,
        PolicyCapability::FsScope,
        PolicyCapability::FsDeny,
        PolicyCapability::NetOff,
        PolicyCapability::NetPublic,
        PolicyCapability::ProcessTree,
        PolicyCapability::EnvWhitelist,
    ];
    if crate::kernel::api::fence::local_relay_available() {
        capabilities.push(PolicyCapability::NetLocalPorts);
    }
    if crate::kernel::api::platform::IS_WINDOWS {
        // 容器围栏靠给目标目录写访问控制项成立：只授本产品拥有的目录，外部目录不能当共享区。
        capabilities.push(PolicyCapability::TargetAcls);
    }
    capabilities
}

/// 目的：本机执行环境策略（没有客机，也没有参数）；`unfenced` 区分「本机围栏」与「无沙箱」。
pub struct HostPolicy {
    tools: Arc<dyn Executor + Send + Sync>,
    unfenced: bool,
    /// 目的：本机围栏机制的能力事实（无沙箱档不用）。
    mode: Arc<FenceMode>,
}

impl SandboxPolicy for HostPolicy {
    fn decl(&self) -> PolicyDecl {
        if self.unfenced {
            return PolicyDecl {
                id: NONE_POLICY.to_string(),
                name: "无沙箱".to_string(),
                hint: "直接在本机跑，不装文件、网络与进程围栏".to_string(),
                desc: "不套任何沙箱：工具与常驻服务直接以本进程的权限运行，能读写本机任意文件、访问网络。\n选择后本会话不能用版本控制工作台（版本控制依赖沙箱隔离）。只在你信任这次任务时使用。"
                    .to_string(),
                capabilities: Vec::new(),
                params: None,
                choices: BTreeMap::new(),
            };
        }
        let capabilities = host_capabilities();
        PolicyDecl {
            id: HOST_POLICY.to_string(),
            name: "本机围栏".to_string(),
            hint: "在本机跑，按会话档位收窄文件、网络与进程".to_string(),
            desc: "在本机直接跑，但用操作系统的围栏机制限制可达范围：文件只开放工作区与只读根，网络按会话的联网档位，进程树随会话结束回收。"
                .to_string(),
            capabilities,
            params: None,
            choices: BTreeMap::new(),
        }
    }

    fn check(&self, decl: &SandboxDecl) -> Vec<String> {
        let mut out = Vec::new();
        let label = if self.unfenced {
            "无沙箱"
        } else {
            "本机围栏"
        };
        if !no_params(&decl.params) {
            out.push(format!("{}没有参数：params 留空", label));
        }
        if !decl.pins.is_empty() {
            out.push(format!("{}没有定项：pins 留空", label));
        }
        if self.unfenced && !decl.acknowledge {
            out.push("无沙箱需要显式确认风险（acknowledge: true）".to_string());
        }
        out
    }

    /// 目的：本机围栏档的可用性——四类机制里没有可用的就如实列成不满足项（界面禁选、创建拒绝）。
    /// 约束：无沙箱档恒可用（没有机制可缺）；不用「降级」冒充可用。
    fn machine(&self) -> crate::units::business::sandbox::api::Machine {
        let decl = self.decl();
        if self.unfenced {
            return crate::units::business::sandbox::api::Machine {
                policy: decl.id,
                name: decl.name,
                requirements: Vec::new(),
            };
        }
        use crate::units::business::sandbox::api::Requirement;
        use crate::units::pure::exec_model::api::Fix;
        let fix = || {
            Fix::host_setting(
                "在设置里打开机器授权（或 data/.home/settings.yaml 写 sandbox.machine.windows.write_acl: true），保存后立即生效。",
            )
        };
        let filesystem_ok = self.mode.filesystem_available();
        let network_ok = self.mode.network_available();
        let mut requirements = Vec::new();
        let mut add = |ok: bool, id: &str, label: &str, detail: &str| {
            requirements.push(if ok {
                Requirement::met(id, label, detail)
            } else {
                Requirement::unmet(id, label, detail, fix())
            });
        };
        add(
            filesystem_ok,
            "fs",
            "文件系统围栏",
            if filesystem_ok {
                "本机的文件系统围栏可用"
            } else {
                "本机没有可用的文件系统围栏机制，或 Windows 容器授权未开启"
            },
        );
        add(
            network_ok,
            "net",
            "网络围栏",
            if network_ok {
                "本机的网络围栏可用"
            } else {
                "本机没有可用的网络围栏机制，或 Windows 容器授权未开启"
            },
        );
        add(
            self.mode.tree_ok,
            "tree",
            "进程树围栏",
            if self.mode.tree_ok {
                "本机能在会话结束时回收进程树"
            } else {
                "本机没有可用的进程树回收机制"
            },
        );
        add(
            self.mode.env_ok,
            "env",
            "环境白名单",
            if self.mode.env_ok {
                "本机能只注入白名单环境变量"
            } else {
                "本机没有可用的环境变量过滤机制"
            },
        );
        crate::units::business::sandbox::api::Machine {
            policy: decl.id,
            name: decl.name,
            requirements,
        }
    }

    fn facts(&self, _decl: &SandboxDecl) -> Result<SandboxFacts, String> {
        Ok(if self.unfenced {
            SandboxFacts::none()
        } else {
            SandboxFacts::host()
        })
    }

    fn access(
        &self,
        _decl: &SandboxDecl,
        _facts: &SandboxFacts,
        permission: &crate::units::pure::permission::api::PermissionSet,
    ) -> Result<AccessPlan, String> {
        Ok(if self.unfenced {
            AccessPlan::none()
        } else {
            AccessPlan::host(permission.allows_network())
        })
    }

    fn open(&self, req: &OpenRequest<'_>) -> Result<Arc<dyn Sandbox>, String> {
        Ok(Arc::new(HostSandbox {
            tools: Arc::clone(&self.tools),
            runtime_path: req.runtime_path.map(Path::to_path_buf),
        }))
    }
}

/// 目的：判断 params 是否等于「没有参数」——null 与空对象同义（向导与会话配置发的是空对象）。
fn no_params(params: &serde_json::Value) -> bool {
    match params {
        serde_json::Value::Null => true,
        serde_json::Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// 目的：本次访问计划对应的执行围栏要求（`unfenced` 时不做任何 OS 围栏）。
fn fence_policy(access: &AccessPlan) -> crate::kernel::api::fence::FenceRunPolicy {
    crate::kernel::api::fence::FenceRunPolicy {
        require_fs: access.requirements.filesystem,
        require_net: access.requirements.network,
        require_tree: access.requirements.process_tree,
        require_env: access.requirements.env_whitelist,
        allow_degraded: access.allow_degraded,
        unfenced: access.unfenced,
    }
}

/// 目的：本机侧的执行句柄——shell 走内核的进程端口，模块工具走工具单元的执行面。
pub struct HostSandbox {
    tools: Arc<dyn Executor + Send + Sync>,
    runtime_path: Option<PathBuf>,
}

impl HostSandbox {
    fn runtime(&self) -> Option<&OsStr> {
        self.runtime_path.as_deref().map(Path::as_os_str)
    }
}

/// 目的：构造 filetools helper 的启动命令：当前可执行文件的**绝对路径**按平台 shell 语法转义，id 只接受安全的 ASCII 标识符。
/// 约束：`current_exe` 在 Windows 上可能是相对路径；命令会换到围栏 cwd 再起，必须先把 exe 定成绝对路径。JSON 参数只走 stdin。
fn filetools_child_command(id: &str) -> Result<(PathBuf, String), String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(format!("filetools 工具 id 非法：{id}"));
    }
    let exe = crate::kernel::api::env::current_exe()
        .map_err(|e| format!("取当前可执行文件失败，filetools 不能启动受围 helper：{e}"))?;
    let exe = std::path::absolute(&exe).map_err(|e| {
        format!("把当前可执行文件转成绝对路径失败，filetools 不能启动受围 helper：{e}")
    })?;
    let path = exe.to_string_lossy();
    let command = if crate::kernel::api::platform::IS_WINDOWS {
        format!("\"{}\" --filetools-tool-stdin {}", path, id)
    } else {
        let path = format!("'{}'", path.replace('\'', "'\\''"));
        format!("{} --filetools-tool-stdin {}", path, id)
    };
    Ok((exe, command))
}

impl Sandbox for HostSandbox {
    fn run(&self, req: &ExecRequest<'_>) -> ExecOutcome {
        let policy = fence_policy(req.access);
        let outcome: ToolOutcome = match &req.kind {
            ExecKind::Shell { script, .. } => self.tools.run_shell(
                &ShellRun {
                    fence: &req.fence,
                    script,
                    timeout: req.timeout,
                    cancel: req.cancel,
                    path: self.runtime(),
                    ask: req.ask,
                    gate: None,
                },
                &policy,
                req.budget,
            ),
            ExecKind::FileTools { id, args_json } => {
                let outcome = match filetools_child_command(id) {
                    Ok((exe, command)) => {
                        let mut fence = req.fence.clone();
                        // 只为本机可执行文件本身补一条可信只读授予；不让 helper 看到安装目录的其余文件。
                        fence
                            .grants
                            .push(crate::kernel::api::fence::Grant::trusted_read(exe));
                        fence.normalize();
                        self.tools.run_module(
                            "filetools",
                            &fence,
                            &policy,
                            &command,
                            args_json,
                            &[],
                            self.runtime(),
                            false,
                            req.ask,
                            req.budget,
                        )
                    }
                    Err(why) => ToolOutcome::new(false, why),
                };
                return ExecOutcome {
                    outcome,
                    fence_prep: crate::kernel::api::process::take_fence_prep().map(|t| t.total),
                };
            }
            ExecKind::Module {
                module,
                command,
                args_json,
                env,
                parallel,
            } => self.tools.run_module(
                module,
                &req.fence,
                &policy,
                command,
                args_json,
                env,
                self.runtime(),
                *parallel,
                req.ask,
                req.budget,
            ),
        };
        let prep = crate::kernel::api::process::take_fence_prep().map(|t| t.total);
        ExecOutcome {
            outcome,
            fence_prep: prep,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::api::fence::{FencePlan, NetPolicy};
    use crate::units::business::sandbox::api::ExecKind;
    use crate::units::pure::exec_model::api::ResultBudget;

    #[derive(Clone)]
    struct Seen {
        module: String,
        command: String,
        args_json: String,
        granted: Vec<PathBuf>,
    }

    struct Recorder {
        seen: Arc<std::sync::Mutex<Option<Seen>>>,
    }

    impl Executor for Recorder {
        fn run_module(
            &self,
            module: &str,
            _fence: &FencePlan,
            _policy: &crate::kernel::api::fence::FenceRunPolicy,
            command: &str,
            args_json: &str,
            _env: &[(String, String)],
            _path: Option<&std::ffi::OsStr>,
            _parallel: bool,
            _ask: Option<&dyn crate::kernel::ports::AskUser>,
            _budget: ResultBudget,
        ) -> ToolOutcome {
            *self.seen.lock().unwrap() = Some(Seen {
                module: module.to_string(),
                command: command.to_string(),
                args_json: args_json.to_string(),
                granted: _fence.grants.iter().map(|g| g.path.clone()).collect(),
            });
            ToolOutcome::new(true, "ok".to_string())
        }

        fn run_shell(
            &self,
            _run: &crate::kernel::ports::ShellRun<'_>,
            _policy: &crate::kernel::api::fence::FenceRunPolicy,
            _budget: ResultBudget,
        ) -> ToolOutcome {
            ToolOutcome::new(false, "shell not expected".to_string())
        }

        fn release_call(&self, _spec: &FencePlan) -> Result<(), String> {
            Ok(())
        }

        fn release_by_lease(&self, _lease: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn filetools_node_uses_the_fenced_module_transport() {
        let seen = Arc::new(std::sync::Mutex::new(None));
        let sb = host_sandbox(Arc::new(Recorder {
            seen: Arc::clone(&seen),
        }));
        let access = AccessPlan::host(false);
        let fence = FencePlan {
            tag: "agent".to_string(),
            lease: "session".to_string(),
            home: PathBuf::from("root").join("home"),
            cwd: PathBuf::from("root").join("work"),
            grants: Vec::new(),
            net: NetPolicy::Off,
        };
        let args = r#"{"path":"a.txt"}"#;
        let cwd = fence.cwd.clone();
        let req = ExecRequest {
            kind: ExecKind::FileTools {
                id: "filetools_read",
                args_json: args,
            },
            cwd: &cwd,
            access: &access,
            fence,
            timeout: std::time::Duration::from_secs(5),
            ask: None,
            cancel: None,
            budget: ResultBudget::full(),
        };
        let got = sb.run(&req);
        assert!(got.outcome.ok);
        let s = seen
            .lock()
            .unwrap()
            .clone()
            .expect("helper transport was used");
        assert_eq!(s.module, "filetools");
        assert_eq!(s.args_json, args);
        assert!(s.command.contains("--filetools-tool-stdin filetools_read"));
        let exe = std::path::absolute(crate::kernel::api::env::current_exe().unwrap()).unwrap();
        assert!(s.granted.contains(&exe));
        assert!(exe.is_absolute());
    }
}
