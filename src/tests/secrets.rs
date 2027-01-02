//! 目的：隐秘字段能力的行为用例——只经 `units/business/catalog/secrets/api.rs` 的面。
//! 管：声明视图、置值 / 清值 / 注入项、回执脱敏，以及未知模块与未声明字段的拒收。
//! 不管：`.home/secrets.yaml` 的落盘形态（由组合根的 `secrets` 装配路径承载）；提示词侧的"值不进转录"。
//! 联动：src/units/business/catalog/secrets/api.rs；装配见 src/entry/assembly.rs。

use super::prelude::*;
use crate::units::business::catalog::modules::api::ConfigType;
use crate::units::business::catalog::secrets::api::{SecretOwner, SecretStatus, VaultError};

/// 目的：一个声明了 `token` 字段的模块（只声明标识与 env 名，值永不进清单）。
fn demo_modules() -> Vec<Module> {
    vec![with_config(
        module_of("demo"),
        secret_config("token", "DEMO_TOKEN", "演示令牌"),
    )]
}

/// 目的：装好的入站面 + 可观察的存储替身。
fn demo() -> (
    Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync>,
    Arc<InMemorySecretStore>,
) {
    let store = Arc::new(InMemorySecretStore::new());
    let modules = test_modules(Arc::new(VecSource(demo_modules())));
    let port: Arc<dyn crate::units::business::catalog::secrets::ports::SecretStore + Send + Sync> =
        store.clone();
    let ops = crate::entry::assembly::secrets_with(modules, port).expect("装隐秘字段入站面");
    (ops, store)
}

fn module_owner() -> SecretOwner {
    SecretOwner::Module("demo".to_string())
}

#[test]
pub(crate) fn declared_lists_fields_with_configured_flag_but_never_values() {
    let (ops, _store) = demo();
    let list = ops.declared().expect("声明清单");
    assert_eq!(list.len(), 1);
    assert!(matches!(&list[0].owner, SecretOwner::Module(id) if id == "demo"));
    assert_eq!(list[0].name, "token");
    assert_eq!(list[0].env.as_deref(), Some("DEMO_TOKEN"));
    assert!(!list[0].configured, "没置值就是未配置");
    ops.set(&module_owner(), "token", "s3cret").expect("置值");
    assert!(
        ops.declared().expect("声明清单")[0].configured,
        "置值后可见已配置"
    );
}

#[test]
pub(crate) fn set_persists_and_resolve_gives_the_injection_pair() {
    let (ops, store) = demo();
    ops.set(&module_owner(), "token", "s3cret").expect("置值");
    assert_eq!(store.saves(), 1, "置值立即落盘一次");
    assert_eq!(
        ops.resolve("demo").expect("注入项"),
        vec![("DEMO_TOKEN".to_string(), "s3cret".to_string())]
    );
}

#[test]
pub(crate) fn redact_masks_known_values_in_receipts() {
    let (ops, _store) = demo();
    ops.set(&module_owner(), "token", "s3cret").expect("置值");
    let out = ops
        .redact("demo", "回执里出现了 s3cret 这个值")
        .expect("脱敏");
    assert_eq!(out, "回执里出现了 *** 这个值");
}

#[test]
pub(crate) fn clear_drops_the_value_but_keeps_the_declaration() {
    let (ops, store) = demo();
    ops.set(&module_owner(), "token", "s3cret").expect("置值");
    ops.clear(&module_owner(), "token").expect("清值");
    assert!(
        ops.resolve("demo").expect("注入项").is_empty(),
        "清值后不再注入"
    );
    let list = ops.declared().expect("声明清单");
    assert_eq!(list.len(), 1, "声明还在");
    assert!(!list[0].configured);
    assert!(matches!(ops.status(), SecretStatus::Unlocked));
    assert_eq!(store.saves(), 2, "置值与清值各落盘一次");
}

#[test]
pub(crate) fn unknown_module_and_undeclared_field_are_refused() {
    let (ops, _store) = demo();
    let e = ops
        .set(&SecretOwner::Module("nope".to_string()), "token", "v")
        .expect_err("未知模块必须被拒");
    assert!(e.contains("清单里没有模块 nope"), "{}", e);
    let e = ops
        .set(&module_owner(), "nope", "v")
        .expect_err("未声明的字段必须被拒");
    assert!(e.contains("没有声明秘密字段 nope"), "{}", e);
    let e = ops.resolve("nope").expect_err("未知模块解析必须被拒");
    assert!(e.contains("清单里没有模块 nope"), "{}", e);
}

/// 目的：多 key 秘密（list）编码成一个 JSON 数组；脱敏要按元素掩，不能只掩整串。
#[test]
pub(crate) fn redact_masks_each_key_in_a_json_array() {
    let mut m = module_of("demo");
    let mut cfg = secret_config("keys", "DEMO_KEYS", "多 key");
    let field = &mut cfg.groups[0].fields[0];
    field.ty = ConfigType::List;
    field.items = Some(ConfigType::String);
    field.max_items = Some(3);
    m.manifest.config = Some(cfg);
    let modules = test_modules(Arc::new(VecSource(vec![m])));
    let store = Arc::new(InMemorySecretStore::new());
    let port: Arc<dyn crate::units::business::catalog::secrets::ports::SecretStore + Send + Sync> =
        store;
    let ops = crate::entry::assembly::secrets_with(modules, port).expect("装隐秘字段入站面");
    assert!(
        ops.set(&module_owner(), "keys", "not-json").is_err(),
        "多 key 秘密必须是 JSON 字符串数组"
    );
    ops.set(&module_owner(), "keys", r#"["k1","k2"]"#)
        .expect("置值");
    assert_eq!(
        ops.resolve("demo").expect("注入项"),
        vec![("DEMO_KEYS".to_string(), r#"["k1","k2"]"#.to_string())]
    );
    let out = ops
        .redact("demo", r#"回执出现 k1、k2 与整串 ["k1","k2"]"#)
        .expect("脱敏");
    assert!(!out.contains("k1") && !out.contains("k2"), "{}", out);
    assert!(out.contains("***"), "{}", out);
}

#[test]
pub(crate) fn provider_key_round_trips_through_the_same_vault() {
    let (ops, _store) = demo();
    let provider = SecretOwner::Provider("p".to_string());
    assert!(!ops.provider_configured("p"));
    ops.set(&provider, "api_key", "provider-secret")
        .expect("置供应商 key");
    assert!(ops.provider_configured("p"));
    assert_eq!(
        ops.provider_key("p").expect("取供应商 key").as_deref(),
        Some("provider-secret")
    );
    ops.clear(&provider, "api_key").expect("清供应商 key");
    assert!(!ops.provider_configured("p"));
    assert_eq!(ops.provider_key("p").expect("取供应商 key"), None);
}

struct LockedStore;

impl crate::units::business::catalog::secrets::ports::SecretStore for LockedStore {
    fn load(
        &self,
    ) -> Result<
        crate::units::business::catalog::secrets::api::VaultEntries,
        crate::units::business::catalog::secrets::api::VaultError,
    > {
        Err(crate::units::business::catalog::secrets::api::VaultError::Locked)
    }
    fn save(
        &self,
        _entries: &crate::units::business::catalog::secrets::api::VaultEntries,
    ) -> Result<(), crate::units::business::catalog::secrets::api::VaultError> {
        Err(crate::units::business::catalog::secrets::api::VaultError::Locked)
    }
    fn unlock(
        &self,
        _passphrase: &str,
    ) -> Result<
        crate::units::business::catalog::secrets::api::VaultEntries,
        crate::units::business::catalog::secrets::api::VaultError,
    > {
        Err(crate::units::business::catalog::secrets::api::VaultError::Locked)
    }
    fn init_with_passphrase(
        &self,
        _passphrase: &str,
    ) -> Result<
        crate::units::business::catalog::secrets::api::VaultEntries,
        crate::units::business::catalog::secrets::api::VaultError,
    > {
        Err(crate::units::business::catalog::secrets::api::VaultError::Locked)
    }
    fn set_recovery(
        &self,
        _passphrase: &str,
    ) -> Result<(), crate::units::business::catalog::secrets::api::VaultError> {
        Err(crate::units::business::catalog::secrets::api::VaultError::Locked)
    }
    fn clear_recovery(
        &self,
    ) -> Result<(), crate::units::business::catalog::secrets::api::VaultError> {
        Err(crate::units::business::catalog::secrets::api::VaultError::Locked)
    }
}

#[test]
pub(crate) fn locked_vault_refuses_every_secret_operation_but_still_lists_declarations() {
    let modules = test_modules(Arc::new(VecSource(demo_modules())));
    let ops = crate::entry::assembly::secrets_with(modules, Arc::new(LockedStore)).expect("装");
    assert!(matches!(ops.status(), SecretStatus::Locked));
    assert_eq!(ops.declared().expect("声明仍可读").len(), 1);
    assert!(ops.set(&module_owner(), "token", "v").is_err());
    assert!(ops.resolve("demo").is_err());
    assert!(ops.provider_key("p").is_err());
    assert!(ops.unlock("pw").is_err());
}

// ---------- S7：密钥 vault 外部修改失效安全 ----------
use crate::entry::assembly::home_docs;
use crate::units::business::catalog::secrets::api::{SecretKey, VaultEntries};
use crate::units::resource::home::api::Doc;
use zeroize::Zeroizing;

fn real_secret_ops(
    root: &std::path::Path,
    source: Arc<TestVaultKey>,
) -> Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync> {
    vault_secret_ops(demo_modules(), root, source)
}

fn token_entry(value: &str) -> VaultEntries {
    let mut entries = VaultEntries::new();
    entries.insert(
        SecretKey {
            owner: SecretOwner::Module("demo".to_string()),
            name: "token".to_string(),
        },
        Zeroizing::new(value.to_string()),
    );
    entries
}

#[test]
pub(crate) fn external_vault_change_invalidates_cache_and_explicit_reload_recovers() {
    let root = crate::tests::scratch("vault-external-stale");
    let source = TestVaultKey::new();
    let home: Arc<dyn crate::units::resource::home::api::Home> = home_docs(&root);
    let ops = real_secret_ops(&root, Arc::clone(&source));
    let provider = SecretOwner::Provider("p".to_string());
    ops.set(&module_owner(), "token", "old-secret")
        .expect("置模块密钥");
    ops.set(&provider, "api_key", "provider-secret")
        .expect("置供应商密钥");
    let before = home
        .read(Doc::Secrets)
        .expect("读 vault")
        .expect("已有 vault");
    assert!(!before.contains("old-secret") && !before.contains("provider-secret"));
    let v1 = ops.vault_version();
    // 外部用同一 DEK 合法写入新条目（另一个 VaultStore 直接落盘）。
    let external = vault_store_for(&root, source);
    external.load().expect("外部实例读取现有 vault");
    external
        .save(&token_entry("external-secret"))
        .expect("外部写入");
    let after_external = home
        .read(Doc::Secrets)
        .expect("读 vault")
        .expect("vault 仍在");
    assert_ne!(before, after_external);
    assert_eq!(
        ops.status(),
        SecretStatus::Stale,
        "读取时检测到外部修改立即失效"
    );
    assert!(ops.vault_version() > v1, "失效要推进 vault 版本");
    let err = ops
        .resolve("demo")
        .expect_err("失效后不得返回旧值 / 外部值");
    assert!(
        !err.contains("old-secret") && !err.contains("external-secret"),
        "{}",
        err
    );
    let err = ops
        .provider_key("p")
        .expect_err("失效后不得暴露旧供应商 key");
    assert!(!err.contains("provider-secret"), "{}", err);
    assert!(!ops.provider_configured("p"));
    let err = ops
        .set(&module_owner(), "token", "overwrite-attempt")
        .expect_err("失效时涉密写必须拒绝");
    assert!(
        !err.contains("old-secret") && !err.contains("overwrite-attempt"),
        "{}",
        err
    );
    assert_eq!(
        home.read(Doc::Secrets)
            .expect("读 vault")
            .expect("vault 仍在"),
        after_external,
        "绝不能用旧信封覆盖外部 vault"
    );
    let error = ops.vault_error().unwrap_or_default();
    assert!(
        !error.contains("old-secret") && !error.contains("external-secret"),
        "{}",
        error
    );
    // 显式重新加载后才恢复，且看到的是外部最新值而非旧缓存。
    ops.reload().expect("显式重新加载");
    assert_eq!(ops.status(), SecretStatus::Unlocked);
    assert!(ops.vault_error().is_none());
    assert_eq!(
        ops.resolve("demo").expect("加载后注入项"),
        vec![("DEMO_TOKEN".to_string(), "external-secret".to_string())]
    );
    assert!(ops.vault_version() > v1);
}

#[test]
pub(crate) fn vault_replaced_with_other_dek_or_deleted_fails_closed() {
    let root_a = crate::tests::scratch("vault-other-dek-a");
    let root_b = crate::tests::scratch("vault-other-dek-b");
    let home_a = home_docs(&root_a);
    let home_b = home_docs(&root_b);
    let ops_a = real_secret_ops(&root_a, TestVaultKey::new());
    let ops_b = real_secret_ops(&root_b, TestVaultKey::new());
    ops_a
        .set(&module_owner(), "token", "old-secret-a")
        .expect("A 置值");
    ops_b
        .set(&module_owner(), "token", "external-secret-b")
        .expect("B 置值");
    let file_b = home_b.read(Doc::Secrets).expect("读 B").expect("B vault");
    home_a
        .write(Doc::Secrets, &file_b)
        .expect("用 B 的 vault 替换 A");
    assert_eq!(ops_a.status(), SecretStatus::Stale);
    assert!(
        ops_a.set(&module_owner(), "token", "write-a").is_err(),
        "不同 DEK 也拒绝写入"
    );
    assert_eq!(
        home_a.read(Doc::Secrets).expect("读 A").expect("A vault"),
        file_b,
        "外部文件必须原样保留"
    );
    let err = ops_a.reload().expect_err("不同 DEK 无法用旧 key 重载");
    assert!(
        !err.contains("old-secret-a") && !err.contains("external-secret-b"),
        "{}",
        err
    );
    assert_ne!(ops_a.status(), SecretStatus::Unlocked);
    assert!(ops_a.resolve("demo").is_err());
    // 文件被删除：旧缓存失效，显式重载报缺失而不是自动重建。
    let vault_path = root_a.join("data").join(".home").join("secrets.vault");
    std::fs::remove_file(&vault_path).expect("删除 vault 文件");
    assert_eq!(ops_a.status(), SecretStatus::Stale);
    let err = ops_a.reload().expect_err("删除后重载应失败");
    assert!(
        !err.contains("old-secret-a") && !err.contains("external-secret-b"),
        "{}",
        err
    );
    assert!(!vault_path.exists(), "显式重载不得隐式重建 vault");
    assert!(
        ops_a
            .set(&module_owner(), "token", "write-after-delete")
            .is_err()
    );
    assert!(!vault_path.exists());
    let error = ops_a.vault_error().unwrap_or_default();
    assert!(
        !error.contains("old-secret-a") && !error.contains("external-secret-b"),
        "{}",
        error
    );
}

#[test]
pub(crate) fn vault_state_reads_fingerprint_once_and_keeps_status_version_error_in_one_snapshot() {
    let store = Arc::new(CountingFingerprintStore::new());
    store.set_fingerprint("vault-v1");
    let modules = test_modules(Arc::new(VecSource(demo_modules())));
    let ops = crate::entry::assembly::secrets_with(modules, store.clone()).expect("装密钥面");
    store.reset_fingerprint_reads();
    let first = ops.vault_state();
    assert_eq!(first.status, SecretStatus::Unlocked);
    assert_eq!(first.error, None);
    assert!(first.configured_connections.is_empty());
    assert_eq!(
        store.fingerprint_reads(),
        1,
        "一次状态视图只校验一次磁盘摘要"
    );
    store.set_fingerprint("vault-v2");
    store.reset_fingerprint_reads();
    let changed = ops.vault_state();
    assert_eq!(changed.status, SecretStatus::Stale);
    assert!(changed.error.is_some(), "失效状态与错误同快照返回");
    assert_eq!(changed.version, first.version.saturating_add(1));
    assert!(changed.configured_connections.is_empty());
    assert_eq!(
        store.fingerprint_reads(),
        1,
        "一次状态视图只校验一次磁盘摘要"
    );
    store.reset_fingerprint_reads();
    let repeated = ops.vault_state();
    assert_eq!(repeated.status, SecretStatus::Stale);
    assert_eq!(repeated.version, changed.version, "未变化不重复推进版本");
    assert_eq!(repeated.error, changed.error);
    assert_eq!(store.fingerprint_reads(), 1);
}

#[test]
pub(crate) fn vault_connection_and_module_views_share_one_fingerprint_and_snapshot() {
    let store = Arc::new(CountingFingerprintStore::new());
    store.set_fingerprint("vault-v1");
    let modules = test_modules(Arc::new(VecSource(demo_modules())));
    let ops = crate::entry::assembly::secrets_with(modules, store.clone()).expect("装密钥面");
    ops.set(
        &SecretOwner::Connection("remote".to_string()),
        "api_key",
        "sk-connection",
    )
    .expect("置连接 key");
    store.reset_fingerprint_reads();
    let view = ops.vault_state();
    assert_eq!(view.status, SecretStatus::Unlocked);
    assert!(view.connection_configured("remote"));
    assert_eq!(view.configured_connections, vec!["remote".to_string()]);
    assert_eq!(store.fingerprint_reads(), 1, "状态视图只校验一次摘要");
    store.reset_fingerprint_reads();
    let (module_vault, fields) = ops.module_secrets_view("demo").expect("模块秘密视图");
    assert_eq!(store.fingerprint_reads(), 1, "模块秘密视图只校验一次摘要");
    assert_eq!(module_vault.status, view.status);
    assert_eq!(module_vault.version, view.version);
    assert_eq!(module_vault.error, view.error);
    assert!(fields.iter().all(|s| matches!(
        &s.owner,
        SecretOwner::Module(id) if id == "demo"
    )));
}

#[test]
pub(crate) fn first_bootstrap_vault_external_change_or_delete_before_first_write_is_stale() {
    // 首启自动创建后，首次写前外部替换 vault：load 之后记录的摘要必须能识别变化。
    let root = crate::tests::scratch("vault-bootstrap-replaced");
    let home = home_docs(&root);
    let ops = real_secret_ops(&root, TestVaultKey::new());
    assert!(
        root.join("data")
            .join(".home")
            .join("secrets.vault")
            .exists()
    );
    let other_root = crate::tests::scratch("vault-bootstrap-other");
    let other = real_secret_ops(&other_root, TestVaultKey::new());
    other
        .set(&module_owner(), "token", "external-other-secret")
        .expect("外部 vault 置值");
    let external = home_docs(&other_root)
        .read(Doc::Secrets)
        .expect("读外部 vault")
        .expect("外部 vault 文件");
    home.write(Doc::Secrets, &external)
        .expect("外部替换首启 vault");
    assert_eq!(ops.status(), SecretStatus::Stale);
    assert!(
        ops.set(&module_owner(), "token", "first-write").is_err(),
        "首启后外部替换也必须拒绝首次写"
    );
    assert_eq!(
        home.read(Doc::Secrets).expect("读回").expect("仍有文件"),
        external,
        "不得用旧信封覆盖外部 vault"
    );

    // 首启自动创建后，首次写前删除 vault：必须失效，且不隐式重建。
    let root2 = crate::tests::scratch("vault-bootstrap-deleted");
    let ops2 = real_secret_ops(&root2, TestVaultKey::new());
    let vault_path = root2.join("data").join(".home").join("secrets.vault");
    assert!(vault_path.exists());
    std::fs::remove_file(&vault_path).expect("外部删除首启 vault");
    assert_eq!(ops2.status(), SecretStatus::Stale);
    assert!(
        ops2.set(&module_owner(), "token", "first-write").is_err(),
        "外部删除后必须拒绝首次写"
    );
    assert!(!vault_path.exists(), "失败写不得重建被删除的 vault");
}

#[test]
pub(crate) fn stale_vault_redacts_old_module_and_connection_secrets() {
    let root = crate::tests::scratch("vault-stale-redact");
    let home = home_docs(&root);
    let ops = real_secret_ops(&root, TestVaultKey::new());
    ops.set(&module_owner(), "token", "module-old-secret")
        .expect("置模块旧值");
    ops.set(
        &SecretOwner::Connection("remote".to_string()),
        "api_key",
        "connection-old-secret",
    )
    .expect("置连接旧值");
    let other_root = crate::tests::scratch("vault-stale-redact-other");
    let other = real_secret_ops(&other_root, TestVaultKey::new());
    other
        .set(&module_owner(), "token", "new-vault-secret")
        .expect("外部 vault");
    let external = home_docs(&other_root)
        .read(Doc::Secrets)
        .expect("读外部 vault")
        .expect("外部 vault 文件");
    home.write(Doc::Secrets, &external).expect("外部替换 vault");
    let view = ops.vault_state();
    assert_eq!(view.status, SecretStatus::Stale);
    let error = view.error.unwrap_or_default();
    assert!(
        !error.contains("module-old-secret") && !error.contains("connection-old-secret"),
        "错误不得含旧密钥：{}",
        error
    );
    assert!(ops.resolve("demo").is_err(), "失效后不返回旧 env");
    let redacted_module = ops
        .redact("demo", "回执里出现 module-old-secret 这个旧值")
        .expect("失效后仍脱敏模块旧值");
    assert_eq!(redacted_module, "回执里出现 *** 这个旧值");
    let redacted_conn = ops
        .redact_connection("remote", "回执里出现 connection-old-secret 这个旧值")
        .expect("失效后仍脱敏连接旧值");
    assert_eq!(redacted_conn, "回执里出现 *** 这个旧值");
    assert!(
        !redacted_module.contains("module-old-secret")
            && !redacted_conn.contains("connection-old-secret")
    );
}

#[derive(Default)]
struct RaceSecretStore {
    values: Mutex<VaultEntries>,
    fingerprint: Mutex<Option<String>>,
    block_unlock: Mutex<bool>,
    unlock_error: Mutex<Option<VaultError>>,
    init_error: Mutex<Option<VaultError>>,
    gate: Mutex<Gate>,
    cv: std::sync::Condvar,
    fingerprint_reads: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct Gate {
    entered: bool,
    release: bool,
}

impl RaceSecretStore {
    fn new(values: VaultEntries, fingerprint: &str) -> RaceSecretStore {
        RaceSecretStore {
            values: Mutex::new(values),
            fingerprint: Mutex::new(Some(fingerprint.to_string())),
            ..Default::default()
        }
    }
    fn set_fingerprint(&self, value: &str) {
        *self.fingerprint.lock().expect("锁") = Some(value.to_string());
    }
    fn set_values(&self, values: VaultEntries) {
        *self.values.lock().expect("锁") = values;
    }
    fn set_unlock_error(&self, error: VaultError) {
        *self.unlock_error.lock().expect("锁") = Some(error);
    }
    fn set_init_error(&self, error: VaultError) {
        *self.init_error.lock().expect("锁") = Some(error);
    }
    fn block_next_unlock(&self) {
        *self.block_unlock.lock().expect("锁") = true;
    }
    fn wait_unlock_entered(&self) {
        let mut g = self.gate.lock().expect("锁");
        while !g.entered {
            g = self.cv.wait(g).expect("锁");
        }
    }
    fn release_unlock(&self) {
        let mut g = self.gate.lock().expect("锁");
        g.release = true;
        self.cv.notify_all();
    }
}

impl crate::units::business::catalog::secrets::ports::SecretStore for RaceSecretStore {
    fn load(&self) -> Result<VaultEntries, VaultError> {
        Ok(self.values.lock().expect("锁").clone())
    }
    fn save(&self, values: &VaultEntries) -> Result<(), VaultError> {
        *self.values.lock().expect("锁") = values.clone();
        Ok(())
    }
    fn unlock(&self, _passphrase: &str) -> Result<VaultEntries, VaultError> {
        let should_block = {
            let mut b = self.block_unlock.lock().expect("锁");
            let v = *b;
            *b = false;
            v
        };
        if should_block {
            let mut g = self.gate.lock().expect("锁");
            g.entered = true;
            self.cv.notify_all();
            while !g.release {
                g = self.cv.wait(g).expect("锁");
            }
        }
        if let Some(error) = self.unlock_error.lock().expect("锁").clone() {
            return Err(error);
        }
        Ok(self.values.lock().expect("锁").clone())
    }
    fn init_with_passphrase(&self, _passphrase: &str) -> Result<VaultEntries, VaultError> {
        if let Some(error) = self.init_error.lock().expect("锁").clone() {
            return Err(error);
        }
        Ok(self.values.lock().expect("锁").clone())
    }
    fn set_recovery(&self, _passphrase: &str) -> Result<(), VaultError> {
        Ok(())
    }
    fn clear_recovery(&self) -> Result<(), VaultError> {
        Ok(())
    }
    fn fingerprint(&self) -> Result<Option<String>, VaultError> {
        self.fingerprint_reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.fingerprint.lock().expect("锁").clone())
    }
    fn tracks_fingerprint(&self) -> bool {
        true
    }
    fn invalidate(&self) {}
}

#[test]
pub(crate) fn unlock_and_init_failure_preserves_normal_unlocked_cache() {
    let store = Arc::new(RaceSecretStore::new(token_entry("keep-secret"), "fp-1"));
    let modules = test_modules(Arc::new(VecSource(demo_modules())));
    let ops = crate::entry::assembly::secrets_with(modules, store.clone()).expect("装密钥面");
    assert_eq!(ops.status(), SecretStatus::Unlocked);
    let before = ops.vault_state();
    store.set_unlock_error(VaultError::Locked);
    let err = ops.unlock("wrong").expect_err("错误口令应失败");
    assert!(!err.contains("keep-secret"));
    assert_eq!(
        ops.status(),
        SecretStatus::Unlocked,
        "失败不得把已解锁缓存清成 Locked"
    );
    assert_eq!(
        ops.resolve("demo").expect("旧缓存仍可用"),
        vec![("DEMO_TOKEN".to_string(), "keep-secret".to_string())]
    );
    let after_unlock = ops.vault_state();
    assert_eq!(after_unlock.version, before.version, "失败不推进成功版本");
    store.set_init_error(VaultError::AlreadyInitialized);
    let err = ops
        .init_with_passphrase("pw")
        .expect_err("已存在时初始化失败");
    assert!(!err.contains("keep-secret"));
    assert_eq!(ops.status(), SecretStatus::Unlocked);
    assert_eq!(
        ops.resolve("demo").expect("初始化失败后旧缓存仍可用"),
        vec![("DEMO_TOKEN".to_string(), "keep-secret".to_string())]
    );
    assert_eq!(ops.vault_state().version, before.version);
}

#[test]
pub(crate) fn blocked_unlock_does_not_let_read_sync_invalidate_in_flight_write() {
    let store = Arc::new(RaceSecretStore::new(token_entry("old-secret"), "fp-1"));
    let modules = test_modules(Arc::new(VecSource(demo_modules())));
    let ops = crate::entry::assembly::secrets_with(modules, store.clone()).expect("装密钥面");
    let before = ops.vault_state();
    assert_eq!(before.status, SecretStatus::Unlocked);
    store.set_values(token_entry("new-secret"));
    store.block_next_unlock();
    let worker = Arc::clone(&ops);
    let join = std::thread::spawn(move || worker.unlock("pw"));
    store.wait_unlock_entered();
    // 解锁在途时外部盘面变化：读路径不得趁写线程释放锁时把缓存打成 Stale。
    store.set_fingerprint("fp-2");
    store
        .fingerprint_reads
        .store(0, std::sync::atomic::Ordering::SeqCst);
    let during = ops.vault_state();
    assert_eq!(
        during.status,
        SecretStatus::Unlocked,
        "在途解锁期间读视图不得误判失效"
    );
    assert_eq!(during.version, before.version);
    assert_eq!(during.error, None);
    assert_eq!(
        store
            .fingerprint_reads
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "在途写期间读路径跳过外部摘要校验"
    );
    store.release_unlock();
    join.join().expect("线程").expect("解锁应成功");
    let after = ops.vault_state();
    assert_eq!(after.status, SecretStatus::Unlocked);
    assert_eq!(after.version, before.version + 1);
    assert_eq!(
        ops.resolve("demo").expect("新缓存"),
        vec![("DEMO_TOKEN".to_string(), "new-secret".to_string())]
    );
}
