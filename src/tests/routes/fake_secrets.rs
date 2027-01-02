//! 目的：路由测试假入站面的 vault 状态面——每个状态视图请求只计数一次，不碰真实存储。
//! 管：FakeFaces 的 SecretOps 实现与 vault_state 调用计数。
//! 不管：真实 vault 失效 / 重载语义（tests::secrets）、路由契约（domain_state.rs）。
//! 联动：routes.rs 的 FakeFaces 计数器与 faces_of_fake 注入。

use super::FakeFaces;
use std::sync::atomic::Ordering;

impl crate::units::business::catalog::secrets::api::SecretOps for FakeFaces {
    fn status(&self) -> crate::units::business::catalog::secrets::api::SecretStatus {
        crate::units::business::catalog::secrets::api::SecretStatus::Unlocked
    }
    fn unlock(&self, _passphrase: &str) -> Result<(), String> {
        Ok(())
    }
    fn init_with_passphrase(&self, _passphrase: &str) -> Result<(), String> {
        Err("没有配置隐秘字段的存储".to_string())
    }
    fn set_recovery(&self, _passphrase: &str) -> Result<(), String> {
        Err("没有配置隐秘字段的存储".to_string())
    }
    fn clear_recovery(&self) -> Result<(), String> {
        Ok(())
    }
    fn declared(
        &self,
    ) -> Result<Vec<crate::units::business::catalog::secrets::api::SecretView>, String> {
        Ok(Vec::new())
    }
    fn set(
        &self,
        _owner: &crate::units::business::catalog::secrets::api::SecretOwner,
        _name: &str,
        _value: &str,
    ) -> Result<(), String> {
        Err("没有配置隐秘字段的存储".to_string())
    }
    fn clear(
        &self,
        _owner: &crate::units::business::catalog::secrets::api::SecretOwner,
        _name: &str,
    ) -> Result<(), String> {
        Ok(())
    }
    fn resolve(&self, _module: &str) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }
    fn provider_key(&self, _provider: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn provider_configured(&self, _provider: &str) -> bool {
        false
    }
    fn redact(&self, _module: &str, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    fn vault_state(&self) -> crate::units::business::catalog::secrets::api::VaultStateView {
        self.vault_state_calls.fetch_add(1, Ordering::SeqCst);
        crate::units::business::catalog::secrets::api::VaultStateView {
            status: crate::units::business::catalog::secrets::api::SecretStatus::Unlocked,
            version: 0,
            error: None,
            configured_connections: Vec::new(),
        }
    }
}
