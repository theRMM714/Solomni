//! 目的：secrets 子业务的纯值——owner、条目键、vault 状态与存储错误分类。
//! 管：谁的密钥（module / provider）、键的排序、锁定状态与 `VaultError`；不碰文件、不碰 keyring。
//! 不管：加密实现（kernel）、vault 文件格式（detail）、用户文案（service）。
//! 联动：`api.rs` 的 `SecretView`、`ports.rs` 的 `SecretStore` 与 `service.rs` 的状态都用这里的形状。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// 目的：一条密钥的归属：模块自己的字段、LLM 供应商的 `api_key`，或核心级 MCP 连接的 `api_key`。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum SecretOwner {
    /// 目的：模块声明的隐秘字段。
    Module(String),
    /// 目的：供应商通道密钥（只在核心内存里用，不注入模块进程）。
    Provider(String),
    /// 目的：核心级 MCP 连接密钥（只用于送进连接适配器，不进入登记处、提示词或模块进程）。
    Connection(String),
}

impl SecretOwner {
    /// 目的：归属的种类标签（`module` / `provider` / `connection`）。
    pub fn kind(&self) -> &'static str {
        match self {
            SecretOwner::Module(_) => "module",
            SecretOwner::Provider(_) => "provider",
            SecretOwner::Connection(_) => "connection",
        }
    }

    /// 目的：归属的 id（模块 id 或供应商 id）。
    pub fn id(&self) -> &str {
        match self {
            SecretOwner::Module(id) | SecretOwner::Provider(id) | SecretOwner::Connection(id) => id,
        }
    }
}

/// 目的：vault 里的一条键：owner + 字段名（provider 固定用 `api_key`）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SecretKey {
    /// 目的：归属。
    pub owner: SecretOwner,
    /// 目的：字段名。
    pub name: String,
}

/// 目的：vault 的内存形状（键 → 值）；只在 service 与存储适配器之间传。
pub type VaultEntries = BTreeMap<SecretKey, Zeroizing<String>>;

/// 目的：vault 的对外状态；Locked 时一切涉密操作都必须先拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretStatus {
    /// 目的：vault 存在但当前解不开（keychain 不可用/锁定，或需要恢复口令）。
    Locked,
    /// 目的：已解锁，值在内存里。
    Unlocked,
    /// 目的：磁盘 vault 在内存缓存之外被修改 / 删除 / 替换；旧缓存已失效，必须显式重新加载或解锁。
    Stale,
}

/// 目的：存储与解锁的稳定错误分类；用户文案由 service 渲染。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    /// 目的：平台密钥库不可用（headless / 无 Secret Service / 无 keychain）。
    Unavailable,
    /// 目的：密钥库存在但当前不可访问（集合锁定 / 权限拒绝）。
    Locked,
    /// 目的：发现旧明文 `secrets.yaml` / `providers.yaml` 的 key，拒绝自动读取。
    LegacyPlaintext,
    /// 目的：vault 文件损坏、版本不认识或认证失败。
    Corrupt,
    /// 目的：vault 已经存在，不能再初始化覆盖。
    AlreadyInitialized,
    /// 目的：文件读写失败；消息只给诊断，不含值。
    Io(String),
    /// 目的：加密原语失败。
    Crypto,
    /// 目的：磁盘 vault 已与内存缓存不一致，拒绝用旧信封覆盖。
    Stale,
    /// 目的：显式重新加载时 vault 文件不存在。
    Missing,
}
