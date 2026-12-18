//! 目的：内容盘的用例与端口持有者。
//! 管：持 `ContentFs`（R12）；把模块 id 变成私有区并确保它存在；运行包的暂存、换入、移除与槽位扫描。
//! 不管：路径形状（在 `domain/paths.rs`）；文件系统调用（在 `detail/`）；包语义与占用判定（在 runtime 用例）。
//! 联动：端口在 `ports.rs`；被 `api::Content` 与 `api::ContentInstall` 的调用方消费。

use crate::units::resource::content::api::{
    Content, ContentInstall, InstallRecord, ModuleArea, SlotRecord, Staged,
};
use crate::units::resource::content::domain::paths::ContentPaths;
use crate::units::resource::content::ports::{ContentFetch, ContentFs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub struct ContentService {
    paths: ContentPaths,
    fs: Box<dyn ContentFs + Send + Sync>,
    fetch: Option<Arc<dyn ContentFetch>>,
}

/// 目的：运行包槽位的安全目录名（与清单 version 的校验同向；防 `..` / 分隔符）。
fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.ends_with('.')
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
}

fn now_secs() -> u64 {
    crate::kernel::api::procs::unix_seconds().max(0) as u64
}

fn token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        now_secs(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

impl ContentService {
    /// 目的：按产品安装根与文件系统适配器装配。
    /// 参数：`install` 产品安装根；`fs` 目录动作。
    /// 返回：用例面实现。
    pub fn new(install: &std::path::Path, fs: Box<dyn ContentFs + Send + Sync>) -> ContentService {
        ContentService {
            paths: ContentPaths::at(install),
            fs,
            fetch: None,
        }
    }

    /// 目的：接上下载端口（只有 URL 来源需要它；组合根接 provision 的 Fetcher 适配）。
    pub fn with_fetch(mut self, fetch: Arc<dyn ContentFetch>) -> Self {
        self.fetch = Some(fetch);
        self
    }

    /// 目的：解压后的包根：根上有 package.yaml 就用根；只有唯一包装目录有就用它。
    fn locate_root(&self, extracted: &Path) -> Result<PathBuf, String> {
        if self.fs.is_file(&extracted.join("package.yaml")) {
            return Ok(extracted.to_path_buf());
        }
        let names = self.fs.read_dir(extracted)?;
        let mut hits = Vec::new();
        for name in names {
            if name.starts_with('.') {
                continue;
            }
            let dir = extracted.join(&name);
            if self.fs.is_dir(&dir) && self.fs.is_file(&dir.join("package.yaml")) {
                hits.push(dir);
            }
        }
        if hits.len() == 1 {
            Ok(hits.remove(0))
        } else {
            Ok(extracted.to_path_buf())
        }
    }

    /// 目的：归档下载后的文件名——按 URL 末段取名（解包按后缀认格式）。
    fn archive_name(url: &str) -> String {
        let path = url.split('?').next().unwrap_or(url);
        let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let clean: String = last
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if clean.is_empty() || clean == "." || clean == ".." || clean.ends_with('.') {
            "package.tar".to_string()
        } else {
            clean
        }
    }

    fn stage_inner(
        &self,
        source: &str,
        expect_sha256: Option<&str>,
        token_dir: &Path,
    ) -> Result<Staged, String> {
        let extracted = token_dir.join("root");
        self.fs.create_dir_all(&extracted)?;
        let mut source_sha256 = None;
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Err("来源为空：给本地目录、本地归档或 https 归档 URL".to_string());
        }
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            let Some(fetch) = &self.fetch else {
                return Err("没有接入下载端口，不能从 URL 安装；给本地目录或归档".to_string());
            };
            let archive = token_dir.join(Self::archive_name(trimmed));
            fetch.download(trimmed, &archive)?;
            let got = self.fs.digest_file(&archive)?;
            if let Some(want) = expect_sha256
                && !want.eq_ignore_ascii_case(&got)
            {
                return Err(format!("来源 sha256 不符：期望 {}，实际 {}", want, got));
            }
            source_sha256 = Some(got);
            self.fs.unpack(&archive, &extracted)?;
            let _ = self.fs.remove_file(&archive);
        } else {
            let path = PathBuf::from(trimmed);
            if self.fs.is_dir(&path) {
                if expect_sha256.is_some() {
                    return Err("--sha256 只能用于归档文件（目录来源没有单一文件摘要）".to_string());
                }
                self.fs.copy_tree(&path, &extracted)?;
            } else if self.fs.is_file(&path) {
                let got = self.fs.digest_file(&path)?;
                if let Some(want) = expect_sha256
                    && !want.eq_ignore_ascii_case(&got)
                {
                    return Err(format!("来源 sha256 不符：期望 {}，实际 {}", want, got));
                }
                source_sha256 = Some(got);
                self.fs.unpack(&path, &extracted)?;
            } else {
                return Err(format!(
                    "来源不存在：{}（要本地目录、本地归档或 https 归档 URL）",
                    source
                ));
            }
        }
        let root = self.locate_root(&extracted)?;
        let sha256 = self.fs.tree_digest(&root)?;
        let (bytes, files) = self.fs.tree_stats(&root)?;
        Ok(Staged {
            root,
            token_dir: token_dir.to_path_buf(),
            source: source.to_string(),
            source_sha256,
            sha256,
            installed_at: now_secs(),
            bytes,
            files,
        })
    }
}

impl Content for ContentService {
    fn area(&self, id: &str) -> ModuleArea {
        self.paths.area(id)
    }

    fn ensure_userdata(&self, id: &str) -> bool {
        self.fs.ensure_dir(&self.paths.area(id).userdata())
    }

    fn runtimes(&self) -> PathBuf {
        self.paths.runtimes()
    }
}

impl ContentInstall for ContentService {
    fn slots(&self) -> Result<Vec<SlotRecord>, String> {
        let root = self.paths.runtimes();
        let ids = match self.fs.read_dir(&root) {
            Ok(v) => v,
            Err(_) => return Ok(Vec::new()),
        };
        let mut out = Vec::new();
        for id in ids {
            if id.starts_with('.') {
                continue;
            }
            let id_dir = root.join(&id);
            if !self.fs.is_dir(&id_dir) {
                continue;
            }
            let versions = match self.fs.read_dir(&id_dir) {
                Ok(v) => v,
                Err(_) => continue,
            };
            for version in versions {
                if version.starts_with('.') {
                    continue;
                }
                let dir = id_dir.join(&version);
                if !self.fs.is_dir(&dir) {
                    continue;
                }
                let record = self
                    .fs
                    .read_to_string(&dir.join("install.json"))
                    .ok()
                    .and_then(|t| serde_json::from_str::<InstallRecord>(&t).ok());
                let (bytes, files) = self.fs.tree_stats(&dir).unwrap_or((0, 0));
                out.push(SlotRecord {
                    id: id.clone(),
                    version,
                    bytes,
                    files,
                    record,
                });
            }
        }
        out.sort_by(|a, b| {
            (a.id.as_str(), a.version.as_str()).cmp(&(b.id.as_str(), b.version.as_str()))
        });
        Ok(out)
    }

    fn lock_install(&self, wait: Duration) -> Result<Box<dyn Send>, String> {
        self.fs.lock(&self.paths.install_lock(), wait, "运行包安装")
    }

    fn stage(&self, source: &str, expect_sha256: Option<&str>) -> Result<Staged, String> {
        let token_dir = self.paths.staging().join(token());
        let result = self.stage_inner(source, expect_sha256, &token_dir);
        if result.is_err() {
            let _ = self.fs.remove_dir_all(&token_dir);
        }
        result
    }

    fn discard_stage(&self, staged: &Staged) -> Result<(), String> {
        self.fs.remove_dir_all(&staged.token_dir)
    }

    fn commit_stage(&self, staged: &Staged, id: &str, version: &str) -> Result<(), String> {
        if !valid_segment(id) || !valid_segment(version) {
            return Err(format!("不安全的槽位名：{}@{}", id, version));
        }
        let target = self.paths.slot(id, version);
        if self.fs.is_dir(&target) {
            return Err(format!("{}@{} 已经装过；不能覆盖已装版本", id, version));
        }
        self.fs.create_dir_all(target.parent().unwrap_or(&target))?;
        let record = InstallRecord {
            source: staged.source.clone(),
            sha256: staged.sha256.clone(),
            source_sha256: staged.source_sha256.clone(),
            installed_at: staged.installed_at,
        };
        let text = serde_json::to_string_pretty(&record)
            .map_err(|e| format!("安装记录序列化失败：{}", e))?;
        self.fs
            .write(&staged.root.join("install.json"), text.as_bytes())?;
        self.fs.rename(&staged.root, &target)?;
        let _ = self.fs.remove_dir_all(&staged.token_dir);
        Ok(())
    }

    fn remove_slot(&self, id: &str, version: &str) -> Result<u64, String> {
        if !valid_segment(id) || !valid_segment(version) {
            return Err(format!("不安全的槽位名：{}@{}", id, version));
        }
        let target = self.paths.slot(id, version);
        if !self.fs.is_dir(&target) {
            return Err(format!("没有安装 {}@{}", id, version));
        }
        let (bytes, _) = self.fs.tree_stats(&target)?;
        self.fs.create_dir_all(&self.paths.trash())?;
        let trash = self.paths.trash().join(token());
        self.fs.rename(&target, &trash)?;
        let _ = self.fs.remove_dir_all(&trash);
        if let Some(parent) = target.parent() {
            self.fs.remove_empty_dir(parent);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::resource::content::detail::fs_content::FsContentFs;

    #[test]
    fn ensure_userdata_creates_the_private_area() {
        let root = std::env::temp_dir().join(format!("content-svc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let svc = ContentService::new(&root, Box::new(FsContentFs));
        assert!(svc.ensure_userdata("harvest"));
        assert!(svc.area("harvest").userdata().is_dir());
        assert_eq!(
            svc.area("harvest").userdata(),
            root.join("data")
                .join("modules")
                .join("harvest")
                .join("userdata")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
