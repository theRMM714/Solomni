//! 目的：平台密钥库的机制实现——Windows Credential Manager / macOS Keychain / Linux Secret Service。
//! 管：把 service/account 映射到平台条目，读写删一条密钥；把平台错误收敛成稳定分类。
//! 不管：key 从哪来、锁定策略、vault 格式与用户文案（在 `catalog::secrets`）。
//! 联动：`kernel::api::keyring` 是对外面；入口层只经这里取平台 key。

use zeroize::Zeroizing;

/// 目的：密钥库的稳定错误分类；文案由调用方渲染。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyringError {
    /// 目的：本机没有可用的密钥库，或平台条目存储不可用。
    Unavailable,
    /// 目的：密钥库存在但当前不可访问（登录集合锁定 / 权限拒绝）。
    Locked,
    /// 目的：其它平台错误（条目格式、长度、未知实现）。
    Other,
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
use keyring_core::{CredentialStore, Entry};
#[cfg(not(all(unix, not(target_os = "macos"))))]
use std::sync::Arc;

#[cfg(not(all(unix, not(target_os = "macos"))))]
/// 目的：把一个平台的 keyring 错误收敛成稳定分类。
fn classify(error: keyring_core::Error) -> KeyringError {
    match error {
        keyring_core::Error::NoStorageAccess(_) => KeyringError::Locked,
        keyring_core::Error::PlatformFailure(_) | keyring_core::Error::NoDefaultStore => {
            KeyringError::Unavailable
        }
        keyring_core::Error::NotSupportedByStore(_) => KeyringError::Unavailable,
        _ => KeyringError::Other,
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
/// 目的：读一条平台密钥；不存在返回 `None`，不把“没有”当错误。
pub fn get(service: &str, account: &str) -> Result<Option<Zeroizing<String>>, KeyringError> {
    match entry(service, account)?.get_password() {
        Ok(value) => Ok(Some(Zeroizing::new(value))),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(error) => Err(classify(error)),
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
/// 目的：写入一条平台密钥；已存在则覆盖。
pub fn set(service: &str, account: &str, value: &str) -> Result<(), KeyringError> {
    entry(service, account)?
        .set_password(value)
        .map_err(classify)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
/// 目的：删除一条平台密钥；本来就不存在也算成功。
pub fn delete(service: &str, account: &str) -> Result<(), KeyringError> {
    match entry(service, account)?.delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
        Err(error) => Err(classify(error)),
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
/// 目的：在平台默认 store 里取一个具名条目。
fn entry(service: &str, account: &str) -> Result<Entry, KeyringError> {
    let store = platform_store()?;
    Entry::new_in_store(&store, service, account).map_err(classify)
}

#[cfg(windows)]
fn platform_store() -> Result<Arc<CredentialStore>, KeyringError> {
    let store: Arc<CredentialStore> =
        windows_native_keyring_store::Store::new().map_err(classify)?;
    Ok(store)
}

#[cfg(target_os = "macos")]
fn platform_store() -> Result<Arc<CredentialStore>, KeyringError> {
    let store: Arc<CredentialStore> =
        apple_native_keyring_store::keychain::Store::new().map_err(classify)?;
    Ok(store)
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use super::{KeyringError, Zeroizing};
    use secret_service::EncryptionType;
    use secret_service::blocking::SecretService;
    use std::collections::HashMap;

    fn attributes<'a>(service: &'a str, account: &'a str) -> HashMap<&'a str, &'a str> {
        HashMap::from([("service", service), ("username", account)])
    }

    pub fn get(service: &str, account: &str) -> Result<Option<Zeroizing<String>>, KeyringError> {
        let ss =
            SecretService::connect(EncryptionType::Dh).map_err(|_| KeyringError::Unavailable)?;
        let found = ss
            .search_items(attributes(service, account))
            .map_err(|_| KeyringError::Unavailable)?;
        let item = match found.unlocked.first() {
            Some(item) => item,
            None => match found.locked.first() {
                Some(item) => {
                    item.unlock().map_err(|_| KeyringError::Locked)?;
                    item
                }
                None => return Ok(None),
            },
        };
        let secret = item.get_secret().map_err(|_| KeyringError::Other)?;
        let text = String::from_utf8(secret).map_err(|_| KeyringError::Other)?;
        Ok(Some(Zeroizing::new(text)))
    }

    pub fn set(service: &str, account: &str, value: &str) -> Result<(), KeyringError> {
        let ss =
            SecretService::connect(EncryptionType::Dh).map_err(|_| KeyringError::Unavailable)?;
        let collection = ss
            .get_default_collection()
            .map_err(|_| KeyringError::Unavailable)?;
        let label = format!("{}:{}", service, account);
        collection
            .create_item(
                &label,
                attributes(service, account),
                value.as_bytes(),
                true,
                "text/plain",
            )
            .map_err(|_| KeyringError::Other)?;
        Ok(())
    }

    pub fn delete(service: &str, account: &str) -> Result<(), KeyringError> {
        let ss =
            SecretService::connect(EncryptionType::Dh).map_err(|_| KeyringError::Unavailable)?;
        let found = ss
            .search_items(attributes(service, account))
            .map_err(|_| KeyringError::Unavailable)?;
        for item in found.unlocked.iter().chain(found.locked.iter()) {
            item.delete().map_err(|_| KeyringError::Other)?;
        }
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
/// 目的：读一条 Linux Secret Service 条目。
pub fn get(service: &str, account: &str) -> Result<Option<Zeroizing<String>>, KeyringError> {
    linux::get(service, account)
}

#[cfg(all(unix, not(target_os = "macos")))]
/// 目的：写入一条 Linux Secret Service 条目。
pub fn set(service: &str, account: &str, value: &str) -> Result<(), KeyringError> {
    linux::set(service, account, value)
}

#[cfg(all(unix, not(target_os = "macos")))]
/// 目的：删除 Linux Secret Service 条目。
pub fn delete(service: &str, account: &str) -> Result<(), KeyringError> {
    linux::delete(service, account)
}

#[cfg(test)]
mod tests {
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    use super::KeyringError;
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    use super::classify;

    #[cfg(not(all(unix, not(target_os = "macos"))))]
    #[test]
    fn locked_storage_is_distinct_from_unavailable() {
        assert_eq!(
            classify(keyring_core::Error::NoStorageAccess(Box::new(
                std::io::Error::other("locked")
            ))),
            KeyringError::Locked
        );
        assert_eq!(
            classify(keyring_core::Error::NoDefaultStore),
            KeyringError::Unavailable
        );
    }
}
