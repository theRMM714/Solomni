//! 目的：产品无关的通用文件原语——锁内事务写、内容指纹（SHA-256）、跨进程文件锁、落点身份与文件权限。
//! 管：`fs`（`Expect` / `Fault` / `FS_*`、`LockSpace`、事务写与文件操作）、`hash`（`Sha256` / `content_hash` / `is_content_hash`）、`lock`（跨进程文件锁）、`locus`（落点身份）与 `path`（UNC 形态）。
//! 不管：准不准写、写什么内容、版本语义、产品的锁目录与路径布局（由调用方决定）；任何产品语义。
//! 联动：`solomni-kernel` 依赖本 crate 并经 `kernel::api::{fs,hash,lock,locus}` 转发；文件工具等可复用库可直接依赖 `solomni-fs`。

pub mod fs;
pub mod hash;
pub mod lock;
pub mod locus;
pub mod path;

#[cfg(test)]
pub(crate) mod testkit;
