//! 目的：work 的通用纯逻辑与安全文件原语——路径校验、目录遍历、内容扫描、树比较与提交点 id。
//! 管：walk / scan / 对象原子写与安全读 / tree_changes / working_changes / status_parts / 媒体提示。
//! 不管：work 配置与生命周期（local.rs）；三方合并（merge.rs）；CLI 渲染。
//! 联动：local.rs 的所有用例经这里碰盘；rules.rs 提供过滤判定。

use crate::api::{Change, ChangeKind};
use crate::merge::Tree;
use crate::rules::Rules;
use solomni_kernel::kernel::api::hash::{Sha256, content_hash};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub use solomni_kernel::kernel::api::path::slash as slash_path;
pub use solomni_kernel::kernel::api::path::{clean_rel, validate_paths};

const CHUNK: usize = 64 * 1024;

/// 目的：绝对化路径（不要求存在）；后续所有配置都存绝对路径。
pub fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("无法解析路径 {}：{}", path.display(), e))
}

/// 目的：把路径写成斜杠形式（跨平台一致）。
pub fn slash(path: &Path) -> String {
    slash_path(path)
}

/// 目的：两棵树的差异（按字典序）。
pub fn tree_changes(before: &Tree, after: &Tree) -> Vec<Change> {
    let mut paths: BTreeSet<&String> = BTreeSet::new();
    paths.extend(before.keys());
    paths.extend(after.keys());
    let mut out = Vec::new();
    for path in paths {
        let b = before.get(path);
        let a = after.get(path);
        if b == a {
            continue;
        }
        out.push(Change {
            path: path.clone(),
            kind: match (b, a) {
                (None, Some(_)) => ChangeKind::Add,
                (Some(_), None) => ChangeKind::Delete,
                _ => ChangeKind::Modify,
            },
            hash: a.cloned().unwrap_or_default(),
        });
    }
    out
}

/// 目的：工作树相对参照树的差异（只看受管路径；删除/修改/内容不同）。
pub fn working_changes(reference: &Tree, disk: &BTreeMap<String, String>) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, r) in reference {
        let d = disk.get(path);
        if Some(r) == d {
            continue;
        }
        out.push(Change {
            path: path.clone(),
            kind: match d {
                None => ChangeKind::Delete,
                _ => ChangeKind::Modify,
            },
            hash: d.cloned().unwrap_or_default(),
        });
    }
    out
}

/// 目的：三段状态——暂存对本地头、工作树对参照、未跟踪（可见文件里不在头也不在暂存）。
pub fn status_parts(
    head: &Tree,
    staged: Option<&Tree>,
    disk: &BTreeMap<String, String>,
    visible: &BTreeSet<String>,
) -> (Vec<Change>, Vec<Change>, Vec<String>) {
    let staged_changes = match staged {
        Some(t) => tree_changes(head, t),
        None => Vec::new(),
    };
    let reference = staged.unwrap_or(head);
    let unstaged = working_changes(reference, disk);
    let untracked = visible
        .iter()
        .filter(|p| !head.contains_key(*p) && !staged.is_some_and(|t| t.contains_key(*p)))
        .cloned()
        .collect();
    (staged_changes, unstaged, untracked)
}

/// 目的：把一条相对路径的父链逐层检查，拒绝符号链接逃逸；返回拼接后的安全路径。
pub fn safe_under(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let clean = clean_rel(rel)?;
    let parts: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    let mut cur = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        cur.push(part);
        if i + 1 < parts.len() || parts.len() == 1 {
            match fs::symlink_metadata(&cur) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(format!("路径经过符号链接，拒绝读写：{}", clean));
                }
                _ => {}
            }
        }
    }
    Ok(cur)
}

/// 目的：按规则递归列出工作根下的可见普通文件（相对路径、/ 分隔、排序；不跟随符号链接）。
/// 约束：被忽略的目录整棵剪掉；目录本身不算内容。
pub fn walk_visible(root: &Path, rules: &Rules) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    walk_dir(root, "", rules, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_dir(dir: &Path, prefix: &str, rules: &Rules, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("读目录失败 {}：{}", dir.display(), e))?;
    let mut names: Vec<(String, PathBuf, fs::FileType)> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("读目录项失败 {}：{}", dir.display(), e))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let ft = entry
            .file_type()
            .map_err(|e| format!("读文件类型失败 {}：{}", path.display(), e))?;
        names.push((name, path, ft));
    }
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path, ft) in names {
        if ft.is_symlink() {
            continue;
        }
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{}/{}", prefix, name)
        };
        if ft.is_dir() {
            if rules.is_ignored(&rel, true) {
                continue;
            }
            walk_dir(&path, &rel, rules, out)?;
        } else if ft.is_file() {
            if rules.is_ignored(&rel, false) {
                continue;
            }
            out.push(rel);
        }
    }
    Ok(())
}

/// 目的：扫描文件内容（分块）：SHA-256、字节数与可选文本预览。
pub struct Scan {
    pub hash: String,
    pub size: u64,
    pub text: Option<String>,
    pub binary: bool,
}

pub fn scan_file(path: &Path, preview_limit: Option<usize>) -> Result<Scan, String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("打开文件失败 {}：{}", path.display(), e))?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; CHUNK];
    let mut preview = Vec::new();
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读文件失败 {}：{}", path.display(), e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
        if let Some(limit) = preview_limit
            && preview.len() < limit
        {
            let take = (limit - preview.len()).min(n);
            preview.extend_from_slice(&buf[..take]);
        }
    }
    let hash = hasher.finish_hex();
    let (text, _truncated, binary) = match preview_limit {
        None => (None, false, false),
        Some(_) => {
            if preview.contains(&0) {
                (None, false, true)
            } else {
                match std::str::from_utf8(&preview) {
                    Ok(t) => {
                        let truncated = size > preview.len() as u64;
                        (Some(t.to_string()), truncated, false)
                    }
                    Err(_) => (None, false, true),
                }
            }
        }
    };
    Ok(Scan {
        hash,
        size,
        text,
        binary,
    })
}

/// 目的：把源文件流式写入对象库（原子 rename）；对象已存在不重写。返回内容指纹与大小。
/// 约束：超过上限整次拒绝；对象名只由实际内容决定。
pub fn ingest_file(objects: &Path, source: &Path, max_bytes: u64) -> Result<(String, u64), String> {
    fs::create_dir_all(objects).map_err(|e| format!("建对象目录失败：{}", e))?;
    let tmp = objects.join(format!(".tmp-{}-{}", std::process::id(), nanos()));
    let mut src =
        fs::File::open(source).map_err(|e| format!("打开文件失败 {}：{}", source.display(), e))?;
    let mut dst = fs::File::create(&tmp).map_err(|e| format!("创建对象临时文件失败：{}", e))?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; CHUNK];
    let result = (|| -> Result<(), String> {
        loop {
            let n = src
                .read(&mut buf)
                .map_err(|e| format!("读文件失败：{}", e))?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > max_bytes {
                return Err(format!(
                    "文件过大：{}（上限 {} 字节）",
                    source.display(),
                    max_bytes
                ));
            }
            hasher.update(&buf[..n]);
            dst.write_all(&buf[..n])
                .map_err(|e| format!("写对象失败：{}", e))?;
        }
        dst.sync_all().map_err(|e| format!("同步对象失败：{}", e))?;
        Ok(())
    })();
    drop(dst);
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let hash = hasher.finish_hex();
    let dest = objects.join(&hash);
    if dest.exists() {
        let _ = fs::remove_file(&tmp);
    } else {
        fs::rename(&tmp, &dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("落对象失败：{}", e)
        })?;
    }
    Ok((hash, size))
}

/// 目的：按内容对象把文件铺到工作根下的相对路径（安全、原子替换）。
pub fn copy_object(objects: &Path, hash: &str, root: &Path, rel: &str) -> Result<(), String> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("对象指纹不合法：{}", hash));
    }
    let src = objects.join(hash);
    let dest = safe_under(root, rel)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("建父目录失败：{}", e))?;
    }
    let tmp = dest.with_file_name(format!(
        ".{}.tmp-{}-{}",
        dest.file_name().and_then(|s| s.to_str()).unwrap_or("work"),
        std::process::id(),
        nanos()
    ));
    fs::copy(&src, &tmp).map_err(|e| format!("复制对象失败：{}", e))?;
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("铺文件失败：{}", e)
    })?;
    Ok(())
}

/// 目的：删除工作根下的一条受管路径（不存在幂等）；不跟随符号链接。
pub fn remove_under(root: &Path, rel: &str) -> Result<(), String> {
    let path = safe_under(root, rel)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除文件失败 {}：{}", path.display(), e)),
    }
}

/// 目的：把一份字节写到工作根下（安全、原子替换）；冲突标记与二进制冲突文件用。
pub fn write_bytes_under(root: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = safe_under(root, rel)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("建父目录失败：{}", e))?;
    }
    let tmp = dest.with_file_name(format!(
        ".{}.tmp-{}-{}",
        dest.file_name().and_then(|s| s.to_str()).unwrap_or("work"),
        std::process::id(),
        nanos()
    ));
    fs::write(&tmp, bytes).map_err(|e| format!("写冲突文件失败：{}", e))?;
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("落冲突文件失败：{}", e)
    })?;
    Ok(())
}

/// 目的：把对象库内容读成字节（小文本预览 / diff 用）。
pub fn read_object(objects: &Path, hash: &str) -> Result<Vec<u8>, String> {
    fs::read(objects.join(hash)).map_err(|e| format!("读对象 {} 失败：{}", hash, e))
}

/// 目的：两棵树的内容摘要（用于提交 id 的确定性计算）。
pub fn tree_digest(tree: &Tree) -> String {
    let mut text = String::new();
    for (path, hash) in tree {
        text.push_str(path);
        text.push('\0');
        text.push_str(hash);
        text.push('\n');
    }
    content_hash(text.as_bytes())
}

/// 目的：由父提交、树摘要、作者/时间/说明派生内容相关的提交 id（跨 work 库一致）。
pub fn derive_commit_id(
    parent: Option<u64>,
    tree: &Tree,
    author: &str,
    time: i64,
    message: &str,
) -> u64 {
    let text = format!(
        "work-commit-v1\nparent={}\ntree={}\nauthor={}\ntime={}\nmessage={}\n",
        parent.map(|p| p.to_string()).unwrap_or_default(),
        tree_digest(tree),
        author,
        time,
        message
    );
    let bytes = content_hash(text.as_bytes());
    let mut head = [0u8; 8];
    for (i, b) in head.iter_mut().enumerate() {
        let hi = hex_val(bytes.as_bytes()[i * 2]) << 4;
        let lo = hex_val(bytes.as_bytes()[i * 2 + 1]);
        *b = hi | lo;
    }
    let id = u64::from_be_bytes(head);
    if id == 0 { 1 } else { id }
}

fn hex_val(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => 0,
    }
}

/// 目的：单调时钟种子（work 实例/临时文件名用）。
pub fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// 目的：按扩展名给出的媒体类型提示（只用于展示与预览，不用于安全判定）。
pub fn media_hint(path: &str) -> Option<(&'static str, bool)> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let hint = match ext.as_str() {
        "png" => ("image/png", true),
        "jpg" | "jpeg" => ("image/jpeg", true),
        "gif" => ("image/gif", true),
        "webp" => ("image/webp", true),
        "bmp" => ("image/bmp", true),
        "svg" => ("image/svg+xml", true),
        "mp4" | "m4v" => ("video/mp4", true),
        "webm" => ("video/webm", true),
        "mov" => ("video/quicktime", true),
        "mkv" => ("video/x-matroska", true),
        "mp3" => ("audio/mpeg", true),
        "wav" => ("audio/wav", true),
        "ogg" => ("audio/ogg", true),
        "flac" => ("audio/flac", true),
        "pdf" => ("application/pdf", true),
        "zip" => ("application/zip", true),
        "gz" | "tgz" => ("application/gzip", true),
        "tar" => ("application/x-tar", true),
        "7z" => ("application/x-7z-compressed", true),
        "rar" => ("application/vnd.rar", true),
        "txt" => ("text/plain", false),
        "md" | "markdown" => ("text/markdown", false),
        "json" => ("application/json", false),
        "jsonl" => ("application/x-ndjson", false),
        "csv" => ("text/csv", false),
        "tsv" => ("text/tab-separated-values", false),
        "html" | "htm" => ("text/html", false),
        "xml" => ("application/xml", false),
        "yaml" | "yml" => ("application/yaml", false),
        "toml" => ("application/toml", false),
        "log" => ("text/plain", false),
        _ => return None,
    };
    Some(hint)
}
