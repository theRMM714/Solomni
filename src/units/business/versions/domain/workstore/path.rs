//! 目的：共享区相对路径的展开与备份存储路径——`work_*` 提交计划与备份用。
//! 管：`expand_paths`；相对路径的校验与拼接（`clean_rel` / `validate_paths` / `join_rel`）经 `kernel::api::path` 重导出。
//! 不管：路径落在哪个根之内的校验由调用方在 `join_rel` 之后再判；备份内容的写入在 `workspace::detail`。
//! 联动：被 `merge.rs` 的提交计划与 `workspace/service` 消费（docs/workspace/README.md）；`clean_rel` / `join_rel` 本体在 `kernel::domain::path`（跨单元共用，tools 的 work_clone 同源取）。

use std::collections::BTreeSet;

pub use crate::kernel::api::path::{clean_rel, join_rel, validate_paths};

/// 目的：把 `paths`（文件或文件夹）展开成具体文件集合：路径本身是文件就取它，
///    是文件夹就取该前缀下的全部文件（available 是候选文件全集）。返回（展开后的路径，未命中的请求）。
pub fn expand_paths(paths: &[String], available: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut missing: Vec<String> = Vec::new();
    for raw in paths {
        let Ok(rel) = clean_rel(raw) else {
            missing.push(raw.clone());
            continue;
        };
        if available.contains(&rel) {
            out.insert(rel);
            continue;
        }
        let prefix = format!("{}/", rel);
        let hit = available.iter().any(|p| p.starts_with(&prefix));
        if hit {
            for p in available.iter().filter(|p| p.starts_with(&prefix)) {
                out.insert(p.clone());
            }
        } else {
            missing.push(rel);
        }
    }
    (out.into_iter().collect(), missing)
}
