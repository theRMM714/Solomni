//! 目的：平台密钥库的真实边界用例——可用时写读删一条测试凭据，不可用时如实跳过。
//! 管：Windows Credential Manager / macOS Keychain / Linux Secret Service 的入口是否真的可写。
//! 不管：vault 信封（在 `tests::detail::vault`）；无 keychain 的锁定语义（在 `tests::secrets`）。
//! 联动：`kernel::api::keyring`；平台实现在 `crates/kernel/src/kernel/detail/keyring.rs`。

use crate::kernel::api::keyring::{self, KeyringError};

#[test]
fn platform_keyring_round_trips_when_available() {
    let service = "solomni.test.keyring";
    let account = format!("probe-{}", std::process::id());
    match keyring::get(service, &account) {
        Err(KeyringError::Unavailable | KeyringError::Locked) => {
            eprintln!("[跳过] 平台密钥库不可用或已锁定");
            return;
        }
        Ok(_) => {}
        Err(error) => panic!("密钥库读取失败：{:?}", error),
    }
    keyring::set(service, &account, "probe-value").expect("写测试凭据");
    let value = keyring::get(service, &account).expect("读测试凭据");
    assert_eq!(value.as_deref().map(String::as_str), Some("probe-value"));
    keyring::delete(service, &account).expect("删测试凭据");
    assert!(keyring::get(service, &account).expect("删除后读").is_none());
}
