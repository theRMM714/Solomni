//! 目的：机器比对路由目录、处理器、文档、前端调用与演示脚本，并逐路由验行为。
//! 管：FakeFaces 直调 web::route 的成功/错误/空/边界、目录↔处理器↔文档↔前端↔演示脚本一致性、按席切分可替换。
//! 不管：真实传输（L4 端到端）。
//! 联动：web::route、路由目录、docs/、演示脚本、FakeFaces。

use crate::presentation::faces::Faces;

use crate::units::business::runtime::api::{
    Caller, CommandCall, CommandOps, CommandResult, CommandView, RuntimeOps,
};
use crate::units::business::session_model::api::{
    DamagedHistoryView, HistorySnapshot, HistoryView, ServiceSpec, SessionMeta, SessionRecord,
};
use crate::units::business::session_ops::api::{
    ConfigAgent, FilesAgentView, FilesRootsView, FilesView, RuntimeReport, SandboxChoices,
    SessionConfig, SessionEdit, SessionOpened, SessionOps, SessionSpec, SessionView, WorkspaceView,
};
use crate::units::business::transcript::api::DecisionQueue;
use crate::units::business::turn::turn::api::{Advance, Output};
use crate::units::business::turn::turn::api::{Events, TurnOps};
use crate::units::business::turn_state::api::HistoryOps;

use crate::presentation::web::routes::{self, ROUTES};
use crate::presentation::web::{self, FenceInfo};
use crate::tests::builders::versioned_workspace;
use crate::tests::doubles::{module_of, secret_config, with_config};
use crate::units::business::catalog::modules::api::{ModulesOps, Roster};
use crate::units::business::catalog::registry::api::AppSettings;
use crate::units::business::catalog::registry::api::RegistryOps;
use crate::units::business::sandbox::api::SandboxDecl;
use crate::units::pure::registry_model::api::ModelView;
use crate::units::pure::registry_model::api::ProviderView;
use crate::units::pure::registry_model::api::{AgentToolView, AgentView};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod domain_state;
mod fake_secrets;
mod session_state;

// ---------- 假入站面 ----------
/// 假入站面：不碰核心、不起线程。`fail` 一注入，所有能力一律失败（用来验错误路径）。
#[derive(Default)]
struct FakeFaces {
    fail: Option<String>,
    running: AtomicBool,
    /// 目的：测试外部会话目录新增：下一次快照多一条记录并推进目录版本。
    added_history: AtomicBool,
    /// 目的：状态端点每请求应只取一次常驻定义视图 / vault 状态视图。
    residents_state_calls: std::sync::atomic::AtomicUsize,
    vault_state_calls: std::sync::atomic::AtomicUsize,
}

impl FakeFaces {
    fn new(fail: Option<&str>) -> FakeFaces {
        FakeFaces {
            fail: fail.map(|s| s.to_string()),
            running: AtomicBool::new(false),
            added_history: AtomicBool::new(false),
            residents_state_calls: std::sync::atomic::AtomicUsize::new(0),
            vault_state_calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn guard(&self) -> Result<(), String> {
        match &self.fail {
            Some(m) => Err(m.clone()),
            None => Ok(()),
        }
    }
}

impl crate::units::business::residents::api::ResidentOps for FakeFaces {
    fn residents_state_with_vault(
        &self,
        _vault: &crate::units::business::catalog::secrets::api::VaultStateView,
    ) -> Result<crate::units::business::residents::api::ResidentsStateView, String> {
        self.residents_state_calls.fetch_add(1, Ordering::SeqCst);
        self.residents_state()
    }

    fn services(&self) -> Result<Vec<crate::units::business::residents::api::ServiceView>, String> {
        self.guard()?;
        Ok(Vec::new())
    }
    fn start(
        &self,
        _m: &str,
        _n: &str,
        _l: &str,
    ) -> Result<Vec<crate::units::business::residents::api::Operation>, String> {
        self.guard()?;
        Ok(Vec::new())
    }
    fn stop(&self, _m: &str, _n: &str) -> Result<(), String> {
        self.guard()
    }
    fn call(
        &self,
        _m: &str,
        _n: &str,
        _op: &str,
        _a: &serde_json::Value,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
    ) -> Result<crate::units::business::residents::api::Receipt, String> {
        self.guard()?;
        Ok(crate::units::business::residents::api::Receipt {
            ok: true,
            output: String::new(),
        })
    }
    fn reap(&self, _l: &str) -> Result<(), String> {
        self.guard()
    }
    fn service_detail(
        &self,
        module: &str,
        name: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        self.guard()?;
        Ok(crate::units::business::residents::api::ServiceDetail {
            module: module.to_string(),
            name: name.to_string(),
            adapter: "fake".to_string(),
            state: crate::units::business::residents::api::ServiceState::Stopped,
            reason: String::new(),
            approval: crate::units::business::residents::api::ApprovalState::Unconfirmed,
            refresh_problem: None,
            approved: Vec::new(),
            discovered: Vec::new(),
            declared: Vec::new(),
            changes: Vec::new(),
            candidate_digest: None,
            rejected: Vec::new(),
        })
    }
    fn approve_operations(
        &self,
        _expected: u64,
        module: &str,
        name: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        self.service_detail(module, name)
    }
    fn connections(
        &self,
    ) -> Result<Vec<crate::units::business::residents::api::ConnectionView>, String> {
        self.guard()?;
        Ok(vec![
            crate::units::business::residents::api::ConnectionView {
                id: "pending-one".to_string(),
                definition_changed: false,
                transport: "http".to_string(),
                target: "https://mcp.example/rpc".to_string(),
                enabled: true,
                key_configured: true,
                auth: "bearer".to_string(),
                header: String::new(),
                timeout_secs: 60,
                state: crate::units::business::residents::api::ServiceState::Ready,
                reason: String::new(),
                operations: Vec::new(),
                approval: crate::units::business::residents::api::ApprovalState::Pending,
                refresh_problem: None,
            },
        ])
    }

    fn connection_detail(
        &self,
        id: &str,
    ) -> Result<crate::units::business::residents::api::ConnectionDetail, String> {
        self.guard()?;
        Ok(crate::units::business::residents::api::ConnectionDetail {
            id: id.to_string(),
            definition_changed: false,
            transport: "http".to_string(),
            target: "https://mcp.example/rpc".to_string(),
            enabled: true,
            key_configured: false,
            auth: "none".to_string(),
            header: String::new(),
            timeout_secs: 60,
            state: crate::units::business::residents::api::ServiceState::Stopped,
            reason: String::new(),
            approval: crate::units::business::residents::api::ApprovalState::Unconfirmed,
            refresh_problem: None,
            approved: Vec::new(),
            discovered: Vec::new(),
            changes: Vec::new(),
            candidate_digest: None,
            rejected: Vec::new(),
        })
    }
    fn keep_old_operations(
        &self,
        _expected: u64,
        module: &str,
        name: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        self.service_detail(module, name)
    }
    fn forget_module(&self, _expected: u64, _m: &str) -> Result<(), String> {
        self.guard()
    }
}

impl crate::units::business::runtime::api::RuntimePackageOps for FakeFaces {
    fn runtime_package_list(&self) -> Result<serde_json::Value, String> {
        self.guard()?;
        Ok(json!({ "dir": "data/runtimes", "packages": [], "rejected": [] }))
    }
    fn runtime_install(
        &self,
        _source: &str,
        _sha256: Option<&str>,
        _yes: bool,
    ) -> Result<serde_json::Value, String> {
        self.guard()?;
        Ok(
            json!({ "status": "preview", "id": "python", "version": "1", "kind": "prefix",
            "prefix": "opt/rt/python", "bytes": 0, "files": 0, "sha256": "", "sourceSha256": null,
            "alreadyInstalled": false, "problems": [], "warnings": [], "declarers": [] }),
        )
    }
    fn runtime_remove(
        &self,
        _id: &str,
        _version: &str,
        _yes: bool,
    ) -> Result<serde_json::Value, String> {
        self.guard()?;
        Ok(
            json!({ "status": "preview", "id": "python", "version": "1", "bytes": 0, "files": 0,
            "blockers": [], "removable": true, "warnings": [] }),
        )
    }
}

/// 假补齐面：状态随 `fail` 走；起作业立刻成功（不真下载）。
struct FakeProvision {
    fail: Option<String>,
}

impl FakeProvision {
    fn new(fail: Option<&str>) -> FakeProvision {
        FakeProvision {
            fail: fail.map(|s| s.to_string()),
        }
    }

    fn guard(&self) -> Result<(), String> {
        match &self.fail {
            Some(m) => Err(m.clone()),
            None => Ok(()),
        }
    }
}

/// 目的：假存储面——报告 / 回收 / 清理都随 fail 走；不碰真实文件。
struct FakeStorage {
    fail: Option<String>,
}

impl FakeStorage {
    fn new(fail: Option<&str>) -> FakeStorage {
        FakeStorage {
            fail: fail.map(|s| s.to_string()),
        }
    }

    fn guard(&self) -> Result<(), String> {
        match &self.fail {
            Some(m) => Err(m.clone()),
            None => Ok(()),
        }
    }
}

impl crate::units::business::maintenance::storage::api::Storage for FakeStorage {
    fn report(
        &self,
    ) -> Result<crate::units::business::maintenance::storage::api::SpaceReport, String> {
        self.guard()?;
        Ok(crate::units::business::maintenance::storage::api::SpaceReport::default())
    }
    fn gc(
        &self,
        _apply: bool,
    ) -> Result<crate::units::business::maintenance::storage::api::GcReport, String> {
        self.guard()?;
        Ok(crate::units::business::maintenance::storage::api::GcReport::default())
    }
    fn ensure_headroom(
        &self,
        _protect: Option<&str>,
    ) -> Result<crate::units::business::maintenance::storage::api::GcReport, String> {
        self.guard()?;
        Ok(crate::units::business::maintenance::storage::api::GcReport::default())
    }
    fn clean(
        &self,
        _req: &crate::units::business::maintenance::storage::api::CleanRequest,
    ) -> Result<crate::units::business::maintenance::storage::api::CleanOutcome, String> {
        self.guard()?;
        Ok(
            crate::units::business::maintenance::storage::api::CleanOutcome::Report(
                crate::units::business::maintenance::storage::api::GcReport::default(),
            ),
        )
    }
    fn job(&self) -> crate::units::pure::exec_model::api::JobState {
        Default::default()
    }
    fn set_policy(
        &self,
        _policy: crate::units::business::maintenance::storage::api::StoragePolicy,
    ) {
    }
    fn policy(&self) -> crate::units::business::maintenance::storage::api::StoragePolicy {
        crate::units::business::maintenance::storage::api::StoragePolicy::default()
    }
}

/// 目的：假补齐面的清单——一条在场、一条没装（`pending` 只该含后者）。
fn fake_deps() -> Vec<crate::units::business::provision::api::DepStatus> {
    use crate::units::business::provision::api::DepStatus;
    let dep = |id: &str, present: bool| DepStatus {
        id: id.to_string(),
        guest: None,
        present,
        stale: false,
        install: "data/.vm/qemu".to_string(),
        probe: "data/.vm/qemu/bin/qemu-system-x86_64".to_string(),
        source: "release:qemu".to_string(),
        url: Some("https://example.invalid/qemu".to_string()),
        size_mb: 80,
        note: String::new(),
    };
    vec![dep("vm.qemu.linux", true), dep("vm.virtiofsd.linux", false)]
}

impl crate::units::business::provision::api::Provision for FakeProvision {
    fn status(&self) -> Result<Vec<crate::units::business::provision::api::DepStatus>, String> {
        self.guard().map(|_| fake_deps())
    }
    fn guest_bases(
        &self,
    ) -> Result<Vec<crate::units::business::provision::api::GuestBase>, String> {
        self.guard().map(|_| Vec::new())
    }
    fn processes(&self) -> Result<Vec<crate::units::business::provision::api::ProcInfo>, String> {
        self.guard().map(|_| Vec::new())
    }
    fn job(&self) -> crate::units::pure::exec_model::api::JobState {
        Default::default()
    }
    fn start(&self, _ids: Vec<String>) -> Result<(), String> {
        self.guard()
    }
    fn cancel(&self) {}
    fn reset_guest(&self, _guest: &str, _on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
        self.guard()
    }
    fn ensure(&self, _ids: &[String], _on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
        self.guard()
    }
    fn tool_location(
        &self,
        _tool: crate::units::business::provision::api::HostTool,
        registered: &str,
    ) -> crate::units::business::vm::api::ToolPath {
        // 目的：假实现只如实回"登记了什么"，不假装项目内已补齐——这一格没有用例断言。
        crate::units::business::vm::api::ToolPath::new(Some(registered), None)
    }
    fn ensure_spec(&self, _spec: &str, _on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
        self.guard()
    }
    fn guest_tools_status(&self) -> Result<serde_json::Value, String> {
        self.guard().map(|_| {
            serde_json::json!({
                "installed": null, "candidate": null, "available": false, "generation": 0
            })
        })
    }
    fn guest_tools_install(
        &self,
        _confirm: bool,
        _on_line: &mut dyn FnMut(&str),
    ) -> Result<serde_json::Value, String> {
        self.guard()
            .map(|_| serde_json::json!({"ok": true, "version": "0.1.0-test", "changed": false}))
    }
    fn solomni_mini_install(
        &self,
        _confirm: bool,
        _on_line: &mut dyn FnMut(&str),
    ) -> Result<serde_json::Value, String> {
        self.guard()
            .map(|_| serde_json::json!({"ok": true, "version": "0.1.0-test", "changed": false}))
    }
}

fn fake_ops(fail: Option<&str>) -> Faces {
    fake_ops_on(fail, crate::units::business::turn::turn::api::event_bus())
}

/// 目的：同上，但用调用方给的写面事件台（测试要自己播种一条唤醒长轮询）。
fn fake_ops_on(fail: Option<&str>, bus: Arc<dyn Events>) -> Faces {
    faces_of_fake(Arc::new(FakeFaces::new(fail)), fail, bus)
}

/// 目的：把自定义 FakeFaces 包成 Faces（测试要在两次请求之间改运行态标记）。
fn faces_of_fake(f: Arc<FakeFaces>, fail: Option<&str>, bus: Arc<dyn Events>) -> Faces {
    Faces {
        session_ops: f.clone(),
        turn: f.clone(),
        runtime: f.clone(),
        registry: f.clone(),
        history: f.clone(),
        modules: f.clone(),
        commands: f.clone(),
        events: bus,
        log: Arc::new(super::doubles::NoopLogOps),
        residents: f.clone(),
        secrets: f.clone(),
        terminal: Arc::new(crate::units::business::terminal::api::NoTerminals),
        provision: Arc::new(FakeProvision::new(fail)),
        storage: Arc::new(FakeStorage::new(fail)),
        runtime_packages: f.clone(),
        toolchains: serde_json::Value::Null,
        vm_tools: Arc::new(Vec::new),
    }
}

/// 假动作面：目录给空表，分发按 id 给**有形状的回包**（路由契约测试只盯形状与错误传播）。
impl CommandOps for FakeFaces {
    fn list(&self, _caller: &Caller, _sid: Option<&str>) -> Result<Vec<CommandView>, String> {
        self.guard()?;
        Ok(Vec::new())
    }
    fn execute(&self, call: CommandCall) -> Result<CommandResult, String> {
        self.guard()?;
        Ok(match call.id.as_str() {
            "session_create" => CommandResult::Done(json!({ "sid": "w1", "agents": ["a"] })),
            "send_message" | "answer_card" | "compact" => {
                CommandResult::Advanced(Advance { head: 1 })
            }
            "upload_begin" => CommandResult::Done(json!({
                "ok": true,
                "upload_id": "u1",
                "received": 0,
                "size": 2,
                "chunk_bytes": 8 * 1024 * 1024,
            })),
            "upload_chunk" | "upload_status" => {
                CommandResult::Done(json!({ "ok": true, "received": 2, "size": 2 }))
            }
            "upload_finish" => CommandResult::Done(json!({ "ok": true, "uploaded": true })),
            _ => CommandResult::Done(json!({ "ok": true })),
        })
    }
}

fn report() -> RuntimeReport {
    RuntimeReport {
        side: "host".to_string(),
        declared: BTreeMap::new(),
        available: BTreeMap::new(),
        missing: BTreeMap::new(),
        diagnoses: Vec::new(),
        sandbox_ready: true,
        sandbox_missing: Vec::new(),
        rejected: Vec::new(),
        rejected_packages: Vec::new(),
    }
}

fn meta(name: &str) -> SessionMeta {
    SessionMeta {
        multi_nodes: None,
        context_docs: Vec::new(),
        usage_totals: Default::default(),
        name: name.to_string(),
        spec: ServiceSpec::default(),
        modules: vec!["m".to_string()],
        task: None,
        ts: 1,
        agents: Vec::new(),
        sandbox: crate::units::business::sandbox::api::SandboxDecl::host(),
        facts: Default::default(),
        permission: Default::default(),
        access: crate::units::business::sandbox::api::AccessPlan::host(false),
        parent: None,
        node: None,
        thinking: None,
        run: crate::units::business::session_model::api::RunState::Active,
        worktree: true,
        workspace: versioned_workspace(),
    }
}

impl SessionOps for FakeFaces {
    fn work_anchor_at(&self, _sid: &str, _line: u64) -> Result<Option<u64>, String> {
        Ok(None)
    }
    fn workspaces(&self) -> Result<Vec<WorkspaceView>, String> {
        Ok(Vec::new())
    }
    fn workspace_at(&self, _: Option<&std::path::Path>) -> Result<Option<WorkspaceView>, String> {
        Ok(None)
    }
    fn ambient_workspace(&self, _: &std::path::Path) -> Result<std::path::PathBuf, String> {
        Err("呈现层测试不定启动目录".into())
    }
    fn workspace_shared_root(&self, _: &str) -> Result<std::path::PathBuf, String> {
        Err("呈现层测试不定共享区".into())
    }
    fn create_work(&self, _spec: SessionSpec) -> Result<(SessionOpened, u64), String> {
        self.guard()?;
        Ok((
            SessionOpened {
                sid: "w1".to_string(),
                agents: vec!["甲".to_string()],
                facts: vec![
                    crate::units::business::transcript::api::SessionEvent::Notice(
                        "开好了".to_string(),
                    ),
                ],
            },
            7,
        ))
    }
    fn config(&self, _sid: &str) -> Result<SessionConfig, String> {
        self.guard()?;
        Ok(SessionConfig {
            context_docs: Vec::new(),
            sid: "w1".to_string(),
            agent: "single".to_string(),
            started: true,
            agents: vec![ConfigAgent {
                name: "甲".to_string(),
                modules: vec!["m".to_string()],
                connections: Vec::new(),
                model: String::new(),
                chara: String::new(),
            }],
            sandbox: SandboxDecl::host(),
            sandbox_locked: false,
            worktree: true,
            choices: SandboxChoices {
                policies: Vec::new(),
                guests: Vec::new(),
                capabilities: BTreeMap::new(),
            },
            net: false,
            thinking: crate::units::business::session_ops::api::ThinkingView {
                level: None,
                default_level: None,
                label: "未设置".to_string(),
                options: Vec::new(),
                note: String::new(),
            },
            permission: crate::units::business::session_ops::api::PermissionView {
                profile: crate::units::pure::permission::api::ProfileId::Offline,
                label: "离线".to_string(),
                summary: "测试".to_string(),
                shared: crate::units::business::session_ops::api::PermissionSharedView {
                    read: crate::units::pure::permission::api::ScopeMode::All,
                    write: crate::units::pure::permission::api::ScopeMode::All,
                    deny: Vec::new(),
                },
                narrowed: false,
                parent_profile: None,
                profiles: Vec::new(),
            },
            sandbox_ready: true,
            sandbox_missing: Vec::new(),
            runtime: report(),
            runtimes_dir: "runtimes".to_string(),
        })
    }
    fn edit(&self, _sid: &str, _edit: SessionEdit) -> Result<(), String> {
        self.guard()
    }
    fn upload_begin(
        &self,
        _sid: &str,
        _name: &str,
        size: u64,
        _overwrite: bool,
    ) -> Result<Option<crate::units::business::session_ops::api::UploadTicket>, String> {
        self.guard()?;
        Ok(Some(
            crate::units::business::session_ops::api::UploadTicket {
                upload_id: "u1".to_string(),
                received: 0,
                size,
            },
        ))
    }
    fn upload_chunk(
        &self,
        upload_id: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        self.guard()?;
        let received = offset + bytes.len() as u64;
        Ok(crate::units::business::session_ops::api::UploadTicket {
            upload_id: upload_id.to_string(),
            received,
            size: received,
        })
    }
    fn upload_status(
        &self,
        upload_id: &str,
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        self.guard()?;
        Ok(crate::units::business::session_ops::api::UploadTicket {
            upload_id: upload_id.to_string(),
            received: 0,
            size: 0,
        })
    }
    fn upload_finish(
        &self,
        _upload_id: &str,
        _name: Option<&str>,
        overwrite: bool,
    ) -> Result<bool, String> {
        self.guard()?;
        Ok(overwrite)
    }
    fn upload_abort(&self, _upload_id: &str) -> Result<(), String> {
        self.guard()?;
        Ok(())
    }
    fn files(&self, _sid: &str) -> Result<FilesView, String> {
        self.guard()?;
        Ok(FilesView {
            work: vec!["a.txt".to_string()],
            agents: vec![FilesAgentView {
                name: "甲".to_string(),
                files: Vec::new(),
            }],
            roots: FilesRootsView {
                work: "/w/work".to_string(),
                agents: Vec::new(),
            },
            usage: Default::default(),
        })
    }
    fn exists(&self, _sid: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(true)
    }
    fn session_views(
        &self,
        snapshot: Arc<HistorySnapshot>,
        only: Option<&str>,
    ) -> Result<Vec<SessionView>, String> {
        self.guard()?;
        Ok(snapshot
            .list
            .iter()
            .filter(|h| only.is_none_or(|sid| sid == h.name))
            .map(|h| SessionView {
                context_docs: Vec::new(),
                usage_totals: Default::default(),
                sid: h.name.clone(),
                agent: h.agent.clone(),
                done: h.done,
                sandbox: h.sandbox.policy.clone(),
                sandbox_ready: true,
                sandbox_missing: Vec::new(),
                sandbox_capabilities: Vec::new(),
                permission_profile: "offline".to_string(),
                permission_label: "离线".to_string(),
                thinking: crate::units::business::session_ops::api::ThinkingView {
                    level: None,
                    default_level: None,
                    label: "未设置".to_string(),
                    options: Vec::new(),
                    note: String::new(),
                },
                permission_narrowed: false,
                permission_parent: None,
                running: self.running.load(Ordering::Relaxed),
                can_update_task: false,
                run: h.run.as_str().to_string(),
                pending: None,
                continue_action: None,
                context: None,
                shell: None,
                workspace_id: h.workspace.clone().unwrap_or_default(),
                workspace_name: h.workspace.clone().unwrap_or_default(),
                worktree: true,
                workspace_root: None,
                workspace_missing: h.workspace_missing,
                capabilities: Vec::new(),
            })
            .collect())
    }
    fn runtime_report(&self, _: &SandboxDecl) -> Result<RuntimeReport, String> {
        self.guard()?;
        Ok(report())
    }
    fn sandbox_choices(
        &self,
        _: Option<&std::path::Path>,
        _: Option<bool>,
    ) -> Result<SandboxChoices, String> {
        self.guard()?;
        Ok(SandboxChoices {
            policies: Vec::new(),
            guests: Vec::new(),
            capabilities: BTreeMap::new(),
        })
    }
    fn fix_plan(
        &self,
        _: &str,
        ids: &[String],
    ) -> Result<Vec<crate::units::pure::exec_model::api::FixStep>, String> {
        self.guard()?;
        let step = crate::units::pure::exec_model::api::FixStep {
            id: "vm.virtiofsd.linux".to_string(),
            label: "virtiofsd 便携包".to_string(),
            url: None,
            size_mb: 12,
            note: String::new(),
        };
        Ok(if ids.is_empty() || ids.iter().any(|i| i == &step.id) {
            vec![step]
        } else {
            Vec::new()
        })
    }
    fn fix_start(&self, _: &str, _: Vec<String>) -> Result<(), String> {
        self.guard()
    }
}

impl TurnOps for FakeFaces {
    fn say(&self, _sid: &str, _text: &str, _out: Output) -> Result<Advance, String> {
        // 命令回包只给事件台头部序号：事实由长轮询按 since 订阅。
        self.guard()?;
        Ok(Advance { head: 7 })
    }
    fn continue_flow(&self, _sid: &str, _out: Output) -> Result<Advance, String> {
        self.guard()?;
        Ok(Advance { head: 8 })
    }
    fn answer_card(
        &self,
        _sid: &str,
        _card: &str,
        _option: &str,
        _note: &str,
    ) -> Result<Advance, String> {
        self.guard()?;
        Ok(Advance { head: 10 })
    }
    fn open_queue(&self, sid: &str) -> Result<Option<DecisionQueue>, String> {
        self.guard()?;
        Ok(Some(DecisionQueue {
            card: serde_json::from_value(json!({
                "id": format!("d1-{}", sid),
                "envelope": { "role": "core", "name": "核心" },
                "message": { "title": "要不要继续？", "body": "假入站面", "detail": "" },
                "options": [{ "id": "go", "label": "继续" }],
            }))
            .expect("假卡形状"),
            waiting: Vec::new(),
        }))
    }
    fn compact(
        &self,
        _sid: &str,
    ) -> Result<crate::units::business::turn::turn::api::Advance, String> {
        self.guard()?;
        Ok(crate::units::business::turn::turn::api::Advance { head: 0 })
    }
    fn is_running(&self, _sid: &str) -> bool {
        self.running.load(Ordering::Relaxed)
    }
}

impl RuntimeOps for FakeFaces {
    fn activate(&self, _sid: &str) -> Result<SessionView, String> {
        self.guard()?;
        Ok(SessionView {
            context_docs: Vec::new(),
            usage_totals: Default::default(),
            sid: "w1".to_string(),
            agent: "single".to_string(),
            done: false,
            sandbox: "host".to_string(),
            sandbox_ready: true,
            sandbox_missing: Vec::new(),
            sandbox_capabilities: Vec::new(),
            permission_profile: "offline".to_string(),
            permission_label: "离线".to_string(),
            thinking: crate::units::business::session_ops::api::ThinkingView {
                level: None,
                default_level: None,
                label: "未设置".to_string(),
                options: Vec::new(),
                note: String::new(),
            },
            permission_narrowed: false,
            permission_parent: None,
            running: false,
            can_update_task: false,
            run: "active".to_string(),
            pending: None,
            continue_action: None,
            context: None,
            shell: None,
            workspace_id: String::new(),
            workspace_name: String::new(),
            worktree: true,
            workspace_root: None,
            workspace_missing: false,
            capabilities: Vec::new(),
        })
    }
    fn interrupt(&self, _sid: &str) -> Vec<String> {
        self.running.swap(false, Ordering::Relaxed);
        Vec::new()
    }
    fn stop(&self, sid: &str) -> Vec<String> {
        self.interrupt(sid)
    }
}
impl RegistryOps for FakeFaces {
    fn agent_tools(&self) -> Result<Vec<AgentToolView>, String> {
        self.guard()?;
        Ok(vec![AgentToolView {
            id: "shell".to_string(),
            group: "shell".to_string(),
            brief: "执行命令".to_string(),
        }])
    }
    fn pick_agents(&self, names: &[String]) -> Result<Vec<AgentView>, String> {
        self.guard()?;
        Ok(names
            .iter()
            .map(|n| AgentView {
                name: n.clone(),
                modules: vec!["m".to_string()],
                connections: Vec::new(),
                model: None,
                note: String::new(),
                chara: String::new(),
                tools: Vec::new(),
                builtin: false,
            })
            .collect())
    }

    fn providers(&self) -> Result<Vec<ProviderView>, String> {
        self.guard()?;
        Ok(vec![ProviderView {
            id: "p1".to_string(),
            base_url: "http://x".to_string(),
        }])
    }
    fn upsert_provider(
        &self,
        _expected_version: u64,
        _id: &str,
        _base_url: &str,
        _api_key: &str,
    ) -> Result<(), String> {
        self.guard()
    }
    fn remove_provider(&self, _expected_version: u64, _id: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(true)
    }
    fn models(&self) -> Result<Vec<ModelView>, String> {
        self.guard()?;
        Ok(vec![ModelView {
            id: "m1".to_string(),
            name: "M".to_string(),
            api_model: "m".to_string(),
            provider: "p1".to_string(),
            note: String::new(),
            tools: crate::units::pure::registry_model::api::ToolMode::Envelope,
            context: 32_000,
            thinking: crate::units::pure::registry_model::api::ModelThinkingView {
                default: None,
                levels: Default::default(),
            },
            is_core: true,
        }])
    }
    fn core_model(&self) -> Result<Option<String>, String> {
        self.guard()?;
        Ok(Some("m1".to_string()))
    }
    fn upsert_model(
        &self,
        _expected_version: u64,
        _draft: crate::units::pure::registry_model::api::ModelDraft,
    ) -> Result<(), String> {
        self.guard()
    }
    fn remove_model(&self, _expected_version: u64, _id: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(true)
    }
    fn set_core_model(&self, _expected_version: u64, _id: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(true)
    }
    fn agents(&self) -> Result<Vec<AgentView>, String> {
        self.guard()?;
        Ok(vec![AgentView {
            name: "甲".to_string(),
            modules: vec!["m".to_string()],
            connections: Vec::new(),
            model: None,
            note: String::new(),
            chara: String::new(),
            tools: Vec::new(),
            builtin: false,
        }])
    }
    fn upsert_agent(
        &self,
        _expected_version: u64,
        _name: &str,
        _modules: &[String],
        _model: &str,
        _note: &str,
        _chara: &str,
        _tools: &[String],
    ) -> Result<(), String> {
        self.guard()
    }
    fn remove_agent(&self, _expected_version: u64, _name: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(true)
    }
    fn settings(&self) -> Result<AppSettings, String> {
        self.guard()?;
        Ok(AppSettings::default())
    }
    fn set_settings(&self, _expected_version: u64, _app: AppSettings) -> Result<(), String> {
        self.guard()
    }
    fn discover_models(&self, _provider_id: &str) -> Result<Vec<String>, String> {
        self.guard()?;
        Ok(vec!["m1".to_string(), "m2".to_string()])
    }
    fn probe_request_shape(
        &self,
        _id: &str,
    ) -> Result<crate::units::business::llm::api::ShapeReport, String> {
        self.guard()?;
        Ok(crate::units::business::llm::api::ShapeReport {
            shapes: vec![
                crate::units::business::llm::api::ShapeResult {
                    name: "baseline-text".to_string(),
                    check: crate::units::business::llm::api::ShapeCheck::History,
                    accepted: true,
                    second: Some(true),
                    detail: "finish_reason=stop".to_string(),
                },
                crate::units::business::llm::api::ShapeResult {
                    name: "content-empty".to_string(),
                    check: crate::units::business::llm::api::ShapeCheck::History,
                    accepted: false,
                    second: None,
                    detail: "供应商原话：content is required".to_string(),
                },
                // 声明类：收了，但模型没调目标工具（第二判据不成立）。
                crate::units::business::llm::api::ShapeResult {
                    name: "text-schema-decl".to_string(),
                    check: crate::units::business::llm::api::ShapeCheck::Callable,
                    accepted: true,
                    second: Some(false),
                    detail: "拿到的结构化调用=[]".to_string(),
                },
                // 配对类：只报收不收，没有第二判据。
                crate::units::business::llm::api::ShapeResult {
                    name: "orphan-tool-msg".to_string(),
                    check: crate::units::business::llm::api::ShapeCheck::Pairing,
                    accepted: true,
                    second: None,
                    detail: "finish_reason=stop".to_string(),
                },
            ],
        })
    }
    fn probe_model_tools(
        &self,
        _expected_version: u64,
        _id: &str,
    ) -> Result<crate::units::business::llm::api::ProbeOutcome, String> {
        self.guard()?;
        Ok(crate::units::business::llm::api::ProbeOutcome::Supported {
            detail: "替身说支持".to_string(),
        })
    }
}

impl HistoryOps for FakeFaces {
    fn list(&self) -> Result<Vec<HistoryView>, String> {
        self.guard()?;
        Ok(vec![HistoryView {
            name: "w1".to_string(),
            agent: "single".to_string(),
            ts: 1,
            done: false,
            sandbox: crate::units::business::sandbox::api::SandboxDecl::host(),
            facts: Default::default(),
            access: Default::default(),
            parent: None,
            workspace: None,
            workspace_missing: false,
            run: crate::units::business::session_model::api::RunState::Active,
        }])
    }
    fn snapshot(&self) -> Result<Arc<HistorySnapshot>, String> {
        let mut list = HistoryOps::list(self)?;
        let added = self.added_history.load(Ordering::SeqCst);
        if added {
            list.push(HistoryView {
                name: "ext".to_string(),
                agent: "single".to_string(),
                ts: 2,
                done: false,
                sandbox: SandboxDecl::host(),
                facts: Default::default(),
                access: Default::default(),
                parent: None,
                workspace: None,
                workspace_missing: false,
                run: crate::units::business::session_model::api::RunState::Active,
            });
        }
        let damaged = vec![DamagedHistoryView {
            name: "t1".to_string(),
            path: "t1/meta.yaml".to_string(),
            error: "unknown field `delegate`".to_string(),
        }];
        let mut records = BTreeMap::new();
        if let Some(view) = list.first() {
            records.insert(
                view.name.clone(),
                SessionRecord {
                    meta: Arc::new(meta(&view.name)),
                    view: view.clone(),
                },
            );
        }
        Ok(Arc::new(HistorySnapshot {
            version: if added { 2 } else { 1 },
            catalog_version: if added { 2 } else { 1 },
            list,
            damaged,
            records,
        }))
    }
    fn open(&self, name: &str) -> Result<(SessionMeta, Vec<serde_json::Value>), String> {
        self.guard()?;
        Ok((meta(name), vec![json!({ "type": "line" })]))
    }
    fn delete(&self, _name: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(true)
    }
}

impl ModulesOps for FakeFaces {
    fn roster(&self) -> Result<Roster, String> {
        self.guard()?;
        // 一个声明了配置的模块：路由契约测试要有一条成功用例能落到配置视图上。
        Ok(Roster {
            modules: vec![with_config(
                module_of("demo"),
                secret_config("token", "DEMO_TOKEN", "演示令牌"),
            )],
            pending: Vec::new(),
            rejected: Vec::new(),
        })
    }
    fn roster_view(
        &self,
    ) -> Result<crate::units::business::catalog::modules::api::RosterView, String> {
        let roster = self.roster()?;
        let switches = roster
            .modules
            .iter()
            .map(
                |m| crate::units::business::catalog::modules::api::ModuleSwitch {
                    id: m.manifest.id.clone(),
                    enabled: false,
                    services: m
                        .manifest
                        .services
                        .keys()
                        .map(|n| (n.clone(), false))
                        .collect(),
                },
            )
            .collect();
        Ok(crate::units::business::catalog::modules::api::RosterView { roster, switches })
    }
    fn module_enabled(&self, _id: &str) -> Result<bool, String> {
        self.guard()?;
        Ok(false)
    }
    fn config_values(
        &self,
        id: &str,
    ) -> Result<std::collections::BTreeMap<String, serde_json::Value>, String> {
        self.guard()?;
        if id != "demo" {
            return Err(format!("清单里没有模块 {}", id));
        }
        Ok(std::collections::BTreeMap::new())
    }
}

fn fence() -> FenceInfo {
    FenceInfo {
        fs: true,
        net: true,
        tree: true,
        note: "测试".to_string(),
        effective_fs: true,
        effective_net: true,
        write_allowed: true,
        phase: "ready".to_string(),
        error: None,
        authority: None,
    }
}

/// 机器级授权是运行期事实：同一份 `FenceInfo` 不重建，`current()` 要按当前授权重算给前端。
#[cfg(windows)]
#[test]
fn fence_info_recomputes_from_the_live_authority() {
    let authority = Arc::new(crate::kernel::api::fence::FenceAuthority::new(false, false));
    let snapshot = FenceInfo {
        authority: Some(Arc::clone(&authority)),
        ..fence()
    };
    let off = snapshot.current();
    assert!(!off.write_allowed, "未授权时如实报告");
    assert!(
        !off.effective_fs && !off.effective_net,
        "未授权时路径围栏不可用"
    );
    assert_eq!(off.phase, "off");
    assert!(off.authority.is_none(), "回包不夹带运行期句柄");

    authority.begin_prepare();
    let preparing = snapshot.current();
    assert!(preparing.write_allowed && preparing.effective_fs);
    assert_eq!(preparing.phase, "preparing");

    authority.mark_failed("预授失败");
    let failed = snapshot.current();
    assert_eq!(failed.phase, "failed");
    assert_eq!(failed.error.as_deref(), Some("预授失败"));
}

fn call(ops: &Faces, method: &str, url: &str, body: &str) -> (u16, String) {
    let log: Arc<dyn crate::units::business::runtime::api::LogOps + Send + Sync> =
        Arc::new(super::doubles::NoopLogOps);
    let (code, _headers, text) = web::route(ops, &fence(), &log, method, url, body);
    (code, text)
}

/// 目录里的参数取样（只为本文件合成请求用）：动作路由要给出**合法**动作 id，否则先死在未知动作上。
fn sample_param(_route_id: &str, name: &str) -> &'static str {
    match name {
        "sid" => "w1",
        "name" => "a1",
        "id" => "session_create",
        "commit" => "1",
        "path" => "a.txt",
        _ => "x",
    }
}

fn sample_url(route: &routes::Route) -> String {
    let mut path = String::new();
    for seg in route.pattern.split('/').filter(|s| !s.is_empty()) {
        path.push('/');
        match seg
            .strip_prefix('{')
            .and_then(|x| x.strip_suffix('}'))
            .map(|x| x.trim_start_matches('*'))
        {
            Some(name) => path.push_str(sample_param(route.id, name)),
            None => path.push_str(seg),
        }
    }
    if path.is_empty() {
        path.push('/');
    }
    if route.id == "events" {
        path.push_str("?sid=&since=0");
    }
    if route.id == "setup.plan" {
        path.push_str("?policy=vm");
    }
    path
}

/// 路径是否落在某条目录 pattern 的形状上（参数段匹配任意非空段，末段 `{*…}` 匹配其余一个或多个段；查询串不参与）。
fn shape_matches(pattern: &str, url: &str) -> bool {
    let p: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let path = url.split('?').next().unwrap_or("");
    let q: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let tail = p.last().is_some_and(|s| s.starts_with("{*"));
    let fixed = if tail { p.len() - 1 } else { p.len() };
    let len_ok = if tail {
        q.len() > fixed
    } else {
        q.len() == fixed
    };
    len_ok
        && p[..fixed]
            .iter()
            .zip(q.iter())
            .all(|(a, b)| a.starts_with('{') || a == b)
}

/// 每条路由给一个**合法**请求体，好让错误路径真的落到能力上（而不是先死在解析上）。
fn sample_body(route: &routes::Route) -> &'static str {
    match route.id {
        "action" => r#"{"kind":"single","agents":[]}"#,
        "storage.clean" => r#"{"kind":"build-cache","confirm":true}"#,
        "setup.ensure" => r#"{"policy":"vm"}"#,
        _ => "{}",
    }
}

// ---------- 目录 ↔ 处理器 ----------
#[test]
fn every_catalogued_route_has_a_handler() {
    // 长轮询要有事件才立刻返回（否则真等 20 秒），播种一条即可。
    let bus = crate::units::business::turn::turn::api::event_bus();
    bus.seed_for_test("w1");
    let ops = fake_ops_on(None, bus);
    for route in ROUTES {
        let (code, text) = call(&ops, route.method, &sample_url(route), sample_body(route));
        assert_ne!(
            code, 500,
            "目录里有 {} {} 但 web.rs 没有处理器：{}",
            route.method, route.pattern, text
        );
        assert!(
            !text.contains("路由目录与处理器不一致"),
            "{} {}",
            route.method,
            route.pattern
        );
    }
}

#[test]
fn unknown_route_is_reported_as_404() {
    let ops = fake_ops(None);
    let (code, text) = call(&ops, "GET", "/api/nope", "");
    assert_eq!(code, 404);
    assert!(text.contains("无此路由"), "{}", text);
    // 方法不匹配同样是 404（不是 405 —— 保持既有语义）。
    assert_eq!(call(&ops, "DELETE", "/api/state", "").0, 404);
}

#[test]
fn catalog_json_covers_every_route() {
    // `solomni --print-routes` 输出的就是这份事实，别让它与 ROUTES 脱节。
    let list = routes::catalog_json();
    let arr = list.as_array().expect("目录的 JSON 形态应是数组");
    assert_eq!(arr.len(), ROUTES.len(), "JSON 与 ROUTES 条数不一致");
    for (v, r) in arr.iter().zip(ROUTES.iter()) {
        assert_eq!(v.get("id").and_then(|x| x.as_str()), Some(r.id));
        assert_eq!(v.get("method").and_then(|x| x.as_str()), Some(r.method));
        assert_eq!(v.get("pattern").and_then(|x| x.as_str()), Some(r.pattern));
        assert!(
            v.get("statuses")
                .and_then(|x| x.as_array())
                .is_some_and(|a| !a.is_empty()),
            "{} 缺状态码",
            r.id
        );
    }
}

#[test]
fn catalog_is_free_of_duplicates_and_routes_do_not_overlap() {
    let mut seen = std::collections::HashSet::new();
    for r in ROUTES {
        assert!(
            seen.insert((r.method, r.pattern)),
            "目录里重复的 {} {}",
            r.method,
            r.pattern
        );
        assert!(r.pattern.starts_with('/'), "路径要以 / 开头：{}", r.pattern);
        assert!(
            !r.capability.is_empty() && !r.statuses.is_empty(),
            "{} {} 缺能力或状态码",
            r.method,
            r.pattern
        );
    }
    // 两条路由不该互相匹配（否则分发是概率事件）。
    for a in ROUTES {
        for b in ROUTES {
            if a.id == b.id {
                continue;
            }
            let url = sample_url(a);
            if let Some(m) = routes::matches(a.method, &url) {
                assert_eq!(m.route.id, a.id, "{} 被 {} 抢走了", url, b.pattern);
            }
        }
    }
}

// ---------- 目录 ↔ 文档 ----------
#[test]
fn documented_route_table_matches_the_catalog() {
    // 路由表本体在细则文件里（门户不复述细则正文，见 AGENTS.md「文档分层与同步」）。
    let doc = include_str!("../../docs/presentation/contracts.md");
    let body = doc
        .split_once("<!-- ROUTES:BEGIN -->")
        .and_then(|(_, rest)| rest.split_once("<!-- ROUTES:END -->"))
        .map(|(b, _)| b)
        .expect("docs/presentation/contracts.md 必须有 ROUTES:BEGIN/END 包裹的路由表");
    let mut documented: Vec<(String, String)> = Vec::new();
    for line in body.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 4 {
            continue;
        }
        let method = cells[1];
        if !matches!(method, "GET" | "POST" | "DELETE") {
            continue; // 表头与分隔行
        }
        documented.push((method.to_string(), cells[2].trim_matches('`').to_string()));
    }
    let mut catalog: Vec<(String, String)> = ROUTES
        .iter()
        .map(|r| (r.method.to_string(), r.pattern.to_string()))
        .collect();
    documented.sort();
    catalog.sort();
    assert_eq!(
        documented, catalog,
        "文档里的路由表与 presentation/routes.rs 的 ROUTES 不一致（改哪边都要改另一边）"
    );
}

// ---------- 目录 ↔ 前端调用 ----------
#[test]
fn frontend_only_calls_catalogued_paths() {
    // 扫发行版里的全部脚本：前端拆成多少个文件，这条都盯得住。
    let mut hits: Vec<String> = Vec::new();
    for (_, _, src) in web::assets::ASSETS
        .iter()
        .filter(|(p, _, _)| p.ends_with(".js"))
    {
        let mut from = 0;
        while let Some(pos) = src[from..].find("/api/") {
            let start = from + pos;
            let tail = &src[start..];
            let end = tail
                .find(|c: char| !(c.is_alphanumeric() || matches!(c, '/' | '_' | '-' | '.')))
                .unwrap_or(tail.len());
            let path = &tail[..end];
            if !hits.iter().any(|h| h == path) {
                hits.push(path.to_string());
            }
            from = start + 4;
            if from >= src.len() {
                break;
            }
        }
    }
    assert!(
        !hits.is_empty(),
        "没从前端脚本里认出任何 /api/ 调用（提取逻辑失效了？）"
    );
    for p in &hits {
        // 字面前缀即可：动态段由前端拼在后面（'/api/sessions/' + encodeURIComponent(sid) + '/config'）。
        let known = ROUTES
            .iter()
            .any(|r| r.pattern == p.as_str() || r.pattern.starts_with(p.as_str()));
        assert!(known, "前端调用了目录里没有的路径：{}", p);
    }
}

/// 演示脚本（`demo/*.mjs`）也只走目录里的路径：**演示是产品对外的一张脸**，改路由不该让它静默失效。
#[test]
fn demo_scripts_only_call_catalogued_paths() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo");
    let mut files = 0;
    let mut hits: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("demo/ 必须存在") {
        let path = entry.expect("可读的目录项").path();
        if path.extension().and_then(|e| e.to_str()) != Some("mjs") {
            continue;
        }
        files += 1;
        let src = std::fs::read_to_string(&path).expect("演示脚本必须可读");
        let mut from = 0;
        while let Some(pos) = src[from..].find("/api/") {
            let start = from + pos;
            let tail = &src[start..];
            let end = tail
                .find(|c: char| !(c.is_alphanumeric() || matches!(c, '/' | '_' | '-' | '.')))
                .unwrap_or(tail.len());
            let p = tail[..end].to_string();
            if !hits.iter().any(|h| h == &p) {
                hits.push(p);
            }
            from = start + 4;
            if from >= src.len() {
                break;
            }
        }
    }
    assert!(files > 0, "demo/ 下一个 .mjs 都没有（演示怎么跑？）");
    assert!(
        !hits.is_empty(),
        "没从演示脚本里认出任何 /api/ 调用（提取逻辑失效了？）"
    );
    for p in &hits {
        // 与前端同一条口径：字面前缀即可，动态段由脚本拼在后面。
        let known = ROUTES
            .iter()
            .any(|r| r.pattern == p.as_str() || r.pattern.starts_with(p.as_str()));
        assert!(known, "演示脚本调用了目录里没有的路径：{}", p);
    }
}

/// 静态资源只从编译期嵌入表里出：表外的写法（穿越、编码斜杠、开发脚本）一律 404，命中的都是 no-store。
/// 为什么钉：资源路由是尾部通配，任何「顺手读一下磁盘」的改动都会把它变成任意文件读取。
#[test]
fn assets_are_served_only_from_the_embedded_table() {
    let ops = fake_ops(None);
    let log: Arc<dyn crate::units::business::runtime::api::LogOps + Send + Sync> =
        Arc::new(super::doubles::NoopLogOps);
    let get = |url: &str| web::route(&ops, &fence(), &log, "GET", url, "");

    assert!(
        web::assets::ASSETS
            .iter()
            .any(|(p, _, _)| *p == "index.html"),
        "嵌入表里必须有 index.html"
    );
    for (path, mime, body) in web::assets::ASSETS {
        assert!(!path.contains('\\'), "嵌入表的键必须是 URL 路径：{}", path);
        let (code, headers, text) = get(&format!("/assets/{}", path));
        assert_eq!(code, 200, "/assets/{} 应命中", path);
        assert_eq!(text.as_str(), *body, "/assets/{} 内容应与嵌入表一致", path);
        let has = |k: &str, v: &str| headers.iter().any(|(hk, hv)| *hk == k && hv.starts_with(v));
        assert!(
            has("Content-Type", mime),
            "/assets/{} 的 MIME 应为 {}",
            path,
            mime
        );
        assert!(
            has("Cache-Control", "no-store"),
            "/assets/{} 应带 no-store",
            path
        );
    }
    assert!(
        !web::assets::ASSETS
            .iter()
            .any(|(p, _, _)| p.ends_with(".cjs") || p.ends_with(".mjs")),
        "开发脚本不进发行版"
    );
    assert!(
        web::assets::lookup("app/package.json").is_none(),
        "node 用的 package.json 不进发行版"
    );
    assert_eq!(
        web::assets::lookup("app/main.js").map(|(m, _)| m),
        Some("application/javascript"),
        "子目录里的模块入口按 JS 提供"
    );

    let (code, _, text) = get("/");
    assert_eq!(code, 200);
    assert!(text.contains("<!DOCTYPE"), "/ 应给 index.html");
    // 界面壳引用的每个 /assets/ 资源都要在表里：写错一个前缀就是白屏。
    let mut refs = 0;
    for piece in text.split("\"/assets/").skip(1) {
        let path = piece.split('"').next().unwrap_or("");
        refs += 1;
        assert!(
            web::assets::lookup(path).is_some(),
            "index.html 引用了表里没有的资源：/assets/{}",
            path
        );
    }
    assert!(refs > 0, "index.html 应至少引用一个 /assets/ 资源");

    for bad in [
        "/assets/nope.js",
        "/assets/smoke.cjs",
        "/assets/../Cargo.toml",
        "/assets/..%2FCargo.toml",
        "/assets/%2e%2e/Cargo.toml",
        "/assets/",
    ] {
        let (code, _, text) = get(bad);
        assert_eq!(code, 404, "{} 应为 404：{}", bad, text);
    }
}

/// 组件陈列页是开发工具：debug 构建嵌入，release 不嵌入。
/// 为什么钉：陈列页会随组件演进而过期，发行版不该带一份会漂移的展示页。
#[test]
fn dev_assets_follow_build_profile() {
    let has_dev = web::assets::ASSETS
        .iter()
        .any(|(p, _, _)| p.starts_with("dev/"));
    if cfg!(debug_assertions) {
        assert!(has_dev, "debug 构建应嵌入 dev/ 下的组件陈列页");
    } else {
        assert!(!has_dev, "release 构建不应嵌入 dev/ 下的开发资源");
    }
}

// ---------- 逐条路由：错误 / 空 / 边界 ----------
#[test]
fn every_api_route_reports_capability_failure_as_4xx() {
    let ops = fake_ops(Some("假入站面：一律失败"));
    for route in ROUTES {
        if route.capability == "静态资源"
            || route.id == "events"
            || route.id == "ws"
            || route.id == "setup.job"
            || route.id == "dirs"
        {
            continue; // 静态资源不碰能力；取消是即发即忘，不读状态
        }
        let (code, text) = call(&ops, route.method, &sample_url(route), sample_body(route));
        assert!(
            (400..500).contains(&code),
            "{} {} 能力失败时该回 4xx，实际 {}：{}",
            route.method,
            route.pattern,
            code,
            text
        );
        assert!(
            text.contains("error"),
            "{} {} 的错误体要带 error：{}",
            route.method,
            route.pattern,
            text
        );
        assert!(text.contains("假入站面"), "错误要如实传播：{}", text);
    }
}

#[test]
fn request_bodies_are_validated_before_anything_else() {
    let ops = fake_ops(None);
    for route in ROUTES {
        if !matches!(route.id, "action") {
            continue;
        }
        let (code, text) = call(&ops, route.method, &sample_url(route), "不是 JSON");
        assert_eq!(
            code, 400,
            "{} {} 坏 JSON 要回 400",
            route.method, route.pattern
        );
        assert!(text.contains("请求不是 JSON"), "{}", text);
    }
}

#[test]
fn session_action_boundaries_are_explicit() {
    let ops = fake_ops(None);
    // 不在目录里的路径：404（动作 id 的解释权归核心，传输层不猜）。
    assert_eq!(call(&ops, "POST", "/api/sessions/w1/乱来", "{}").0, 404);
    // 登记处路由已并入动作路由：这些老路径现在也不在目录里，同样是 404。
    assert_eq!(call(&ops, "POST", "/api/providers/p1/乱来", "{}").0, 404);
    assert_eq!(call(&ops, "POST", "/api/models/m1/乱来", "{}").0, 404);
    assert_eq!(call(&ops, "POST", "/api/agents/甲/乱来", "{}").0, 404);
    // 停止走动作路由：只要没在跑也回 {ok:true}（前端不看 state）。
    let (code, text) = call(
        &ops,
        "POST",
        "/api/commands/control_session",
        r#"{"session_id":"w1","action":"stop"}"#,
    );
    assert_eq!(code, 200);
    assert!(text.contains("\"ok\":true"), "{}", text);
}

// ---------- 逐条路由：成功形态 ----------
/// 事件台的 `sid` 过滤要**解百分号**：会话名常带中文（`<工作>--<agent>`，节点与讨论都用这个名字），
/// 不解回来就永远匹配不到任何事件——长轮询只能干等到超时，客户端拿到空批。
#[test]
fn events_sid_filter_decodes_percent_escapes() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    bus.seed_for_test("工作--甲");
    let ops = fake_ops_on(None, bus);
    // 「工作--甲」的 encodeURIComponent 结果（前端就是这么发的）。
    let encoded = "%E5%B7%A5%E4%BD%9C--%E7%94%B2";
    let (code, text) = call(
        &ops,
        "GET",
        &format!("/api/events?sid={}&since=0", encoded),
        "",
    );
    assert_eq!(code, 200, "{}", text);
    assert!(
        text.contains("工作--甲"),
        "编码过的 sid 要解回原文才能过滤到事件：{}",
        text
    );
}

/// 目的：发现接口与状态快照携带同一份 WS 地址与进程代次，前端重连据此重置游标。
#[test]
fn ws_discovery_and_state_carry_the_same_transport_generation() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    let ops = fake_ops_on(None, bus);
    let log: Arc<dyn crate::units::business::runtime::api::LogOps + Send + Sync> =
        Arc::new(super::doubles::NoopLogOps);
    let transport = web::WebTransport {
        ws_url: "ws://127.0.0.1:34567".to_string(),
        boot_id: "boot-a".to_string(),
    };
    let (code, _, text) =
        web::route_with_transport(&ops, &fence(), &log, "GET", "/api/ws", "", &transport);
    assert_eq!(code, 200, "{text}");
    let v: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(v["ws_url"], json!("ws://127.0.0.1:34567"));
    assert_eq!(v["boot_id"], json!("boot-a"));
    let (code, _, state) =
        web::route_with_transport(&ops, &fence(), &log, "GET", "/api/state", "", &transport);
    assert_eq!(code, 200, "{state}");
    let s: serde_json::Value = serde_json::from_str(&state).expect("JSON");
    assert_eq!(s["ws_url"], v["ws_url"]);
    assert_eq!(s["boot_id"], v["boot_id"]);
}

/// 目的：会话快照带工作树属性，不再下发工作台策略清单。
#[test]
fn state_carries_worktree_not_bench_policies() {
    let ops = fake_ops_on(None, crate::units::business::turn::turn::api::event_bus());
    let (code, text) = call(&ops, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    assert!(!text.contains("\"bench_policies\""), "{text}");
    assert!(!text.contains("\"workspace_policy\""), "{text}");
    assert!(text.contains("\"worktree\":true"), "{text}");
    let s: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(s["agent_tools"][0]["id"], json!("shell"), "{text}");
    assert_eq!(s["agent_tools"][0]["brief"], json!("执行命令"), "{text}");
}

/// 目的：状态快照持续暴露核心级 MCP 连接的待确认状态码 / pending 字段供前端显著提示，且不回显密钥。
#[test]
fn state_exposes_mcp_connection_approval_and_pending_fields() {
    let ops = fake_ops_on(None, crate::units::business::turn::turn::api::event_bus());
    let (code, text) = call(&ops, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    let s: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let c = &s["mcp_connections"][0];
    assert_eq!(c["id"], json!("pending-one"), "{}", text);
    assert_eq!(c["approval_code"], json!("pending"));
    assert_eq!(c["pending"], json!(true));
    assert_eq!(c["approval"], json!("待确认（发现变更）"));
    assert!(c.get("api_key").is_none(), "状态快照不得携带密钥：{}", text);
}

/// 目的：状态快照带工作区清单与受损历史条目（坏 meta 的会话不静默消失）。
#[test]
fn state_exposes_workspaces_and_damaged_history() {
    let ops = fake_ops_on(None, crate::units::business::turn::turn::api::event_bus());
    let (code, text) = call(&ops, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    let s: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(s["workspaces"].is_array(), "{}", text);
    assert_eq!(s["history_damaged"][0]["name"], json!("t1"), "{}", text);
    assert_eq!(
        s["history_damaged"][0]["path"],
        json!("t1/meta.yaml"),
        "{}",
        text
    );
    assert!(
        s["history_damaged"][0]["error"]
            .as_str()
            .is_some_and(|e| e.contains("unknown field")),
        "{}",
        text
    );
    assert_eq!(s["history"][0]["name"], json!("w1"), "{}", text);
}

#[test]
fn success_shapes_are_pinned_per_route() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    bus.seed_for_test("w1");
    let ops = fake_ops_on(None, bus);
    let cases: Vec<(&str, &str, &str, u16, &str)> = vec![
        ("GET", "/", "", 200, "<!DOCTYPE"),
        ("GET", "/assets/style.css", "", 200, "--"),
        ("GET", "/assets/app/main.js", "", 200, "boot"),
        ("GET", "/assets/md.js", "", 200, "function esc"),
        ("GET", "/assets/tokens.css", "", 200, "--color-bg"),
        ("GET", "/assets/ui.css", "", 200, ".btn"),
        ("GET", "/assets/app/ui/index.js", "", 200, "createUi"),
        ("GET", "/api/events?sid=&since=0", "", 200, "\"head\""),
        ("GET", "/api/ws", "", 200, "\"boot_id\""),
        ("GET", "/api/dirs?path=.", "", 200, "\"path\""),
        ("GET", "/api/state", "", 200, "\"modules\""),
        ("GET", "/api/session-state", "", 200, "\"history_version\""),
        ("GET", "/api/domain-state", "", 200, "\"modules_version\""),
        ("GET", "/api/modules/demo/config", "", 200, "\"groups\""),
        ("GET", "/api/residents/demo/svc", "", 200, "\"service\""),
        (
            "GET",
            "/api/mcp-connections/remote",
            "",
            200,
            "\"connection\"",
        ),
        (
            "POST",
            "/api/commands/session_create",
            r#"{"agent":"standard","sandbox":{"policy":"host"}}"#,
            200,
            "\"sid\"",
        ),
        (
            "POST",
            "/api/commands/send_message",
            r#"{"session_id":"w1","text":"你好"}"#,
            200,
            "\"head\"",
        ),
        (
            "POST",
            "/api/commands/edit_session",
            r#"{"session_id":"w1","agents":[],"sandbox":"host"}"#,
            200,
            "\"ok\"",
        ),
        (
            "POST",
            "/api/commands/upload_begin",
            r#"{"session_id":"w1","name":"a.txt","size":2}"#,
            200,
            "\"upload_id\"",
        ),
        (
            "POST",
            "/api/commands/upload_chunk",
            r#"{"upload_id":"u1","offset":0,"data_base64":"aGk="}"#,
            200,
            "\"received\"",
        ),
        (
            "POST",
            "/api/commands/upload_status",
            r#"{"upload_id":"u1"}"#,
            200,
            "\"received\"",
        ),
        (
            "POST",
            "/api/commands/upload_finish",
            r#"{"upload_id":"u1","overwrite":true}"#,
            200,
            "\"uploaded\"",
        ),
        (
            "POST",
            "/api/commands/upload_abort",
            r#"{"upload_id":"u1"}"#,
            200,
            "\"ok\"",
        ),
        ("GET", "/api/commands?sid=w1", "", 200, "\"commands\""),
        ("GET", "/api/sessions/w1/config", "", 200, "\"config\""),
        ("GET", "/api/sessions/w1/files", "", 200, "\"roots\""),
        // 登记处动作现在都走 /api/commands/{id}（上面已有成功用例盯着这条路由的形态）。
        ("GET", "/api/settings", "", 200, "\"settings\""),
        ("GET", "/api/guest-tools", "", 200, "\"available\""),
        (
            "POST",
            "/api/solomni-mini/install",
            r#"{"confirm":true}"#,
            200,
            "\"changed\"",
        ),
        (
            "POST",
            "/api/guest-tools/install",
            r#"{"confirm":true}"#,
            200,
            "\"changed\"",
        ),
        ("GET", "/api/tiers", "", 200, "\"tiers\""),
        // 带工作区 id 但工作区不存在：如实 404（替身的工作区表是空的）。
        ("GET", "/api/tiers?workspace=nope", "", 404, "\"error\""),
        ("GET", "/api/history", "", 200, "\"sessions\""),
        ("GET", "/api/history/w1", "", 200, "\"meta\""),
        ("POST", "/api/history/w1/delete", "", 200, "\"ok\""),
        ("GET", "/api/processes", "", 200, "\"procs\""),
        ("GET", "/api/setup/status", "", 200, "\"pending\""),
        ("GET", "/api/setup/plan?policy=vm", "", 200, "\"steps\""),
        ("GET", "/api/storage", "", 200, "\"report\""),
        ("GET", "/api/runtimes", "", 200, "\"packages\""),
        (
            "POST",
            "/api/runtimes/install",
            r#"{"source":"pkg","yes":false}"#,
            200,
            "\"status\"",
        ),
        (
            "POST",
            "/api/runtimes/remove",
            r#"{"id":"python","version":"1","yes":false}"#,
            200,
            "\"status\"",
        ),
        ("POST", "/api/storage/gc", "{}", 200, "\"report\""),
        (
            "POST",
            "/api/storage/clean",
            r#"{"kind":"build-cache","confirm":true}"#,
            200,
            "\"result\"",
        ),
        (
            "POST",
            "/api/setup/ensure",
            r#"{"policy":"vm"}"#,
            200,
            "\"steps\"",
        ),
        ("DELETE", "/api/setup/job", "", 200, "\"ok\""),
    ];
    for (method, url, body, want_code, needle) in &cases {
        let (code, text) = call(&ops, method, url, body);
        assert_eq!(
            code, *want_code,
            "{} {} 期望 {}，实际 {}：{}",
            method, url, want_code, code, text
        );
        if *needle != "--" {
            let shown: String = text.chars().take(300).collect();
            assert!(
                text.contains(needle),
                "{} {} 的响应里应有 {}：{}",
                method,
                url,
                needle,
                shown
            );
        }
    }
    // 每条目录里的路由都要有一条成功用例盯着（按形状比，不按具体参数值）。
    for route in ROUTES {
        let covered = cases
            .iter()
            .any(|(m, u, _, _, _)| *m == route.method && shape_matches(route.pattern, u));
        assert!(
            covered,
            "目录里的 {} {} 没有成功用例",
            route.method, route.pattern
        );
    }
}

/// 补齐入口的**取舍在后端**：plan 给出这个策略缺的那些，ensure 不点名时按它起作业。
/// 为什么钉：界面的"补齐"按钮不该自己去挑条目——挑错了就是把已装好的东西重下一遍（清单里的条目不跳过在位项）。
#[test]
fn setup_plan_lists_what_the_policy_needs_and_ensure_defaults_to_it() {
    let ops = fake_ops(None);
    let (code, text) = call(&ops, "GET", "/api/setup/plan?policy=vm", "");
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        v["steps"][0]["id"],
        json!("vm.virtiofsd.linux"),
        "plan 只列缺的那条：{}",
        text
    );
    // 预览：不点名 = 只挑缺的那条
    let (code, text) = call(&ops, "POST", "/api/setup/ensure", r#"{"policy":"vm"}"#);
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        v["steps"][0]["id"],
        json!("vm.virtiofsd.linux"),
        "预览只列要装的那条：{}",
        text
    );
    // 确认：起的就是那一条（显式点名 → 逐条失败硬报）
    let (code, text) = call(
        &ops,
        "POST",
        "/api/setup/ensure",
        r#"{"policy":"vm","confirm":true}"#,
    );
    assert_eq!(code, 200);
    let v: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        v["deps"],
        json!(["vm.virtiofsd.linux"]),
        "起作业的条目要落在缺的那条上：{}",
        text
    );
}

/// 传输**可中断**：中断判据一置位，服务器主循环立刻返回（"Ctrl+C 回 CLI"的机制在这里）。
#[test]
fn web_serve_returns_when_interrupted() {
    use std::time::{Duration, Instant};
    let ops = fake_ops(None);
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = Arc::clone(&stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        s2.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let r = web::serve_until(&ops, 0, &fence(), &|| stop.load(Ordering::SeqCst));
    assert!(r.is_ok(), "{:?}", r);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "收到中断要立刻返回，而不是阻塞到出错"
    );
}

/// CLI 的选项选择：序号与选项 id 原文都认——两者都是那张卡上**用户看得见**的东西。
#[test]
fn cli_picks_an_option_by_index_or_id() {
    use crate::units::business::transcript::api::DecisionCard;
    let card: DecisionCard = serde_json::from_value(json!({
        "id": "d1",
        "envelope": { "role": "tools", "name": "甲" },
        "message": { "title": "要不要执行？", "body": "", "detail": "" },
        "options": [
            { "id": "allow", "label": "放行这一次" },
            { "id": "deny", "label": "拒绝" },
        ],
    }))
    .expect("假卡形状");
    assert_eq!(
        crate::presentation::cli::pick_option(&card, "1").as_deref(),
        Some("allow")
    );
    assert_eq!(
        crate::presentation::cli::pick_option(&card, "deny").as_deref(),
        Some("deny")
    );
    assert_eq!(
        crate::presentation::cli::pick_option(&card, "9"),
        None,
        "卡上没有的不认"
    );
}
