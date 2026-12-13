//! 目的：加密 vault 的文件适配器——`data/.home/secrets.vault` 的读、写、keychain / 恢复口令解锁。
//! 管：信封格式、DEK 包裹、XChaCha20-Poly1305 载荷、原子写（经 Home）、keychain KEK 来源与明文检测。
//! 不管：字段声明、owner 校验、锁定状态与用户文案（在 service）；加密原语与平台 keyring（kernel）。
//! 联动：实现 `ports::SecretStore`；由 `service.rs` 持有，组合根注入 `OsKeyring` 与 `Home`。

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use crate::kernel::api::crypto::{Argon2Params, Key, SALT_LEN, argon2id, open, random_key, seal};
use crate::kernel::api::keyring::{self, KeyringError};
use crate::units::business::catalog::secrets::api::{
    SecretKey, SecretOwner, VaultEntries, VaultError,
};
use crate::units::business::catalog::secrets::ports::SecretStore;
use crate::units::resource::home::api::{Doc, Home};

const VERSION: u32 = 2;
const KEY_ID: &str = "k1";
const AAD_PAYLOAD: &[u8] = b"solomni.secrets.v2/payload";
const AAD_KEYRING: &[u8] = b"solomni.secrets.v2/keyring";
const AAD_PASSPHRASE: &[u8] = b"solomni.secrets.v2/passphrase";

/// 目的：DEK 的外部包裹来源（生产是 OS keychain；测试可注入固定 key）。
pub trait VaultKeySource: Send + Sync {
    /// 目的：取 KEK；没有返回 `None`，不可用/锁定返回稳定错误。
    fn load(&self) -> Result<Option<Key>, VaultError>;
    /// 目的：保存 KEK（首次初始化）。
    fn store(&self, key: &Key) -> Result<(), VaultError>;
}

/// 目的：生产 keychain 来源：service/account 由组合根给，值以 base64 存 32 字节 KEK。
pub struct OsKeyring {
    service: String,
    account: String,
}

impl OsKeyring {
    /// 目的：构造一条平台 keychain 来源。
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> OsKeyring {
        OsKeyring {
            service: service.into(),
            account: account.into(),
        }
    }
}

impl VaultKeySource for OsKeyring {
    fn load(&self) -> Result<Option<Key>, VaultError> {
        match keyring::get(&self.service, &self.account) {
            Ok(Some(value)) => decode_key(&value).map(Some),
            Ok(None) => Ok(None),
            Err(KeyringError::Locked) => Err(VaultError::Locked),
            Err(_) => Err(VaultError::Unavailable),
        }
    }

    fn store(&self, key: &Key) -> Result<(), VaultError> {
        let value = B64.encode(key.as_bytes());
        keyring::set(&self.service, &self.account, &value).map_err(|error| match error {
            KeyringError::Locked => VaultError::Locked,
            _ => VaultError::Unavailable,
        })
    }
}

/// 目的：一次密钥包裹：nonce + 密文（base64）。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyWrap {
    nonce: String,
    ciphertext: String,
}

/// 目的：口令包裹：KDF 参数 + 盐 + nonce + 密文。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PassWrap {
    m_kib: u32,
    t: u32,
    p: u32,
    salt: String,
    nonce: String,
    ciphertext: String,
}

/// 目的：磁盘上的加密信封；明文头只含版本、key id、包裹参数与载荷 nonce/密文。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Envelope {
    version: u32,
    key_id: String,
    keyring: Option<KeyWrap>,
    passphrase: Option<PassWrap>,
    payload: KeyWrap,
}

/// 目的：解密后的明文形状；只在进程内存里短暂存在。
#[derive(Debug, Serialize, Deserialize)]
struct Plain {
    version: u32,
    entries: Vec<PlainEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PlainEntry {
    owner: SecretOwner,
    name: String,
    value: String,
}

/// 目的：vault 适配器的运行态：当前 DEK 与上一次读到的信封。
struct VaultState {
    key: Option<Key>,
    envelope: Option<Envelope>,
}

/// 目的：加密 vault 的 `SecretStore` 实现。
pub struct VaultStore {
    home: Arc<dyn Home + Send + Sync>,
    source: Arc<dyn VaultKeySource>,
    state: Mutex<VaultState>,
}

impl VaultStore {
    /// 目的：用登记处文档面与 key 来源构造；不在这里读盘。
    pub fn new(home: Arc<dyn Home + Send + Sync>, source: Arc<dyn VaultKeySource>) -> VaultStore {
        VaultStore {
            home,
            source,
            state: Mutex::new(VaultState {
                key: None,
                envelope: None,
            }),
        }
    }

    /// 目的：读信封；没有文件时初始化 DEK + keyring 包裹并写空 vault。
    fn load_envelope(&self) -> Result<(Envelope, Key, VaultEntries), VaultError> {
        // 旧明文文件还在 = 拒绝；不能因为新文件名不同就静默忽略旧密钥。
        if self
            .home
            .read(Doc::SecretsLegacy)
            .map_err(VaultError::Io)?
            .is_some()
        {
            return Err(VaultError::LegacyPlaintext);
        }
        match self.home.read(Doc::Secrets).map_err(VaultError::Io)? {
            None => self.initialize(),
            Some(text) => {
                let envelope = parse_envelope(&text)?;
                let kek = self.source.load()?.ok_or(VaultError::Locked)?;
                let wrap = envelope.keyring.as_ref().ok_or(VaultError::Locked)?;
                let dek = unwrap_key(&kek, AAD_KEYRING, wrap)?;
                let entries = open_payload(&dek, &envelope.payload)?;
                Ok((envelope, dek, entries))
            }
        }
    }

    /// 目的：首次初始化：生成 DEK，包进 keyring KEK，写空载荷。
    fn initialize(&self) -> Result<(Envelope, Key, VaultEntries), VaultError> {
        let kek = match self.source.load()? {
            Some(key) => key,
            None => {
                let key = random_key().map_err(|_| VaultError::Crypto)?;
                self.source.store(&key)?;
                key
            }
        };
        let dek = random_key().map_err(|_| VaultError::Crypto)?;
        let envelope = Envelope {
            version: VERSION,
            key_id: KEY_ID.to_string(),
            keyring: Some(wrap_key(&kek, AAD_KEYRING, &dek)?),
            passphrase: None,
            payload: seal_payload(&dek, &VaultEntries::new())?,
        };
        self.write_envelope(&envelope)?;
        Ok((envelope, dek, VaultEntries::new()))
    }

    /// 目的：把信封写回登记处文档（Home 负责原子写与私密权限）。
    fn write_envelope(&self, envelope: &Envelope) -> Result<(), VaultError> {
        let text = serde_json::to_string_pretty(envelope).map_err(|_| VaultError::Corrupt)?;
        self.home.write(Doc::Secrets, &text).map_err(VaultError::Io)
    }
}

impl SecretStore for VaultStore {
    fn load(&self) -> Result<VaultEntries, VaultError> {
        let (envelope, key, entries) = self.load_envelope()?;
        let mut state = self.state.lock().expect("锁");
        state.key = Some(key);
        state.envelope = Some(envelope);
        Ok(entries)
    }

    fn save(&self, entries: &VaultEntries) -> Result<(), VaultError> {
        let mut state = self.state.lock().expect("锁");
        let key = state.key.as_ref().ok_or(VaultError::Locked)?;
        let payload = seal_payload(key, entries)?;
        let envelope = state.envelope.as_mut().ok_or(VaultError::Locked)?;
        envelope.payload = payload;
        let text = serde_json::to_string_pretty(envelope).map_err(|_| VaultError::Corrupt)?;
        self.home.write(Doc::Secrets, &text).map_err(VaultError::Io)
    }

    fn unlock(&self, passphrase: &str) -> Result<VaultEntries, VaultError> {
        let text = self
            .home
            .read(Doc::Secrets)
            .map_err(VaultError::Io)?
            .ok_or(VaultError::Corrupt)?;
        let envelope = parse_envelope(&text)?;
        let wrap = envelope.passphrase.as_ref().ok_or(VaultError::Locked)?;
        let salt = decode_array::<SALT_LEN>(&wrap.salt)?;
        let params = Argon2Params {
            m_kib: wrap.m_kib,
            t: wrap.t,
            p: wrap.p,
        };
        let kek =
            argon2id(passphrase.as_bytes(), &salt, &params).map_err(|_| VaultError::Crypto)?;
        let dek = unwrap_key(
            &kek,
            AAD_PASSPHRASE,
            &KeyWrap {
                nonce: wrap.nonce.clone(),
                ciphertext: wrap.ciphertext.clone(),
            },
        )?;
        let entries = open_payload(&dek, &envelope.payload)?;
        let mut state = self.state.lock().expect("锁");
        state.key = Some(dek);
        state.envelope = Some(envelope);
        Ok(entries)
    }

    fn init_with_passphrase(&self, passphrase: &str) -> Result<VaultEntries, VaultError> {
        if self
            .home
            .read(Doc::Secrets)
            .map_err(VaultError::Io)?
            .is_some()
        {
            return Err(VaultError::AlreadyInitialized);
        }
        if self
            .home
            .read(Doc::SecretsLegacy)
            .map_err(VaultError::Io)?
            .is_some()
        {
            return Err(VaultError::LegacyPlaintext);
        }
        let params = Argon2Params::default();
        let nonce = crate::kernel::api::crypto::random_nonce().map_err(|_| VaultError::Crypto)?;
        let salt: [u8; SALT_LEN] = nonce[..SALT_LEN]
            .try_into()
            .map_err(|_| VaultError::Crypto)?;
        let kek =
            argon2id(passphrase.as_bytes(), &salt, &params).map_err(|_| VaultError::Crypto)?;
        let dek = random_key().map_err(|_| VaultError::Crypto)?;
        let wrap = wrap_key(&kek, AAD_PASSPHRASE, &dek)?;
        let envelope = Envelope {
            version: VERSION,
            key_id: KEY_ID.to_string(),
            keyring: None,
            passphrase: Some(PassWrap {
                m_kib: params.m_kib,
                t: params.t,
                p: params.p,
                salt: B64.encode(salt),
                nonce: wrap.nonce,
                ciphertext: wrap.ciphertext,
            }),
            payload: seal_payload(&dek, &VaultEntries::new())?,
        };
        self.write_envelope(&envelope)?;
        let mut state = self.state.lock().expect("锁");
        state.key = Some(dek);
        state.envelope = Some(envelope);
        Ok(VaultEntries::new())
    }

    fn set_recovery(&self, passphrase: &str) -> Result<(), VaultError> {
        let mut state = self.state.lock().expect("锁");
        let key = state.key.as_ref().ok_or(VaultError::Locked)?;
        let params = Argon2Params::default();
        let nonce = crate::kernel::api::crypto::random_nonce().map_err(|_| VaultError::Crypto)?;
        let salt: [u8; SALT_LEN] = nonce[..SALT_LEN]
            .try_into()
            .map_err(|_| VaultError::Crypto)?;
        let kek =
            argon2id(passphrase.as_bytes(), &salt, &params).map_err(|_| VaultError::Crypto)?;
        let wrap = wrap_key(&kek, AAD_PASSPHRASE, key)?;
        let envelope = state.envelope.as_mut().ok_or(VaultError::Locked)?;
        envelope.passphrase = Some(PassWrap {
            m_kib: params.m_kib,
            t: params.t,
            p: params.p,
            salt: B64.encode(salt),
            nonce: wrap.nonce,
            ciphertext: wrap.ciphertext,
        });
        let text = serde_json::to_string_pretty(envelope).map_err(|_| VaultError::Corrupt)?;
        self.home.write(Doc::Secrets, &text).map_err(VaultError::Io)
    }

    fn clear_recovery(&self) -> Result<(), VaultError> {
        let mut state = self.state.lock().expect("锁");
        let envelope = state.envelope.as_mut().ok_or(VaultError::Locked)?;
        envelope.passphrase = None;
        let text = serde_json::to_string_pretty(envelope).map_err(|_| VaultError::Corrupt)?;
        self.home.write(Doc::Secrets, &text).map_err(VaultError::Io)
    }
}

fn parse_envelope(text: &str) -> Result<Envelope, VaultError> {
    serde_json::from_str(text).map_err(|_| {
        if text.contains("values:") || text.contains("module/") {
            VaultError::LegacyPlaintext
        } else {
            VaultError::Corrupt
        }
    })
}

fn wrap_key(kek: &Key, aad: &[u8], dek: &Key) -> Result<KeyWrap, VaultError> {
    let sealed = seal(kek, aad, dek.as_bytes()).map_err(|_| VaultError::Crypto)?;
    Ok(KeyWrap {
        nonce: B64.encode(sealed.nonce()),
        ciphertext: B64.encode(sealed.ciphertext()),
    })
}

fn unwrap_key(kek: &Key, aad: &[u8], wrap: &KeyWrap) -> Result<Key, VaultError> {
    let nonce = decode_array::<24>(&wrap.nonce)?;
    let ciphertext = B64
        .decode(&wrap.ciphertext)
        .map_err(|_| VaultError::Corrupt)?;
    let plain = open(kek, aad, &nonce, &ciphertext).map_err(|_| VaultError::Corrupt)?;
    if plain.len() != 32 {
        return Err(VaultError::Corrupt);
    }
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&plain);
    Ok(Key::from_bytes(bytes))
}

fn seal_payload(key: &Key, entries: &VaultEntries) -> Result<KeyWrap, VaultError> {
    let plain = Plain {
        version: 1,
        entries: entries
            .iter()
            .map(|(key, value)| PlainEntry {
                owner: key.owner.clone(),
                name: key.name.clone(),
                value: value.as_str().to_string(),
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&plain).map_err(|_| VaultError::Corrupt)?;
    let sealed = seal(key, AAD_PAYLOAD, &bytes).map_err(|_| VaultError::Crypto)?;
    Ok(KeyWrap {
        nonce: B64.encode(sealed.nonce()),
        ciphertext: B64.encode(sealed.ciphertext()),
    })
}

fn open_payload(key: &Key, wrap: &KeyWrap) -> Result<VaultEntries, VaultError> {
    let nonce = decode_array::<24>(&wrap.nonce)?;
    let ciphertext = B64
        .decode(&wrap.ciphertext)
        .map_err(|_| VaultError::Corrupt)?;
    let bytes = open(key, AAD_PAYLOAD, &nonce, &ciphertext).map_err(|_| VaultError::Corrupt)?;
    let plain: Plain = serde_json::from_slice(&bytes).map_err(|_| VaultError::Corrupt)?;
    let mut entries = BTreeMap::new();
    for entry in plain.entries {
        entries.insert(
            SecretKey {
                owner: entry.owner,
                name: entry.name,
            },
            Zeroizing::new(entry.value),
        );
    }
    Ok(entries)
}

fn decode_key(text: &str) -> Result<Key, VaultError> {
    let bytes = B64.decode(text).map_err(|_| VaultError::Corrupt)?;
    if bytes.len() != 32 {
        return Err(VaultError::Corrupt);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(Key::from_bytes(out))
}

fn decode_array<const N: usize>(text: &str) -> Result<[u8; N], VaultError> {
    let bytes = B64.decode(text).map_err(|_| VaultError::Corrupt)?;
    bytes.try_into().map_err(|_| VaultError::Corrupt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct Fixed(Mutex<Option<Key>>);
    impl VaultKeySource for Fixed {
        fn load(&self) -> Result<Option<Key>, VaultError> {
            Ok(self
                .0
                .lock()
                .expect("锁")
                .as_ref()
                .map(|k| Key::from_bytes(*k.as_bytes())))
        }
        fn store(&self, key: &Key) -> Result<(), VaultError> {
            *self.0.lock().expect("锁") = Some(Key::from_bytes(*key.as_bytes()));
            Ok(())
        }
    }

    #[test]
    fn envelope_helpers_round_trip_and_reject_tamper() {
        let kek = random_key().expect("key");
        let dek = random_key().expect("key");
        let wrap = wrap_key(&kek, AAD_KEYRING, &dek).expect("wrap");
        let back = unwrap_key(&kek, AAD_KEYRING, &wrap).expect("unwrap");
        assert_eq!(back.as_bytes(), dek.as_bytes());
        let mut bad = wrap.clone();
        bad.ciphertext = B64.encode([0u8; 48]);
        assert!(unwrap_key(&kek, AAD_KEYRING, &bad).is_err());
    }

    #[test]
    fn fixed_source_is_usable_for_initialization_shape() {
        let source = Arc::new(Fixed(Mutex::new(None)));
        assert!(source.load().expect("load").is_none());
        let key = random_key().expect("key");
        source.store(&key).expect("store");
        assert!(source.load().expect("load").is_some());
    }
}
