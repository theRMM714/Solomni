//! 目的：核心级 MCP 连接登记处与密钥边界的行为用例（只经 residents / secrets / home 的入站面与 YAML 适配器）。
//! 管：连接配置往返与校验、密钥只在 vault / 不回显 / 留空保留、被引用拒绝删除、删除清 vault、id 与模块冲突、YAML 损坏 fail-closed。
//! 不管：协议握手（在 detail::mcp_connection）；生命周期与工具面（后续用例同文件覆盖）；管理面 UI（routes / web 用例）。
//! 联动：src/units/business/residents/service/connection.rs、detail/yaml_connections.rs、domain/connection.rs。

use super::prelude::*;
use crate::kernel::api::types::{Ask, AskOutcome};
use crate::kernel::ports::AskUser;
use crate::units::business::catalog::secrets::api::{SecretOps, SecretOwner};
use crate::units::business::residents::api::{
    ApprovalState, ConnectionDraft, Operation, ResidentOps, ServiceState,
};
use crate::units::business::residents::ports::{
    ConnectionAdapter, ConnectionLaunchSpec, ConnectionRefs, ConnectionStore, OperationsRefresh,
    ServiceInstance, ServiceTrustStore,
};
use std::sync::atomic::{AtomicBool, Ordering};

struct NoConnAdapter;

impl ConnectionAdapter for NoConnAdapter {
    fn start_connection(
        &self,
        _spec: &ConnectionLaunchSpec,
    ) -> Result<(Box<dyn ServiceInstance>, Vec<Operation>), String> {
        Err("测试不启动真实 MCP 连接".to_string())
    }
}

struct FakeRefs {
    users: Mutex<BTreeMap<String, Vec<String>>>,
}

impl FakeRefs {
    fn new() -> FakeRefs {
        FakeRefs {
            users: Mutex::new(BTreeMap::new()),
        }
    }
    fn set(&self, connection: &str, names: &[&str]) {
        self.users.lock().expect("锁").insert(
            connection.to_string(),
            names.iter().map(|n| n.to_string()).collect(),
        );
    }
}

impl ConnectionRefs for FakeRefs {
    fn agents_using(&self, connection: &str) -> Result<Vec<String>, String> {
        Ok(self
            .users
            .lock()
            .expect("锁")
            .get(connection)
            .cloned()
            .unwrap_or_default())
    }
}

type ServicePair = (
    Arc<dyn ResidentOps + Send + Sync>,
    Arc<dyn SecretOps + Send + Sync>,
);

fn service_with(
    mods: Vec<Module>,
    store: Arc<dyn ConnectionStore + Send + Sync>,
    refs: Arc<dyn ConnectionRefs + Send + Sync>,
) -> Result<ServicePair, String> {
    service_with_adapter(mods, store, refs, Arc::new(NoConnAdapter))
}

fn service_with_adapter(
    mods: Vec<Module>,
    store: Arc<dyn ConnectionStore + Send + Sync>,
    refs: Arc<dyn ConnectionRefs + Send + Sync>,
    adapter: Arc<dyn ConnectionAdapter + Send + Sync>,
) -> Result<ServicePair, String> {
    let modules = test_modules(Arc::new(VecSource(mods)));
    let secrets = crate::entry::assembly::secrets_with(
        Arc::clone(&modules),
        Arc::new(InMemorySecretStore::new()),
    )?;
    let trust = Arc::new(InMemoryServiceTrust::new());
    let fence = Arc::new(RecordingFence::new());
    let r = crate::entry::assembly::residents(vec![], modules, Arc::clone(&secrets), fence, trust)?;
    let r = r.with_connections(store, adapter, refs)?;
    Ok((Arc::new(r), secrets))
}

fn http_draft(id: &str, url: &str, api_key: &str) -> ConnectionDraft {
    ConnectionDraft {
        id: id.to_string(),
        transport: "http".to_string(),
        url: url.to_string(),
        command: String::new(),
        auth: "bearer".to_string(),
        header: String::new(),
        timeout_secs: None,
        enabled: None,
        api_key: api_key.to_string(),
    }
}

fn scratch_service(
    name: &str,
    mods: Vec<Module>,
    refs: Arc<FakeRefs>,
) -> (
    Arc<dyn ResidentOps + Send + Sync>,
    Arc<dyn SecretOps + Send + Sync>,
    PathBuf,
) {
    let root = crate::tests::scratch(name);
    let store = crate::tests::doubles::connection_store_from_root(&root);
    let (residents, secrets) = service_with(mods, store, refs).expect("装配连接登记处");
    (residents, secrets, root)
}

#[test]
pub(crate) fn connection_config_round_trips_and_key_never_lands_in_yaml() {
    let refs = Arc::new(FakeRefs::new());
    let (residents, secrets, root) = scratch_service("mcp-conn-registry", vec![], refs);
    residents
        .upsert_connection(
            residents.residents_version(),
            http_draft("remote", "https://mcp.example/rpc", "sk-very-secret"),
        )
        .expect("新建连接");
    let list = residents.connections().expect("连接清单");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "remote");
    assert_eq!(list[0].transport, "http");
    assert!(list[0].enabled);
    assert!(list[0].key_configured, "密钥已配置但值不回显");
    assert!(list[0].operations.is_empty(), "没有批准基线时暴露面为空");
    let json = list[0].to_json().to_string();
    assert!(!json.contains("sk-very-secret"), "视图不能含密钥：{}", json);
    let file = root.join("data").join(".home").join("mcp-connections.yaml");
    let text = std::fs::read_to_string(&file).expect("连接登记处落盘");
    assert!(text.contains("https://mcp.example/rpc"), "{}", text);
    assert!(
        !text.contains("sk-very-secret"),
        "YAML 不能含密钥：{}",
        text
    );
    assert!(
        !text.contains("api_key"),
        "YAML 不写 api_key 字段：{}",
        text
    );
    assert_eq!(
        secrets.connection_key("remote").expect("读密钥"),
        Some("sk-very-secret".to_string())
    );
    // 更新：api_key 留空保留原密钥，并改 url。
    let mut update = http_draft("remote", "https://mcp2.example/rpc", "");
    update.timeout_secs = Some(30);
    residents
        .upsert_connection(residents.residents_version(), update)
        .expect("更新连接");
    let list = residents.connections().expect("连接清单");
    assert_eq!(list[0].target, "https://mcp2.example/rpc");
    assert!(list[0].key_configured, "留空保留原密钥");
    assert_eq!(
        secrets.connection_key("remote").expect("读密钥"),
        Some("sk-very-secret".to_string())
    );
    let reloaded_store = crate::tests::doubles::connection_store_from_root(&root);
    let reloaded = reloaded_store.load().expect("重新加载");
    assert_eq!(reloaded["remote"].timeout_secs, 30);
    assert_eq!(reloaded["remote"].url, "https://mcp2.example/rpc");
    // 新连接带认证但没给密钥 = 拒绝，且不落配置。
    let err = residents
        .upsert_connection(
            residents.residents_version(),
            http_draft("nokey", "https://x.example/rpc", ""),
        )
        .expect_err("缺少 API key 要拒绝");
    assert!(err.contains("API key"), "{}", err);
    assert_eq!(residents.connections().expect("清单").len(), 1);
}

/// 目的：管理面编辑回填所需的非秘密配置字段（auth / header / timeout）在列表与详情视图里一致，密钥仍只在 vault。
#[test]
pub(crate) fn connection_view_and_detail_expose_non_secret_config_for_management() {
    let (residents, secrets, _root) =
        scratch_service("mcp-conn-view", Vec::new(), Arc::new(FakeRefs::new()));
    let mut draft = http_draft("remote", "https://mcp.example/rpc", "sk-very-secret");
    draft.auth = "header".to_string();
    draft.header = "X-Api-Key".to_string();
    draft.timeout_secs = Some(45);
    residents
        .upsert_connection(residents.residents_version(), draft)
        .expect("登记连接");
    let view = residents
        .connections()
        .expect("连接清单")
        .into_iter()
        .find(|v| v.id == "remote")
        .expect("清单里应有 remote");
    assert_eq!(view.auth, "header");
    assert_eq!(view.header, "X-Api-Key");
    assert_eq!(view.timeout_secs, 45);
    let summary = view.to_json();
    assert_eq!(summary["auth"], "header");
    assert_eq!(summary["header"], "X-Api-Key");
    assert_eq!(summary["timeout_secs"], 45);
    assert_eq!(summary["key_configured"], true);
    assert_eq!(summary["approval_code"], "unconfirmed");
    assert_eq!(summary["pending"], true);
    assert!(summary.get("api_key").is_none(), "列表不得回显密钥");
    let detail = residents.connection_detail("remote").expect("连接详情");
    assert_eq!(detail.auth, "header");
    assert_eq!(detail.header, "X-Api-Key");
    assert_eq!(detail.timeout_secs, 45);
    let detail_json = detail.to_json();
    assert_eq!(detail_json["approval_code"], "unconfirmed");
    assert_eq!(detail_json["pending"], true);
    assert!(detail_json.get("api_key").is_none(), "详情不得回显密钥");
    assert_eq!(
        secrets.connection_key("remote").expect("读密钥"),
        Some("sk-very-secret".to_string())
    );
}
#[test]
pub(crate) fn connection_validation_rejects_bad_shapes_and_module_id_collision() {
    let refs = Arc::new(FakeRefs::new());
    let (residents, _, _) = scratch_service("mcp-conn-validation", vec![module_of("demo")], refs);
    let err = residents
        .upsert_connection(
            residents.residents_version(),
            http_draft("demo", "https://x.example/rpc", "k"),
        )
        .expect_err("id 不能和模块冲突");
    assert!(err.contains("模块占用"), "{}", err);
    let mut bad = http_draft("remote", "ftp://x", "k");
    bad.id = "a.b".to_string();
    assert!(
        residents
            .upsert_connection(residents.residents_version(), bad)
            .is_err(),
        "id 不能含点"
    );
    let mut bad = http_draft("remote", "ftp://x.example/rpc", "k");
    assert!(
        residents
            .upsert_connection(residents.residents_version(), bad.clone())
            .is_err(),
        "url 方案不合法"
    );
    bad.url = "https://x.example/rpc".to_string();
    bad.transport = "grpc".to_string();
    assert!(
        residents
            .upsert_connection(residents.residents_version(), bad)
            .is_err(),
        "未知 transport"
    );
    let mut stdio = ConnectionDraft {
        id: "local".to_string(),
        transport: "stdio".to_string(),
        command: "python server.py".to_string(),
        auth: "none".to_string(),
        ..Default::default()
    };
    residents
        .upsert_connection(residents.residents_version(), stdio.clone())
        .expect("合法 stdio");
    stdio.id = "local2".to_string();
    stdio.auth = "bearer".to_string();
    stdio.api_key = "k".to_string();
    assert!(
        residents
            .upsert_connection(residents.residents_version(), stdio)
            .is_err(),
        "stdio 不支持 header 鉴权"
    );
}

#[test]
pub(crate) fn referenced_connection_cannot_be_removed_and_remove_clears_key() {
    let refs = Arc::new(FakeRefs::new());
    let (residents, secrets, _) = scratch_service("mcp-conn-remove", vec![], refs.clone());
    residents
        .upsert_connection(
            residents.residents_version(),
            http_draft("remote", "https://mcp.example/rpc", "sk-remove-me"),
        )
        .expect("新建连接");
    refs.set("remote", &["助手", "reviewer"]);
    let err = residents
        .remove_connection(residents.residents_version(), "remote")
        .expect_err("被引用时拒绝删除");
    assert!(err.contains("助手") && err.contains("reviewer"), "{}", err);
    assert_eq!(residents.connections().expect("清单").len(), 1);
    assert_eq!(
        secrets.connection_key("remote").expect("读密钥"),
        Some("sk-remove-me".to_string())
    );
    refs.set("remote", &[]);
    assert!(
        residents
            .remove_connection(residents.residents_version(), "remote")
            .expect("引用清空后可删")
    );
    assert!(residents.connections().expect("清单").is_empty());
    assert_eq!(secrets.connection_key("remote").expect("读密钥"), None);
    assert!(
        !residents
            .remove_connection(residents.residents_version(), "remote")
            .expect("重复删除幂等")
    );
}

#[test]
pub(crate) fn connection_yaml_rejects_unknown_fields_and_damage() {
    let root = crate::tests::scratch("mcp-conn-yaml-bad");
    let store = crate::tests::doubles::connection_store_from_root(&root);
    let dir = root.join("data").join(".home");
    std::fs::create_dir_all(&dir).expect("建目录");
    let path = dir.join("mcp-connections.yaml");
    std::fs::write(
        &path,
        "connections:\n  remote:\n    transport: http\n    url: https://x.example/rpc\n    api_key: should-not-be-stored\n",
    )
    .expect("写非法连接文档");
    let err = store.load().expect_err("出现 api_key 必须拒收");
    assert!(err.contains("mcp-connections.yaml 非法"), "{}", err);
    std::fs::write(&path, "connections: [oops").expect("写损坏 YAML");
    let err = store.load().expect_err("损坏 YAML 必须报错");
    assert!(err.contains("mcp-connections.yaml 非法"), "{}", err);
    std::fs::write(
        &path,
        "connections:\n  bad:\n    transport: http\n    url: ftp://x\n",
    )
    .expect("写非法配置");
    let err = store.load().expect_err("配置非法要 fail-closed");
    assert!(err.contains("配置非法"), "{}", err);
}

#[test]
pub(crate) fn secrets_owner_connection_key_round_trips_redacts_and_clears() {
    let modules = test_modules(Arc::new(VecSource(vec![])));
    let secrets =
        crate::entry::assembly::secrets_with(modules, Arc::new(InMemorySecretStore::new()))
            .expect("装隐秘字段");
    let owner = SecretOwner::Connection("remote".to_string());
    assert_eq!(owner.kind(), "connection");
    secrets.set(&owner, "api_key", "sk-conn-123").expect("置值");
    assert!(
        secrets.set(&owner, "other", "x").is_err(),
        "连接只有 api_key 字段"
    );
    assert!(secrets.connection_configured("remote"));
    assert_eq!(
        secrets.connection_key("remote").expect("读密钥"),
        Some("sk-conn-123".to_string())
    );
    let redacted = secrets
        .redact_connection("remote", "server said sk-conn-123 failed")
        .expect("脱敏");
    assert!(!redacted.contains("sk-conn-123"), "{}", redacted);
    secrets.clear_connection_key("remote").expect("清值");
    assert!(!secrets.connection_configured("remote"));
    assert_eq!(secrets.connection_key("remote").expect("读密钥"), None);
}

// ---------- 生命周期与操作信任（脚本化连接适配器） ----------
// 目的：脚本化的连接实例：操作清单可变、刷新可失败、进程可判死；调用现场可观察。
struct ScriptConn {
    ops: Mutex<Vec<Operation>>,
    calls: Mutex<Vec<String>>,
    dirty: AtomicBool,
    fail_refresh: AtomicBool,
    alive: AtomicBool,
    start_error: Mutex<Option<String>>,
    call_output: Mutex<String>,
    call_error: Mutex<Option<String>>,
}

impl ScriptConn {
    fn new(ops: Vec<Operation>) -> Arc<ScriptConn> {
        Arc::new(ScriptConn {
            ops: Mutex::new(ops),
            calls: Mutex::new(Vec::new()),
            dirty: AtomicBool::new(false),
            fail_refresh: AtomicBool::new(false),
            alive: AtomicBool::new(true),
            start_error: Mutex::new(None),
            call_output: Mutex::new("ok".to_string()),
            call_error: Mutex::new(None),
        })
    }
    fn set_ops(&self, ops: Vec<Operation>) {
        *self.ops.lock().expect("锁") = ops;
        self.dirty.store(true, Ordering::SeqCst);
    }
    fn fail_refresh_once(&self) {
        self.fail_refresh.store(true, Ordering::SeqCst);
    }
    fn die(&self) {
        self.alive.store(false, Ordering::SeqCst);
    }
    fn fail_start(&self, why: &str) {
        *self.start_error.lock().expect("锁") = Some(why.to_string());
    }
    fn set_output(&self, text: &str) {
        *self.call_output.lock().expect("锁") = text.to_string();
    }
    fn fail_call(&self, why: &str) {
        *self.call_error.lock().expect("锁") = Some(why.to_string());
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("锁").clone()
    }
}

struct ScriptInstance {
    owner: Arc<ScriptConn>,
}

impl ServiceInstance for ScriptInstance {
    fn call(&mut self, op: &str, _args: &serde_json::Value) -> Result<String, String> {
        self.owner
            .calls
            .lock()
            .expect("锁")
            .push(format!("call:{}", op));
        if let Some(why) = self.owner.call_error.lock().expect("锁").clone() {
            return Err(why);
        }
        Ok(self.owner.call_output.lock().expect("锁").clone())
    }
    fn stop(&mut self) {
        self.owner
            .calls
            .lock()
            .expect("锁")
            .push("stop".to_string());
    }
    fn is_alive(&self) -> bool {
        self.owner.alive.load(Ordering::SeqCst)
    }
    fn take_refreshed_operations(&mut self) -> OperationsRefresh {
        if self.owner.fail_refresh.swap(false, Ordering::SeqCst) {
            return OperationsRefresh::Failed("临时刷新失败".to_string());
        }
        if self.owner.dirty.swap(false, Ordering::SeqCst) {
            return OperationsRefresh::Refreshed(self.owner.ops.lock().expect("锁").clone());
        }
        OperationsRefresh::NoChange
    }
}

struct ScriptConnAdapter(Arc<ScriptConn>);

impl ConnectionAdapter for ScriptConnAdapter {
    fn start_connection(
        &self,
        spec: &ConnectionLaunchSpec,
    ) -> Result<(Box<dyn ServiceInstance>, Vec<Operation>), String> {
        if let Some(why) = self.0.start_error.lock().expect("锁").clone() {
            return Err(why);
        }
        self.0
            .calls
            .lock()
            .expect("锁")
            .push(format!("start:{}", spec.id));
        let ops = self.0.ops.lock().expect("锁").clone();
        Ok((
            Box::new(ScriptInstance {
                owner: Arc::clone(&self.0),
            }),
            ops,
        ))
    }
}

struct PickAsk {
    pick: &'static str,
    seen: Mutex<Vec<String>>,
}

impl PickAsk {
    fn new(pick: &'static str) -> PickAsk {
        PickAsk {
            pick,
            seen: Mutex::new(Vec::new()),
        }
    }
    fn seen(&self) -> Vec<String> {
        self.seen.lock().expect("锁").clone()
    }
}

impl AskUser for PickAsk {
    fn halt(&self, _why: &str) {}
    fn ask(&self, ask: &Ask) -> AskOutcome {
        self.seen.lock().expect("锁").push(ask.title.clone());
        AskOutcome::Chosen(self.pick.to_string())
    }
}

struct ChangingAsk {
    conn: Arc<ScriptConn>,
    next: Vec<Operation>,
    seen: Mutex<usize>,
}

impl AskUser for ChangingAsk {
    fn halt(&self, _why: &str) {}
    fn ask(&self, _ask: &Ask) -> AskOutcome {
        let mut seen = self.seen.lock().expect("锁");
        *seen += 1;
        if *seen == 1 {
            self.conn.set_ops(self.next.clone());
        }
        AskOutcome::Chosen("accept".to_string())
    }
}

fn echo_op(description: &str) -> Operation {
    Operation {
        name: "echo".to_string(),
        description: description.to_string(),
        parameters: Some(
            serde_json::json!({"type":"object","properties":{"x":{"type":"integer"}}}),
        ),
    }
}

fn lifecycle_harness(
    name: &str,
    ops: Vec<Operation>,
) -> (
    Arc<dyn ResidentOps + Send + Sync>,
    Arc<ScriptConn>,
    Arc<dyn SecretOps + Send + Sync>,
) {
    let conn = ScriptConn::new(ops);
    let refs = Arc::new(FakeRefs::new());
    let root = crate::tests::scratch(name);
    let store = crate::tests::doubles::connection_store_from_root(&root);
    let adapter: Arc<dyn ConnectionAdapter + Send + Sync> =
        Arc::new(ScriptConnAdapter(Arc::clone(&conn)));
    let (residents, secrets) =
        service_with_adapter(vec![], store, refs, adapter).expect("装配连接登记处");
    residents
        .upsert_connection(
            residents.residents_version(),
            http_draft("remote", "https://mcp.example/rpc", "sk-live-key"),
        )
        .expect("登记连接");
    (residents, conn, secrets)
}

#[test]
pub(crate) fn connection_start_requires_approval_then_allows_redacted_calls() {
    let (residents, conn, secrets) =
        lifecycle_harness("mcp-conn-lifecycle-approve", vec![echo_op("旧")]);
    let ops = residents.connection_start("remote", "L1").expect("启动");
    assert_eq!(ops.len(), 1);
    assert!(conn.calls().iter().any(|c| c == "start:remote"));
    let view = residents
        .connections()
        .expect("清单")
        .pop()
        .expect("有一条");
    assert_eq!(view.state, ServiceState::Ready);
    assert!(view.operations.is_empty(), "未批准发现不进暴露面");
    assert_eq!(view.approval, ApprovalState::Unconfirmed);
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect_err("无基线要拒绝");
    assert!(err.contains("待用户确认"), "{}", err);
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(detail.discovered.len(), 1);
    assert!(detail.approved.is_empty());
    assert_eq!(detail.approval, ApprovalState::Unconfirmed);
    let _ = detail.to_json();
    let approved = residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("确认基线");
    assert_eq!(approved.approval, ApprovalState::Confirmed);
    assert_eq!(approved.approved.len(), 1);
    assert_eq!(approved.approved[0].operation.name, "echo");
    let view = residents
        .connections()
        .expect("清单")
        .pop()
        .expect("有一条");
    assert_eq!(view.operations.len(), 1, "批准后暴露面出现");
    assert_eq!(view.approval, ApprovalState::Confirmed);
    conn.set_output("echo sk-live-key");
    let receipt = residents
        .connection_call("remote", "echo", &serde_json::json!({"x":1}), None)
        .expect("批准后调用");
    assert!(receipt.ok);
    assert!(
        receipt.output.contains("***"),
        "回执要脱敏：{}",
        receipt.output
    );
    assert!(
        !receipt.output.contains("sk-live-key"),
        "{}",
        receipt.output
    );
    assert!(secrets.connection_key("remote").expect("读密钥").is_some());
    conn.fail_call("工具执行失败 sk-live-key");
    let failed = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect("适配器错误仍是工具回执");
    assert!(!failed.ok, "失败要标 ok=false");
    assert!(
        failed.output.contains("工具执行失败") && !failed.output.contains("sk-live-key"),
        "错误回执也要脱敏：{}",
        failed.output
    );
}

#[test]
pub(crate) fn connection_change_asks_and_keeps_old_or_accepts_new_baseline() {
    let (residents, conn, _) = lifecycle_harness("mcp-conn-lifecycle-ask", vec![echo_op("旧")]);
    residents.connection_start("remote", "L1").expect("启动");
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("首次确认");
    // 定义变更：用户选保留旧清单 -> 拒绝候选并落盘，同一候选不再弹卡。
    conn.set_ops(vec![echo_op("新")]);
    let keep = PickAsk::new("keep_old");
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), Some(&keep))
        .expect_err("保留旧清单时受影响的工具不可用");
    assert!(err.contains("保留旧清单"), "{}", err);
    assert_eq!(keep.seen().len(), 1, "应弹一次差异卡：{:?}", keep.seen());
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(detail.rejected.len(), 1, "拒绝摘要要记住");
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), Some(&keep))
        .expect_err("同一候选不再询问且仍拒绝");
    assert!(err.contains("保留旧清单"), "{}", err);
    assert_eq!(keep.seen().len(), 1, "同一候选不应再弹卡");
    // 再变一次：用户选确认新定义 -> 写新基线并继续执行本次调用。
    conn.set_ops(vec![echo_op("又新")]);
    let accept = PickAsk::new("accept");
    let receipt = residents
        .connection_call("remote", "echo", &serde_json::json!({}), Some(&accept))
        .expect("确认新定义后放行");
    assert!(receipt.ok);
    assert_eq!(accept.seen().len(), 1);
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(detail.approved[0].operation.description, "又新");
    assert_eq!(detail.approval, ApprovalState::Confirmed);
}

#[test]
pub(crate) fn connection_stale_ask_answer_is_not_written_back() {
    let (residents, conn, _) = lifecycle_harness("mcp-conn-lifecycle-stale", vec![echo_op("旧")]);
    residents.connection_start("remote", "L1").expect("启动");
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("首次确认");
    conn.set_ops(vec![echo_op("候选一")]);
    let ask = ChangingAsk {
        conn: Arc::clone(&conn),
        next: vec![echo_op("候选二")],
        seen: Mutex::new(0),
    };
    let receipt = residents
        .connection_call("remote", "echo", &serde_json::json!({}), Some(&ask))
        .expect("候选变化后重新询问并批准当前候选");
    assert!(receipt.ok);
    assert_eq!(
        *ask.seen.lock().expect("锁"),
        2,
        "旧答案不写回，重新问新候选"
    );
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(detail.approved[0].operation.description, "候选二");
}

#[test]
pub(crate) fn connection_refresh_failure_freezes_until_valid_refresh() {
    let (residents, conn, _) = lifecycle_harness("mcp-conn-lifecycle-refresh", vec![echo_op("旧")]);
    residents.connection_start("remote", "L1").expect("启动");
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("确认");
    conn.fail_refresh_once();
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect_err("刷新失败要冻结");
    assert!(err.contains("刷新验证失败"), "{}", err);
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert!(view.refresh_problem.is_some());
    let detail = residents.connection_detail("remote").expect("详情");
    assert!(detail.refresh_problem.is_some());
    // 成功重列后解除冻结并恢复调用。
    conn.set_ops(vec![echo_op("旧")]);
    let receipt = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect("恢复后调用");
    assert!(receipt.ok);
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert!(view.refresh_problem.is_none());
}

#[test]
pub(crate) fn connection_crash_marks_failed_and_lease_reaps_running_and_failed() {
    let (residents, conn, _) = lifecycle_harness("mcp-conn-lifecycle-reap", vec![echo_op("旧")]);
    residents.connection_start("remote", "L1").expect("启动");
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("确认");
    conn.die();
    let _ = residents.connection_call("remote", "echo", &serde_json::json!({}), None);
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert!(
        matches!(view.state, ServiceState::Failed(_)),
        "{:?}",
        view.state
    );
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect_err("崩溃后调用要拒绝");
    assert!(err.contains("不可用"), "{}", err);
    residents.reap("L1").expect("按租约回收失败态");
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(view.state, ServiceState::Stopped);
    // 重新拉起后按会话租约回收运行中实例（调用停止并释放围栏）。
    conn.alive.store(true, Ordering::SeqCst);
    residents
        .connection_start("remote", "L2")
        .expect("再次启动");
    residents.reap("L2").expect("按租约回收运行中");
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(view.state, ServiceState::Stopped);
    assert!(conn.calls().iter().any(|c| c == "stop"), "回收要停实例");
}

#[test]
pub(crate) fn connection_enable_disable_start_enabled_and_upsert_stop_running() {
    let (residents, conn, _) = lifecycle_harness("mcp-conn-lifecycle-toggle", vec![echo_op("旧")]);
    residents.connection_start("remote", "L1").expect("启动");
    residents
        .set_connection_enabled(residents.residents_version(), "remote", false)
        .expect("停用");
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(view.state, ServiceState::Disabled);
    let err = residents
        .connection_start("remote", "L1")
        .expect_err("停用后不能启动");
    assert!(err.contains("未启用"), "{}", err);
    residents
        .set_connection_enabled(residents.residents_version(), "remote", true)
        .expect("启用");
    let lines = residents.start_enabled();
    assert!(
        lines.iter().any(|l| l.contains("[MCP 连接] 已拉起 remote")),
        "{:?}",
        lines
    );
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(view.state, ServiceState::Ready);
    residents.connection_stop("remote").expect("停止");
    assert_eq!(
        residents
            .connections()
            .expect("清单")
            .pop()
            .expect("一条")
            .state,
        ServiceState::Stopped
    );
    residents.connection_start("remote", "L1").expect("再启动");
    // 更新定义只发布新快照，不自动停/重启运行实例；视图标记待显式重启，旧实例的调用被拒。
    let stops_before = conn.calls().iter().filter(|c| *c == "stop").count();
    let mut update = http_draft("remote", "https://mcp2.example/rpc", "");
    update.timeout_secs = Some(30);
    residents
        .upsert_connection(residents.residents_version(), update)
        .expect("更新");
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(
        view.state,
        ServiceState::Ready,
        "外部/定义变化不得自动停服务实例"
    );
    assert!(view.definition_changed, "视图必须标记定义变化待应用");
    assert_eq!(
        conn.calls().iter().filter(|c| *c == "stop").count(),
        stops_before
    );
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect_err("旧定义实例调用须拒绝");
    assert!(err.contains("定义已变更"), "{}", err);
    residents
        .connection_start("remote", "L1")
        .expect("显式重启应用新定义");
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(view.state, ServiceState::Ready);
    assert!(!view.definition_changed);
    assert_eq!(view.timeout_secs, 30);
    assert!(
        conn.calls().iter().filter(|c| *c == "stop").count() > stops_before,
        "显式重连替换旧实例"
    );
}

#[test]
pub(crate) fn connection_start_failure_and_forget_connection_trust() {
    let (residents, conn, _) = lifecycle_harness("mcp-conn-lifecycle-fail", vec![echo_op("旧")]);
    conn.fail_start("服务未安装");
    let err = residents
        .connection_start("remote", "L1")
        .expect_err("启动失败要报原因");
    assert!(err.contains("服务未安装"), "{}", err);
    assert_eq!(
        residents
            .connections()
            .expect("清单")
            .pop()
            .expect("一条")
            .state,
        ServiceState::Stopped
    );
    *conn.start_error.lock().expect("锁") = None;
    residents
        .connection_start("remote", "L1")
        .expect("恢复后启动");
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("确认");
    residents
        .forget_connection(residents.residents_version(), "remote")
        .expect("清连接信任记录");
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert!(view.operations.is_empty(), "清掉基线后暴露面为空");
    assert_eq!(view.approval, ApprovalState::Unconfirmed);
}

#[test]
pub(crate) fn connection_tools_enter_face_only_after_baseline_approval() {
    let (residents, _conn, _) = lifecycle_harness("mcp-conn-face", vec![echo_op("回显")]);
    residents.connection_start("remote", "L1").expect("启动");
    let prompt = test_prompts();
    let book = crate::presentation::cli::catalog::command_book().expect("命令簿可构建");
    let bench = test_sandbox("甲", &[]);
    let params = serde_json::Value::Null;
    let face_of = |connections: &[String]| {
        crate::units::business::agentloop::api::assemble(
            crate::units::business::agentloop::api::FaceInput {
                workspace_name: Some(bench.work_name.as_str()),
                mode_tools: &[],
                injected_tools: &[],
                modules: &[],
                connections,
                commands: book,
                bench: &bench,
                prompt: &prompt,
                residents: residents.as_ref(),
                policy: None,
                workspace_params: &params,
            },
        )
    };
    let ids = vec!["remote".to_string()];
    let before = face_of(&ids);
    assert!(
        before.allowed.is_empty(),
        "未批准基线不得暴露连接工具：{:?}",
        before.allowed
    );
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("确认");
    let after = face_of(&ids);
    assert!(
        after.allowed.contains(&"remote.echo".to_string()),
        "批准后出现 <连接>.<工具>：{:?}",
        after.allowed
    );
    let mt = after.modules.get("remote").expect("连接工具表");
    assert!(mt.connection, "合成工具组要标成连接");
    assert!(
        mt.services
            .get("echo")
            .is_some_and(|op| op.connection && op.service == "remote")
    );
    assert!(
        after
            .catalog
            .iter()
            .any(|t| t.id == "remote.echo" && t.group == "MCP 连接 remote")
    );
    // 没有连接的 agent 看不到它。
    let none = face_of(&[]);
    assert!(none.allowed.is_empty(), "连接成员不进别人的面");
}

// ---------- S7：常驻服务信任 / MCP 连接定义快照化与外部修改安全性 ----------
use crate::entry::assembly::home_docs;
use crate::units::resource::home::api::{Doc, Home};

type YamlHarness = (
    Arc<dyn ResidentOps + Send + Sync>,
    Arc<ScriptConn>,
    Arc<dyn SecretOps + Send + Sync>,
    Arc<dyn Home>,
);

fn yaml_residents_harness(name: &str, ops: Vec<Operation>) -> YamlHarness {
    let conn = ScriptConn::new(ops);
    let root = crate::tests::scratch(name);
    let home: Arc<dyn Home> = home_docs(&root);
    let modules = test_modules(Arc::new(VecSource(vec![])));
    let secrets = crate::entry::assembly::secrets_with(
        Arc::clone(&modules),
        Arc::new(InMemorySecretStore::new()),
    )
    .expect("装密钥面");
    let trust = yaml_service_trust_store(Arc::clone(&home));
    let fence = Arc::new(RecordingFence::new());
    let r = crate::entry::assembly::residents(vec![], modules, Arc::clone(&secrets), fence, trust)
        .expect("装常驻服务");
    let adapter: Arc<dyn ConnectionAdapter + Send + Sync> =
        Arc::new(ScriptConnAdapter(Arc::clone(&conn)));
    let refs = Arc::new(FakeRefs::new());
    let r = r
        .with_connections(yaml_connections_store(Arc::clone(&home)), adapter, refs)
        .expect("装连接登记处");
    let r = with_fast_residents_timing(r).expect("测试节拍");
    let residents: Arc<dyn ResidentOps + Send + Sync> = Arc::new(r);
    residents
        .upsert_connection(
            residents.residents_version(),
            http_draft("remote", "https://mcp.example/rpc", "sk-live-key"),
        )
        .expect("登记连接");
    (residents, conn, secrets, home)
}

fn wait_until(mut check: impl FnMut() -> bool) {
    for _ in 0..150 {
        if check() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("等待定义快照收敛超时");
}

#[test]
pub(crate) fn external_connection_definition_change_converges_and_stale_write_conflicts() {
    let (residents, _conn, _secrets, home) =
        yaml_residents_harness("mcp-conn-external-valid", vec![echo_op("旧")]);
    let old_version = residents.residents_version();
    let before = home
        .read(Doc::McpConnections)
        .expect("读登记")
        .expect("已有登记");
    let edited = before.replace("https://mcp.example/rpc", "https://external.example/rpc");
    assert_ne!(before, edited);
    home.write(Doc::McpConnections, &edited)
        .expect("外部写登记");
    // 即使 watcher 尚未吸收，过期版本写也要先从权威盘面发布新快照再报冲突。
    let err = residents
        .set_connection_enabled(old_version, "remote", false)
        .expect_err("旧版本写必须拒绝");
    assert!(err.contains("[version_conflict]"), "{}", err);
    assert!(residents.residents_version() > old_version);
    let state = residents.residents_state().expect("定义状态视图");
    assert!(state.version > old_version, "版本随外部变化推进");
    assert!(state.error.is_none());
    assert!(state.services.is_empty());
    let view = state.connections.first().expect("一条").clone();
    assert_eq!(
        view.target, "https://external.example/rpc",
        "外部合法修改收敛到视图"
    );
    assert!(view.enabled, "冲突写不得覆盖外部修改");
    let file = home
        .read(Doc::McpConnections)
        .expect("读登记")
        .expect("仍在");
    assert_eq!(file, edited);
    // 外部再次合法修改：过期版本仍被权威盘面拒绝。
    let v = residents.residents_version();
    let next_version = v;
    let edited2 = edited.replace(
        "https://external.example/rpc",
        "https://external2.example/rpc",
    );
    home.write(Doc::McpConnections, &edited2)
        .expect("再次外部写");
    let err = residents
        .set_connection_enabled(next_version, "remote", false)
        .expect_err("外部变化后旧版本必须冲突");
    assert!(err.contains("[version_conflict]"), "{}", err);
    assert!(residents.residents_version() > v);
}

#[test]
pub(crate) fn external_invalid_definitions_keep_last_good_block_writes_and_recover() {
    let (residents, _conn, _secrets, home) =
        yaml_residents_harness("mcp-conn-external-invalid", vec![echo_op("旧")]);
    let base = residents.residents_version();
    let broken = "connections: [oops".to_string();
    home.write(Doc::McpConnections, &broken)
        .expect("外部写坏文件");
    wait_until(|| residents.residents_error().is_some());
    assert!(residents.residents_version() > base, "错误态进入新快照版本");
    assert!(
        residents
            .residents_error()
            .unwrap_or_default()
            .contains("mcp-connections.yaml")
    );
    let state = residents.residents_state().expect("错误态定义状态视图");
    assert!(
        state
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("mcp-connections.yaml"),
        "错误与版本 / 数据同快照返回"
    );
    assert!(state.version > base);
    assert_eq!(state.connections.len(), 1, "非法外部内容不得清空 last-good");
    assert_eq!(state.connections[0].target, "https://mcp.example/rpc");
    assert!(state.services.is_empty());
    let err = residents
        .set_connection_enabled(residents.residents_version(), "remote", false)
        .expect_err("错误态写入口必须停写");
    assert!(err.contains("非法") || err.contains("拒绝写入"), "{}", err);
    assert_eq!(
        home.read(Doc::McpConnections)
            .expect("读登记")
            .expect("仍在"),
        broken,
        "错误态不得覆盖外部文件"
    );
    // 修复：写入合法新内容，稳定窗口后自动清错并推进版本。
    let fixed = before_valid_connection_yaml("https://recovered.example/rpc");
    let bad_version = residents.residents_version();
    home.write(Doc::McpConnections, &fixed).expect("写修复文件");
    wait_until(|| {
        residents.residents_error().is_none() && residents.residents_version() > bad_version
    });
    let view = residents.connections().expect("清单").pop().expect("一条");
    assert_eq!(view.target, "https://recovered.example/rpc");
}

fn before_valid_connection_yaml(url: &str) -> String {
    format!(
        "connections:\n  remote:\n    enabled: true\n    transport: http\n    url: {url}\n    command: ''\n    auth: bearer\n    header: ''\n    timeout_secs: 60\n"
    )
}

#[test]
pub(crate) fn external_definition_change_does_not_restart_running_connection_until_explicit_start()
{
    let (residents, conn, _secrets, home) =
        yaml_residents_harness("mcp-conn-external-running", vec![echo_op("旧")]);
    residents.connection_start("remote", "L1").expect("启动");
    residents
        .connection_approve_operations(residents.residents_version(), "remote")
        .expect("确认工具基线");
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(detail.state, ServiceState::Ready);
    assert!(!detail.definition_changed);
    let stops_before = conn.calls().iter().filter(|c| *c == "stop").count();
    let base = residents.residents_version();
    let outside = before_valid_connection_yaml("https://changed.example/rpc");
    home.write(Doc::McpConnections, &outside)
        .expect("外部改定义");
    wait_until(|| residents.residents_version() > base);
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(
        detail.state,
        ServiceState::Ready,
        "外部定义变化不得自动停运行实例"
    );
    assert!(detail.definition_changed, "视图标记待应用");
    assert!(detail.reason.contains("定义已变更"), "{}", detail.reason);
    let version_before_confirm = residents.residents_version();
    let err = residents
        .connection_approve_operations(version_before_confirm, "remote")
        .expect_err("旧运行实例不得确认新定义");
    assert!(err.contains("定义已变更"), "{}", err);
    let err = residents
        .connection_keep_old_operations(version_before_confirm, "remote")
        .expect_err("旧运行实例不得把旧清单保留写入新定义");
    assert!(err.contains("定义已变更"), "{}", err);
    assert_eq!(
        residents.residents_version(),
        version_before_confirm,
        "定义已变更的拒绝不得推进基线版本"
    );
    assert_eq!(
        conn.calls().iter().filter(|c| *c == "stop").count(),
        stops_before,
        "不得自动重启"
    );
    let err = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect_err("旧运行实例不按新定义执行，调用须先显式重启");
    assert!(err.contains("定义已变更"), "{}", err);
    // 显式重连才替换实例并应用新定义。
    residents
        .connection_start("remote", "L1")
        .expect("显式重启");
    let detail = residents.connection_detail("remote").expect("详情");
    assert_eq!(detail.state, ServiceState::Ready);
    assert!(!detail.definition_changed);
    assert!(!detail.reason.contains("定义已变更"));
    assert!(conn.calls().iter().filter(|c| *c == "stop").count() > stops_before);
    let receipt = residents
        .connection_call("remote", "echo", &serde_json::json!({}), None)
        .expect("显式重启后按新定义调用");
    assert!(receipt.ok);
}

#[test]
pub(crate) fn residents_state_view_reflects_runtime_and_vault_changes_without_definition_version_change()
 {
    let (residents, _conn, secrets, _home) =
        yaml_residents_harness("mcp-conn-view-runtime", vec![echo_op("回显")]);
    let version = residents.residents_version();
    let before = residents.residents_state().expect("定义状态视图");
    assert_eq!(before.version, version);
    assert!(before.error.is_none());
    assert_eq!(before.connections.len(), 1);
    assert_eq!(before.connections[0].state, ServiceState::Stopped);
    assert!(before.connections[0].key_configured);

    residents
        .connection_start("remote", "L1")
        .expect("启动连接");
    let started = residents.residents_state().expect("启动后的视图");
    assert_eq!(started.version, version, "运行态变化不推进定义版本");
    assert_eq!(started.connections[0].state, ServiceState::Ready);

    residents.connection_stop("remote").expect("停止连接");
    let stopped = residents.residents_state().expect("停止后的视图");
    assert_eq!(stopped.version, version, "停止不推进定义版本");
    assert_eq!(stopped.connections[0].state, ServiceState::Stopped);

    // vault 配置变化：清连接密钥不推进定义版本，但连接视图必须反映 key_configured=false。
    secrets.clear_connection_key("remote").expect("清连接 key");
    let cleared = residents.residents_state().expect("清 key 后的视图");
    assert_eq!(cleared.version, version, "vault 配置变化不推进定义版本");
    assert!(!cleared.connections[0].key_configured);
}

/// 目的：常驻定义读构建阻塞期间写发布推进 generation；旧构建返回必须丢弃，版本不回退。
#[test]
fn concurrent_residents_read_build_is_discarded_by_newer_publish() {
    let modules = test_modules(Arc::new(VecSource(vec![])));
    let secrets = crate::entry::assembly::secrets_with(
        Arc::clone(&modules),
        Arc::new(InMemorySecretStore::new()),
    )
    .expect("装密钥面");
    let trust = Arc::new(gated_service_trust());
    let service = crate::entry::assembly::residents(
        vec![],
        modules,
        secrets,
        Arc::new(RecordingFence::new()),
        Arc::clone(&trust) as Arc<dyn ServiceTrustStore + Send + Sync>,
    )
    .expect("装常驻面");
    let service = with_fast_residents_timing(service).expect("缩短对账节拍");
    let concrete = Arc::new(service);
    let base = concrete.residents_version();
    std::thread::sleep(Duration::from_millis(120));
    trust.arm();
    let reader_service = Arc::clone(&concrete);
    let reader = std::thread::spawn(move || reader_service.residents_state());
    trust.wait_entered();
    let published = concrete.race_publish_snapshot();
    let written = published.version;
    assert!(written > base);
    trust.release();
    let read = reader.join().expect("线程").expect("读视图");
    assert_eq!(read.version, written, "旧读构建不得覆盖并发写发布的版本");
    assert_eq!(concrete.residents_version(), written);
    let final_view = concrete.residents_state().expect("最终读视图");
    assert_eq!(final_view.version, written);
}

/// 目的：撤销模块信任前的常驻权威预检在外部合法变化时先刷新版本并允许随后清理，非法文件则在进入模块撤销前拒绝。
#[test]
fn resident_cleanup_preflight_refreshes_external_trust_and_refuses_invalid() {
    let (residents, _conn, _secrets, home) =
        yaml_residents_harness("mcp-conn-cleanup-preflight", vec![echo_op("旧")]);
    let base = residents.residents_version();
    let trust_store = yaml_service_trust_store(Arc::clone(&home));
    let trust = service_trust_approving("demo", "echo", &echo_op("外部"));
    trust_store.save(&trust).expect("外部写信任文件");
    let refreshed = residents
        .prepare_module_cleanup()
        .expect("权威预检刷新合法外部变化");
    assert!(refreshed > base, "外部信任变化先推进常驻版本");
    assert_eq!(residents.residents_version(), refreshed);
    assert!(
        trust_store
            .load()
            .expect("读回")
            .approval("demo", "echo")
            .is_some()
    );
    residents
        .forget_module(refreshed, "demo")
        .expect("刷新后的版本可清理信任");
    assert!(
        trust_store
            .load()
            .expect("读回")
            .approval("demo", "echo")
            .is_none()
    );
    assert!(residents.residents_version() > refreshed);
    home.write(Doc::ServicesTrust, "services: [oops")
        .expect("写坏信任文件");
    let err = residents
        .prepare_module_cleanup()
        .expect_err("非法常驻文件必须阻止后续模块撤销");
    assert!(err.contains("services-trust.yaml"), "{}", err);
}
