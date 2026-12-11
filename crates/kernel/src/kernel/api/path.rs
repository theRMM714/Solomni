//! 目的：路径书写的对外面——斜杠形式、本机原生前缀还原、UNC 判定、共享区相对路径的校验与拼接。
//! 管：`slash` / `native` / `is_unc` / `unc_parts` / `clean_rel` / `validate_paths` / `join_rel`。
//! 不管：落点身份（那是 `api::locus` 的事）。
//! 联动：单元侧经本面取；内核内部直接取 `domain::path`。

pub use crate::kernel::domain::path::{
    clean_rel, is_unc, join_rel, native, slash, unc_parts, validate_paths,
};
