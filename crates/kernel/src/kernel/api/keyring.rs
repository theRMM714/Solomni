//! 目的：平台密钥库的对外面——按 service/account 读写删一条密钥，返回稳定错误分类。
//! 管：`KeyringError` 与 `get` / `set` / `delete`；平台实现与 store 构造在 `detail::keyring`。
//! 不管：vault key 的生成、锁定策略、vault 格式与用户文案（在 `catalog::secrets`）。
//! 联动：`secrets` 的 key 来源与入口层只经这里取平台密钥。

pub use crate::kernel::detail::keyring::{KeyringError, delete, get, set};
