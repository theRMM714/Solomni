//! 目的：加密原语的对外面——随机 key/nonce、XChaCha20-Poly1305 密封/打开、Argon2id 派生。
//! 管：稳定类型与函数；实现与测试在 `domain::crypto`。
//! 不管：vault 格式、密钥库、锁定策略与用户文案（在 `catalog::secrets`）。
//! 联动：`secrets` 的存储适配器与 `kernel` 内部机制只经这里取原语。

pub use crate::kernel::domain::crypto::{
    Argon2Params, CryptoError, KEY_LEN, Key, NONCE_LEN, SALT_LEN, Sealed, argon2id, open,
    random_key, random_nonce, seal,
};
