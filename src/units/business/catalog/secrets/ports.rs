//! 目的：隐秘字段的出站端口（只有 service.rs 持有，R12）：加密 vault 的读、写与口令解锁。
//! 管：`SecretStore` 的形状——读出条目、整表写回、用恢复口令解出条目。
//! 不管：加密算法与 keyring（kernel）、vault 格式（detail 实现）、字段声明（modules）。
//! 联动：实现见 `detail/vault.rs`；由 `service.rs` 消费。

use crate::units::business::catalog::secrets::api::{VaultEntries, VaultError};

/// 目的：加密 vault 的持久化端口（键 = owner + 字段名）。
pub trait SecretStore: Send + Sync {
    /// 目的：当前磁盘 vault 内容摘要（不返回明文）；None = 文件不存在；默认不支持摘要。
    fn fingerprint(&self) -> Result<Option<String>, VaultError> {
        Ok(None)
    }
    /// 目的：该存储是否支持磁盘外部修改检测。
    fn tracks_fingerprint(&self) -> bool {
        false
    }
    /// 目的：使内存中的 DEK / 信封缓存立即失效（不触碰磁盘）。
    fn invalidate(&self) {}
    /// 目的：读出全部条目；文件不存在 = 空表并完成初始化；解不开 = 稳定错误。
    fn load(&self) -> Result<VaultEntries, VaultError>;
    /// 目的：整表加密写回；Locked / 未解锁时拒绝。
    fn save(&self, entries: &VaultEntries) -> Result<(), VaultError>;
    /// 目的：用恢复口令解出条目；成功后可继续 `save`。
    fn unlock(&self, passphrase: &str) -> Result<VaultEntries, VaultError>;
    /// 目的：显式重新加载磁盘上已存在的 vault（缺失 = Missing，不隐式初始化）。
    fn reload(&self) -> Result<VaultEntries, VaultError> {
        self.load()
    }
    /// 目的：首次用恢复口令创建 vault（没有 keychain 时的显式初始化）；已有文件 = 拒绝。
    fn init_with_passphrase(&self, passphrase: &str) -> Result<VaultEntries, VaultError>;
    /// 目的：给当前 DEK 加一份恢复口令包裹（需要 vault 已解锁）。
    fn set_recovery(&self, passphrase: &str) -> Result<(), VaultError>;
    /// 目的：删除恢复口令包裹；keychain 主路径保留。
    fn clear_recovery(&self) -> Result<(), VaultError>;
}
