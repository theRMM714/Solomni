//! 目的：内容盘的文件系统适配器（实现 `ContentFs` 端口）。
//! 管：目录/文件原语、目录树摘要与统计、归档解包、文件锁与目录复制。
//! 不管：路径是不是该建、该不该装/删（在 `service.rs` 与 runtime 用例）。
//! 联动：由组合根构造，只经端口给 `service.rs`；解包与锁复用 kernel 机制。

use crate::kernel::api::hash::Sha256;
use crate::units::resource::content::ports::ContentFs;
use std::fs as stdfs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 目的：真实文件系统的目录与文件动作（无状态）。
#[derive(Debug, Clone, Copy, Default)]
pub struct FsContentFs;

fn read_dir_names(dir: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for e in stdfs::read_dir(dir).map_err(|e| format!("读目录 {} 失败：{}", dir.display(), e))?
    {
        let e = e.map_err(|e| format!("读目录 {} 失败：{}", dir.display(), e))?;
        names.push(e.file_name().to_string_lossy().to_string());
    }
    names.sort();
    Ok(names)
}

/// 目的：列出内容树的文件（相对路径 + 真路径），跳过包根层的 install.json；排序稳定。
fn walk_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn rec(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        for name in read_dir_names(dir)? {
            let path = dir.join(&name);
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", prefix, name)
            };
            let md = stdfs::symlink_metadata(&path)
                .map_err(|e| format!("读 {} 失败：{}", path.display(), e))?;
            if md.file_type().is_symlink() {
                out.push((rel, path));
            } else if md.is_dir() {
                rec(&path, &rel, out)?;
            } else if md.is_file() && rel != "install.json" {
                out.push((rel, path));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    rec(root, "", &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn hash_file(mut h: Sha256, path: &Path) -> Result<Sha256, String> {
    let mut f =
        stdfs::File::open(path).map_err(|e| format!("读 {} 失败：{}", path.display(), e))?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("读 {} 失败：{}", path.display(), e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let md =
        stdfs::symlink_metadata(from).map_err(|e| format!("读 {} 失败：{}", from.display(), e))?;
    if md.file_type().is_symlink() {
        return Err(format!(
            "本地目录来源里有符号链接 {}：目录来源不跟链接，改用归档（解包会处理链接）",
            from.display()
        ));
    }
    if md.is_dir() {
        crate::kernel::api::fs::ensure_dir(to).map_err(|e| e.message)?;
        for name in read_dir_names(from)? {
            copy_tree(&from.join(&name), &to.join(&name))?;
        }
        Ok(())
    } else if md.is_file() {
        crate::kernel::api::fs::copy_file(from, to).map_err(|e| e.message)?;
        Ok(())
    } else {
        Err(format!("来源不是普通文件或目录：{}", from.display()))
    }
}

impl ContentFs for FsContentFs {
    fn ensure_dir(&self, dir: &Path) -> bool {
        dir.is_dir() || crate::kernel::api::fs::ensure_dir(dir).is_ok()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read_dir(&self, dir: &Path) -> Result<Vec<String>, String> {
        read_dir_names(dir)
    }

    fn read_to_string(&self, path: &Path) -> Result<String, String> {
        stdfs::read_to_string(path).map_err(|e| format!("读 {} 失败：{}", path.display(), e))
    }

    fn write(&self, path: &Path, body: &[u8]) -> Result<(), String> {
        crate::kernel::api::fs::write(None, path, body, crate::kernel::api::fs::Expect::Any)
            .map(|_| ())
            .map_err(|e| e.message)
    }

    fn create_dir_all(&self, path: &Path) -> Result<(), String> {
        crate::kernel::api::fs::ensure_dir(path).map_err(|e| e.message)
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Ok(());
        }
        crate::kernel::api::fs::remove_tree(path).map_err(|e| e.message)
    }

    fn remove_empty_dir(&self, path: &Path) -> bool {
        read_dir_names(path).map(|v| v.is_empty()).unwrap_or(false)
            && crate::kernel::api::fs::remove_tree(path).is_ok()
    }

    fn remove_file(&self, path: &Path) -> Result<(), String> {
        crate::kernel::api::fs::remove_tree(path).map_err(|e| e.message)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        crate::kernel::api::fs::move_file(from, to).map_err(|e| e.message)
    }

    fn copy_tree(&self, from: &Path, to: &Path) -> Result<(), String> {
        copy_tree(from, to)
    }

    fn tree_digest(&self, root: &Path) -> Result<String, String> {
        let mut h = Sha256::new();
        for (rel, path) in walk_files(root)? {
            h.update(rel.as_bytes());
            h.update(&[0]);
            let md = stdfs::symlink_metadata(&path)
                .map_err(|e| format!("读 {} 失败：{}", path.display(), e))?;
            if md.file_type().is_symlink() {
                let target = stdfs::read_link(&path)
                    .map_err(|e| format!("读链接 {} 失败：{}", path.display(), e))?;
                h.update(b"L");
                h.update(target.to_string_lossy().as_bytes());
            } else {
                h.update(b"F");
                h = hash_file(h, &path)?;
            }
            h.update(&[0]);
        }
        Ok(h.finish_hex())
    }

    fn tree_stats(&self, root: &Path) -> Result<(u64, u32), String> {
        let mut bytes = 0u64;
        let mut files = 0u32;
        for (_, path) in walk_files(root)? {
            if let Ok(md) = stdfs::symlink_metadata(&path) {
                bytes = bytes.saturating_add(md.len());
            }
            files = files.saturating_add(1);
        }
        Ok((bytes, files))
    }

    fn digest_file(&self, path: &Path) -> Result<String, String> {
        let h = hash_file(Sha256::new(), path)?;
        Ok(h.finish_hex())
    }

    fn unpack(&self, archive: &Path, dest: &Path) -> Result<(), String> {
        crate::kernel::detail::unpack::extract_into(archive, dest, 0)
    }

    fn lock(&self, path: &Path, wait: Duration, what: &str) -> Result<Box<dyn Send>, String> {
        crate::kernel::api::lock::lock_within(path, wait, what)
            .map(|f| Box::new(f) as Box<dyn Send>)
    }
}
