//! 目的：通用加密原语——随机密钥、XChaCha20-Poly1305 密封/打开、Argon2id 口令派生与内存清零。
//! 管：密钥与 nonce 的生成、AEAD 加解密、KDF 参数校验与派生；只返回值，不碰文件、不认业务。
//! 不管：vault 文件格式、密钥库、锁定策略、用户文案（都在 `catalog::secrets`）。
//! 联动：`kernel::api::crypto` 是对外面；`secrets` 的存储适配器与 `kernel` 自己的机制测试只用这里。

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use zeroize::{Zeroize, Zeroizing};

/// 目的：对称密钥长度（字节）。
pub const KEY_LEN: usize = 32;
/// 目的：XChaCha20-Poly1305 nonce 长度（字节）。
pub const NONCE_LEN: usize = 24;
/// 目的：口令派生盐长度（字节）。
pub const SALT_LEN: usize = 16;

/// 目的：加密原语的稳定错误分类；文案由调用方渲染。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoError {
    /// 目的：系统随机源失败。
    Random,
    /// 目的：AEAD 密封失败（参数/内存/实现错误）。
    Encrypt,
    /// 目的：AEAD 打开失败（错 key、篡改、截断或 AAD 不匹配）。
    Decrypt,
    /// 目的：KDF 失败（口令/盐/输出长度或参数非法）。
    Kdf,
    /// 目的：KDF 参数超出允许范围。
    InvalidParams,
}

/// 目的：32 字节对称密钥；Drop 时清零，Debug 不打印内容。
pub struct Key([u8; KEY_LEN]);

impl Key {
    /// 目的：从 32 字节构造密钥（调用方负责来源）；Drop 时清零。
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Key {
        Key(bytes)
    }

    /// 目的：取密钥原始字节（只读）。
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(***)")
    }
}

/// 目的：一次 AEAD 密封的结果：随机 nonce + 密文（含认证标签）。
pub struct Sealed {
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
}

impl Sealed {
    /// 目的：本次密封使用的 nonce。
    pub fn nonce(&self) -> &[u8; NONCE_LEN] {
        &self.nonce
    }
    /// 目的：密文（含认证标签）。
    pub fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }
}

/// 目的：Argon2id 的 KDF 参数（内存 KiB、迭代次数、并行度）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Params {
    /// 目的：内存开销（KiB）。
    pub m_kib: u32,
    /// 目的：迭代次数。
    pub t: u32,
    /// 目的：并行度。
    pub p: u32,
}

impl Default for Argon2Params {
    fn default() -> Self {
        Argon2Params {
            m_kib: 64 * 1024,
            t: 3,
            p: 1,
        }
    }
}

/// 目的：生成一个随机的 32 字节对称密钥。
pub fn random_key() -> Result<Key, CryptoError> {
    let mut bytes = [0u8; KEY_LEN];
    getrandom::fill(&mut bytes).map_err(|_| CryptoError::Random)?;
    Ok(Key(bytes))
}

/// 目的：生成一个随机 nonce（24 字节）。
pub fn random_nonce() -> Result<[u8; NONCE_LEN], CryptoError> {
    let mut bytes = [0u8; NONCE_LEN];
    getrandom::fill(&mut bytes).map_err(|_| CryptoError::Random)?;
    Ok(bytes)
}

/// 目的：用 XChaCha20-Poly1305 密封一段明文；nonce 由这里生成，调用方不需要自己管理。
/// 参数：`key` = 32 字节密钥；`aad` = 参与认证的明文头；`plaintext` = 待加密内容。
/// 返回：随机 nonce + 密文（含认证标签）。
pub fn seal(key: &Key, aad: &[u8], plaintext: &[u8]) -> Result<Sealed, CryptoError> {
    let nonce = random_nonce()?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).map_err(|_| CryptoError::Encrypt)?;
    let ciphertext = cipher
        .encrypt(
            &XNonce::try_from(&nonce[..]).map_err(|_| CryptoError::Encrypt)?,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Encrypt)?;
    Ok(Sealed { nonce, ciphertext })
}

/// 目的：用 XChaCha20-Poly1305 打开密文；认证失败一律是 `Decrypt`，不返回部分明文。
/// 参数：`key` = 32 字节密钥；`aad` = 与密封时相同的明文头；`nonce` / `ciphertext` = 密封输出。
/// 返回：清零包装的明文。
pub fn open(
    key: &Key,
    aad: &[u8],
    nonce: &[u8; NONCE_LEN],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).map_err(|_| CryptoError::Decrypt)?;
    let plaintext = cipher
        .decrypt(
            &XNonce::try_from(&nonce[..]).map_err(|_| CryptoError::Decrypt)?,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Decrypt)?;
    Ok(Zeroizing::new(plaintext))
}

/// 目的：用 Argon2id 从口令派生 32 字节密钥；参数先做范围校验，避免调用方把资源开到 DoS。
/// 参数：`passphrase` = 用户口令；`salt` = 16 字节随机盐；`params` = 内存/迭代/并行度。
/// 约束：m 在 8..=1_048_576 KiB，t 在 1..=64，p 在 1..=16；输出固定 32 字节。
pub fn argon2id(
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
    params: &Argon2Params,
) -> Result<Key, CryptoError> {
    if !(8..=1_048_576).contains(&params.m_kib)
        || !(1..=64).contains(&params.t)
        || !(1..=16).contains(&params.p)
    {
        return Err(CryptoError::InvalidParams);
    }
    let params = Params::new(params.m_kib, params.t, params.p, Some(KEY_LEN))
        .map_err(|_| CryptoError::InvalidParams)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon
        .hash_password_into(passphrase, salt, &mut out)
        .map_err(|_| CryptoError::Kdf)?;
    Ok(Key(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trips_and_rejects_tamper() {
        let key = random_key().expect("随机 key");
        let sealed = seal(&key, b"header", b"hello").expect("密封");
        let opened = open(&key, b"header", sealed.nonce(), sealed.ciphertext()).expect("打开");
        assert_eq!(&*opened, b"hello");

        let mut bad = sealed.ciphertext().to_vec();
        bad[0] ^= 1;
        assert!(
            open(&key, b"header", sealed.nonce(), &bad).is_err(),
            "篡改必须失败"
        );
        assert!(
            open(&key, b"other", sealed.nonce(), sealed.ciphertext()).is_err(),
            "AAD 不匹配必须失败"
        );
    }

    #[test]
    fn argon2id_is_deterministic_and_salt_separates() {
        let params = Argon2Params {
            m_kib: 8,
            t: 1,
            p: 1,
        };
        let a = argon2id(b"pw", &[1u8; SALT_LEN], &params).expect("派生");
        let b = argon2id(b"pw", &[1u8; SALT_LEN], &params).expect("派生");
        let c = argon2id(b"pw", &[2u8; SALT_LEN], &params).expect("派生");
        assert_eq!(a.as_bytes(), b.as_bytes());
        assert_ne!(a.as_bytes(), c.as_bytes());
    }

    #[test]
    fn argon2id_rejects_out_of_range_params() {
        let bad = Argon2Params {
            m_kib: 1,
            t: 1,
            p: 1,
        };
        assert!(matches!(
            argon2id(b"pw", &[0u8; SALT_LEN], &bad),
            Err(CryptoError::InvalidParams)
        ));
    }
}
