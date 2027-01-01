//! 目的：核心级 MCP 连接登记处与密钥边界的行为用例（只经 residents / secrets / home 的入站面与 YAML 适配器）。
//! 管：连接配置往返与校验、密钥只在 vault / 不回显 / 留空保留、被引用拒绝删除、删除清 vault、id 与模块冲突、YAML 损坏 fail-closed。
//! 不管：协议握手（在 detail::mcp_connection）；生命周期与工具面（后续用例同文件覆盖）；管理面 UI（routes / web 用例）。
//! 联动：src/units/business/residents/service/connection.rs、detail/yaml_connections.rs、domain/connection.rs。

use super::prelude::*;
use crate::units::business::catalog::secrets::api::{SecretOps, SecretOwner};
use crate::units::business::residents::api::{ConnectionDraft, Operation, ResidentOps};
use crate::units::business::residents::detail::YamlConnections;
use crate::units::business::residents::ports::{
    ConnectionAdapter, ConnectionLaunchSpec, ConnectionRefs, ConnectionStore, ServiceInstance,
};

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
    let modules = test_modules(Arc::new(VecSource(mods)));
    let secrets = crate::entry::assembly::secrets_with(
        Arc::clone(&modules),
        Arc::new(InMemorySecretStore::new()),
    )?;
    let trust = Arc::new(InMemoryServiceTrust::new());
    let fence = Arc::new(RecordingFence::new());
    let r = crate::entry::assembly::residents(vec![], modules, Arc::clone(&secrets), fence, trust)?;
    let r = r.with_connections(store, Arc::new(NoConnAdapter), refs)?;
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
    let store = Arc::new(YamlConnections::new(crate::entry::assembly::home_docs(
        &root,
    )));
    let (residents, secrets) =
        service_with(mods, store as Arc<dyn ConnectionStore + Send + Sync>, refs)
            .expect("装配连接登记处");
    (residents, secrets, root)
}

#[test]
pub(crate) fn connection_config_round_trips_and_key_never_lands_in_yaml() {
    let refs = Arc::new(FakeRefs::new());
    let (residents, secrets, root) = scratch_service("mcp-conn-registry", vec![], refs);
    residents
        .upsert_connection(http_draft(
            "remote",
            "https://mcp.example/rpc",
            "sk-very-secret",
        ))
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
    residents.upsert_connection(update).expect("更新连接");
    let list = residents.connections().expect("连接清单");
    assert_eq!(list[0].target, "https://mcp2.example/rpc");
    assert!(list[0].key_configured, "留空保留原密钥");
    assert_eq!(
        secrets.connection_key("remote").expect("读密钥"),
        Some("sk-very-secret".to_string())
    );
    let reloaded = YamlConnections::new(crate::entry::assembly::home_docs(&root))
        .load()
        .expect("重新加载");
    assert_eq!(reloaded["remote"].timeout_secs, 30);
    assert_eq!(reloaded["remote"].url, "https://mcp2.example/rpc");
    // 新连接带认证但没给密钥 = 拒绝，且不落配置。
    let err = residents
        .upsert_connection(http_draft("nokey", "https://x.example/rpc", ""))
        .expect_err("缺少 API key 要拒绝");
    assert!(err.contains("API key"), "{}", err);
    assert_eq!(residents.connections().expect("清单").len(), 1);
}

#[test]
pub(crate) fn connection_validation_rejects_bad_shapes_and_module_id_collision() {
    let refs = Arc::new(FakeRefs::new());
    let (residents, _, _) = scratch_service("mcp-conn-validation", vec![module_of("demo")], refs);
    let err = residents
        .upsert_connection(http_draft("demo", "https://x.example/rpc", "k"))
        .expect_err("id 不能和模块冲突");
    assert!(err.contains("模块占用"), "{}", err);
    let mut bad = http_draft("remote", "ftp://x", "k");
    bad.id = "a.b".to_string();
    assert!(residents.upsert_connection(bad).is_err(), "id 不能含点");
    let mut bad = http_draft("remote", "ftp://x.example/rpc", "k");
    assert!(
        residents.upsert_connection(bad.clone()).is_err(),
        "url 方案不合法"
    );
    bad.url = "https://x.example/rpc".to_string();
    bad.transport = "grpc".to_string();
    assert!(residents.upsert_connection(bad).is_err(), "未知 transport");
    let mut stdio = ConnectionDraft {
        id: "local".to_string(),
        transport: "stdio".to_string(),
        command: "python server.py".to_string(),
        auth: "none".to_string(),
        ..Default::default()
    };
    residents
        .upsert_connection(stdio.clone())
        .expect("合法 stdio");
    stdio.id = "local2".to_string();
    stdio.auth = "bearer".to_string();
    stdio.api_key = "k".to_string();
    assert!(
        residents.upsert_connection(stdio).is_err(),
        "stdio 不支持 header 鉴权"
    );
}

#[test]
pub(crate) fn referenced_connection_cannot_be_removed_and_remove_clears_key() {
    let refs = Arc::new(FakeRefs::new());
    let (residents, secrets, _) = scratch_service("mcp-conn-remove", vec![], refs.clone());
    residents
        .upsert_connection(http_draft(
            "remote",
            "https://mcp.example/rpc",
            "sk-remove-me",
        ))
        .expect("新建连接");
    refs.set("remote", &["助手", "reviewer"]);
    let err = residents
        .remove_connection("remote")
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
            .remove_connection("remote")
            .expect("引用清空后可删")
    );
    assert!(residents.connections().expect("清单").is_empty());
    assert_eq!(secrets.connection_key("remote").expect("读密钥"), None);
    assert!(!residents.remove_connection("remote").expect("重复删除幂等"));
}

#[test]
pub(crate) fn connection_yaml_rejects_unknown_fields_and_damage() {
    let root = crate::tests::scratch("mcp-conn-yaml-bad");
    let store = YamlConnections::new(crate::entry::assembly::home_docs(&root));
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
