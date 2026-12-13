//! 目的：隐秘字段能力的行为用例——只经 `units/business/catalog/secrets/api.rs` 的面。
//! 管：声明视图、置值 / 清值 / 注入项、回执脱敏，以及未知模块与未声明字段的拒收。
//! 不管：`.home/secrets.yaml` 的落盘形态（由组合根的 `secrets` 装配路径承载）；提示词侧的"值不进转录"。
//! 联动：src/units/business/catalog/secrets/api.rs；装配见 src/entry/assembly.rs。

use super::prelude::*;
use crate::units::business::catalog::modules::api::ConfigType;
use crate::units::business::catalog::secrets::api::{SecretOwner, SecretStatus};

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
