//! 目的：`solomni work clone` 的实现——把 upstream 分支的当前工作树忠实拷进本分支 .clone/<label>。
//! 管：单层 label / path 校验、活态树遍历（含未跟踪与点文件，不剪 ignore）、磁盘余量守卫、逐文件复制与回执；clean 直接删副本。
//! 不管：copy 机制（内核 api::fs）、提交 / refs / 对象库（本命令不写任何版本对象）。
//! 联动：cli.rs 的 cmd_clone 调用；服务实例查询走 WorkService::load 的 WorkMeta。

use serde::Serialize;
use solomni_kernel::kernel::api::path::clean_rel;
use std::path::{Path, PathBuf};

use crate::service::WorkService;

const CLONE_DIR: &str = ".clone";
const MIN_FREE_PERCENT: u128 = 15;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CloneReport {
    pub label: String,
    pub dir: String,
    pub copied: usize,
    pub bytes: u64,
    pub skipped: usize,
    pub missing: Vec<String>,
    pub method: String,
    pub cleaned: bool,
}

/// 目的：把 upstream 的活态工作树（可选 paths 子集）拷到当前 work 的 .clone/<label>；clean 则删该副本。
pub(crate) fn run(
    service: &WorkService,
    home: &Path,
    label_raw: Option<&str>,
    paths_raw: &[String],
    clean: bool,
) -> Result<CloneReport, String> {
    let label = validate_label(label_raw.unwrap_or("test"))?;
    let meta = service.load(home)?;
    let root = PathBuf::from(&meta.root);
    let target = root.join(CLONE_DIR).join(&label);
    if clean {
        let existed = target.is_dir();
        if existed {
            solomni_kernel::kernel::api::fs::remove_tree(&target).map_err(|f| f.message)?;
        }
        return Ok(CloneReport {
            label,
            dir: display_path(&root, &target),
            copied: 0,
            bytes: 0,
            skipped: 0,
            missing: Vec::new(),
            method: "none".to_string(),
            cleaned: existed,
        });
    }
    let upstream = meta.upstream.clone().ok_or_else(|| {
        "这个 work 没有设置 upstream，无法 clone；先用 solomni work set-upstream <地址>".to_string()
    })?;
    let up_meta = service.load(Path::new(&upstream))?;
    let source = PathBuf::from(&up_meta.root);
    let paths: Vec<String> = paths_raw
        .iter()
        .map(|raw| clean_rel(raw))
        .collect::<Result<_, _>>()?;

    let mut ignored_errors = 0usize;
    let entries = walk_files(&source, &mut ignored_errors)?;
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut matched: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (rel, bytes) in entries {
        let include = if paths.is_empty() {
            true
        } else {
            let mut hit = false;
            for p in &paths {
                if rel == *p || rel.starts_with(&format!("{p}/")) {
                    matched.insert(p.clone());
                    hit = true;
                }
            }
            hit
        };
        if include {
            files.push((rel, bytes));
        }
    }
    let missing: Vec<String> = paths
        .iter()
        .filter(|p| !matched.contains(*p))
        .cloned()
        .collect();
    let estimate: u64 = files.iter().map(|(_, b)| *b).sum();
    if let Some((total, free)) = solomni_kernel::kernel::api::fs::total_free(&root)
        && !headroom_ok(total, free, estimate)
    {
        return Err(format!(
            "磁盘余量不足：要拷贝 {estimate} 字节，剩余 {free}/{total}；clone 后剩余必须 >= {MIN_FREE_PERCENT}%。已有副本保留不动。"
        ));
    }
    // 守卫过后才清旧副本，忠实快照不留旧文件。
    if target.is_dir() {
        solomni_kernel::kernel::api::fs::remove_tree(&target).map_err(|f| f.message)?;
    }
    let mut copied = 0usize;
    let mut bytes = 0u64;
    let mut reflink = 0usize;
    for (rel, size) in &files {
        let from = source.join(rel);
        let to = target.join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("建目录失败（{}）：{e}", parent.display()))?;
        }
        if solomni_kernel::kernel::api::fs::clone_file(&from, &to) {
            reflink += 1;
        } else {
            std::fs::copy(&from, &to).map_err(|e| format!("复制失败（{rel}）：{e}"))?;
        }
        copied += 1;
        bytes += size;
    }
    let method = if copied == 0 {
        "none"
    } else if reflink == copied {
        "cow"
    } else if reflink == 0 {
        "copy"
    } else {
        "mixed"
    };
    Ok(CloneReport {
        label,
        dir: display_path(&root, &target),
        copied,
        bytes,
        skipped: ignored_errors,
        missing,
        method: method.to_string(),
        cleaned: false,
    })
}

fn validate_label(raw: &str) -> Result<String, String> {
    let label = clean_rel(raw.trim()).map_err(|e| format!("副本名不合法：{e}"))?;
    if label.is_empty() || label.contains('/') || label.contains('\\') {
        return Err("副本名只允许单层名字：不得为空，不得含路径分隔符或 ..".to_string());
    }
    Ok(label)
}

fn display_path(root: &Path, target: &Path) -> String {
    target
        .strip_prefix(root)
        .map(solomni_kernel::kernel::api::path::slash)
        .unwrap_or_else(|_| solomni_kernel::kernel::api::path::slash(target))
}

fn headroom_ok(total: u64, free: u64, estimate: u64) -> bool {
    if total == 0 {
        return true;
    }
    let after = free.saturating_sub(estimate) as u128;
    after * 100 >= (total as u128) * MIN_FREE_PERCENT
}

/// 目的：列 upstream 当前树里全部普通文件（含点文件和 ignore 名单里的依赖；不跟符号链接）。
fn walk_files(root: &Path, errors: &mut usize) -> Result<Vec<(String, u64)>, String> {
    let builder = ignore::WalkBuilder::new(root);
    let mut builder = builder;
    builder
        .hidden(false)
        .ignore(false)
        .git_ignore(false)
        .git_exclude(false)
        .git_global(false)
        .parents(false)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_path(|a, b| a.cmp(b));
    let mut out = Vec::new();
    for item in builder.build() {
        let ent = match item {
            Ok(ent) => ent,
            Err(_) => {
                *errors += 1;
                continue;
            }
        };
        if ent.depth() == 0 {
            continue;
        }
        if !ent.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let rel = ent
            .path()
            .strip_prefix(root)
            .map_err(|_| format!("遍历结果不在根内：{}", ent.path().display()))?;
        let size = ent.metadata().map(|m| m.len()).unwrap_or(0);
        out.push((solomni_kernel::kernel::api::path::slash(rel), size));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}
