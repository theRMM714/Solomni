//! 目的：加密 vault 的真实文件适配器用例——初始化、往返、恢复口令、篡改与旧明文。
//! 管：`VaultStore` 的信封落盘契约；不测平台 keychain（由平台用例与环境覆盖）。
//! 不管：service 的锁定语义与模块/供应商编排（在 `tests::secrets`）。
//! 联动：`catalog::secrets::detail::vault`；Home 用隔离临时根。

use crate::entry::assembly::home_docs;
use crate::kernel::api::crypto::Key;
use crate::units::business::catalog::secrets::api::{
    SecretKey, SecretOwner, VaultEntries, VaultError,
};
use crate::units::business::catalog::secrets::detail::vault::{VaultKeySource, VaultStore};
use crate::units::business::catalog::secrets::ports::SecretStore;
use crate::units::resource::home::api::Doc;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

struct FixedKey {
    key: Mutex<Option<[u8; 32]>>,
}

impl FixedKey {
    fn empty() -> Arc<FixedKey> {
        Arc::new(FixedKey {
            key: Mutex::new(None),
        })
    }
}

impl VaultKeySource for FixedKey {
    fn load(&self) -> Result<Option<Key>, VaultError> {
        Ok(self.key.lock().expect("锁").map(Key::from_bytes))
    }
    fn store(&self, key: &Key) -> Result<(), VaultError> {
        *self.key.lock().expect("锁") = Some(*key.as_bytes());
        Ok(())
    }
}

fn entry(module: &str, name: &str, value: &str) -> (SecretKey, Zeroizing<String>) {
    (
        SecretKey {
            owner: SecretOwner::Module(module.to_string()),
            name: name.to_string(),
        },
        Zeroizing::new(value.to_string()),
    )
}

#[test]
fn vault_round_trips_encrypts_at_rest_and_unlocks_with_recovery() {
    let root = crate::tests::scratch("vault-roundtrip");
    let home = home_docs(&root);
    let source = FixedKey::empty();
    let store = VaultStore::new(Arc::clone(&home), source.clone());
    store.load().expect("首次 load 初始化");
    let mut entries = VaultEntries::new();
    let (key, value) = entry("demo", "token", "s3cret");
    entries.insert(key, value);
    store.save(&entries).expect("首次保存先初始化");
    store.set_recovery("correct horse").expect("恢复包裹");

    let raw = home.read(Doc::Secrets).expect("读盘").expect("文件存在");
    assert!(raw.contains("\"version\": 2"), "{}", raw);
    assert!(!raw.contains("s3cret"), "明文不能落盘：{}", raw);

    let reopened = VaultStore::new(Arc::clone(&home), source.clone());
    let loaded = reopened.load().expect("keychain 还在，能解开");
    assert_eq!(loaded.len(), 1);

    // 新进程丢了 keychain：没有 key source 时 locked；恢复口令仍能解开。
    let locked = VaultStore::new(Arc::clone(&home), FixedKey::empty());
    assert!(matches!(locked.load(), Err(VaultError::Locked)));
    let recovered = locked.unlock("correct horse").expect("恢复口令解锁");
    assert_eq!(recovered.len(), 1);
    locked.save(&recovered).expect("解锁后能写回");
}

#[test]
fn tampered_vault_and_legacy_plaintext_fail_closed() {
    let root = crate::tests::scratch("vault-tamper");
    let home = home_docs(&root);
    let source = FixedKey::empty();
    let store = VaultStore::new(Arc::clone(&home), source.clone());
    store.load().expect("首次 load 初始化");
    let mut entries = VaultEntries::new();
    let (key, value) = entry("demo", "token", "s3cret");
    entries.insert(key, value);
    store.save(&entries).expect("初始化");

    let raw = home.read(Doc::Secrets).expect("读盘").expect("文件存在");
    let mut value: serde_json::Value = serde_json::from_str(&raw).expect("信封 JSON");
    value["payload"]["ciphertext"] = serde_json::Value::String("AAAA".to_string());
    home.write(Doc::Secrets, &serde_json::to_string(&value).expect("写回"))
        .expect("篡改");
    let reopened = VaultStore::new(Arc::clone(&home), source);
    assert!(matches!(reopened.load(), Err(VaultError::Corrupt)));

    let plain = crate::tests::scratch("vault-legacy");
    let plain_home = home_docs(&plain);
    plain_home
        .write(Doc::SecretsLegacy, "values:\n  demo/token: s3cret\n")
        .expect("旧明文");
    let old = VaultStore::new(plain_home, FixedKey::empty());
    assert!(matches!(old.load(), Err(VaultError::LegacyPlaintext)));
}

#[test]
fn passphrase_init_creates_a_vault_that_unlocks_without_keychain() {
    let root = crate::tests::scratch("vault-passphrase-init");
    let home = home_docs(&root);
    let store = VaultStore::new(Arc::clone(&home), FixedKey::empty());
    store.init_with_passphrase("init-pass").expect("口令初始化");
    let mut entries = VaultEntries::new();
    let (key, value) = entry("demo", "token", "s3cret");
    entries.insert(key, value);
    store.save(&entries).expect("写入");

    let reopened = VaultStore::new(Arc::clone(&home), FixedKey::empty());
    assert!(matches!(reopened.load(), Err(VaultError::Locked)));
    let recovered = reopened.unlock("init-pass").expect("口令解锁");
    assert_eq!(recovered.len(), 1);
    assert!(matches!(
        reopened.init_with_passphrase("again"),
        Err(VaultError::AlreadyInitialized)
    ));
}
