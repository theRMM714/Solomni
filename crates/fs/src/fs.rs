//! 目的：文件写与事务的对外面——同一把锁、锁内比对旧版本、暂存后一次发布、失败整体回滚。
//! 管：`Expect` / `Fault` / `FS_*` 形状，`LockSpace`（锁目录 + 有界等待 + 按落点身份派生锁名）、`Tx`（`read` / `stage` / `commit`）、一次性 `write` / `write_private` / `transact_with`、流式 `stream_into`、`append`、`ensure_dir` / `remove_tree` / `copy_file` / `move_file` / `read_string` / `file_len` / `path_is_file` / `within`，以及私密文件权限 `restrict_private_file`。
//! 不管：准不准写、写什么内容与版本语义（由调用方决定）；锁文件放在哪个目录（由调用方注入 `LockSpace`）。
//! 联动：`solomni-kernel` 的 `api::fs` 转发本面；锁在 `crates/fs/src/lock.rs`，摘要与落点身份在 `crates/fs/src/hash.rs` / `crates/fs/src/locus.rs`，实现在 `crates/fs/src/fs/detail.rs`。

mod detail;
mod private;
mod shape;
#[cfg(test)]
mod tests;

pub use detail::{
    LockSpace, Tx, append, copy_file, ensure_dir, file_len, install_lock_space, move_file,
    path_is_file, read_string, remove_tree, stream_into, transact_with, within, write,
    write_private,
};
pub use private::restrict_private_file;
pub use shape::{
    Expect, FS_DUPLICATE_PATH, FS_EXISTS, FS_IO, FS_LOCKED, FS_MISSING, FS_OUTSIDE, FS_STALE, Fault,
};
