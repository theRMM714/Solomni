//! 目的：隐秘字段的机制实现（只有组合根能构造）。
//! 管：加密 vault 的文件落盘实现 `VaultStore` 与平台 keychain 来源 `OsKeyring`。
//! 不管：端口定义（在 ports）；声明解析（在 modules）；锁定状态与文案（在 service）。
//! 联动：由 service.rs 经 `SecretStore` 端口消费。

pub mod vault;

pub use vault::{OsKeyring, VaultStore};
