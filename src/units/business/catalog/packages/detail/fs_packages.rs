//! 目的：PackageSource 端口的磁盘实现——扫描 `data/runtimes/<id>/<version>/package.yaml` 两层布局。
//! 管：目录遍历与 yaml 解析；清单即事实，放在依赖文件夹里即出现，移出即消失。
//! 不管：清单校验、去重与冲突预检（在 domain/manifest.rs）。
//! 联动：端口在 ports.rs；只由组合根构造。

use crate::units::business::catalog::packages::domain::manifest::{
    Library, PackageManifest, check_manifest, is_platform_dir_name,
};
use crate::units::business::catalog::packages::ports::PackageSource;
use std::path::{Path, PathBuf};

pub struct FsPackages {
    dir: PathBuf,
}

impl FsPackages {
    pub fn new(dir: PathBuf) -> FsPackages {
        FsPackages { dir }
    }
}

/// 目的：读一个包根（package.yaml 所在目录）的清单并做同一套校验（安装前的 staged 包也走它）。
/// 约束：`source_dir` 指向该目录；平台子目录按同一规则认出，缺 package.yaml / 非法 / 校验不过给原因。
pub fn inspect_dir(dir: &Path) -> Result<PackageManifest, String> {
    let yaml_path = dir.join("package.yaml");
    let text = std::fs::read_to_string(&yaml_path)
        .map_err(|e| format!("读不了 {}：{}", yaml_path.display(), e))?;
    let mut m = yaml_serde::from_str::<PackageManifest>(&text)
        .map_err(|e| format!("package.yaml 非法（{}）", e))?;
    m.source_dir = dir.to_path_buf();
    if let Ok(subs) = std::fs::read_dir(dir) {
        for sub in subs.flatten() {
            let sub_path = sub.path();
            if !sub_path.is_dir() {
                continue;
            }
            let name = sub.file_name().to_string_lossy().to_string();
            if is_platform_dir_name(&name) {
                m.platform_dirs.insert(name, sub_path);
            }
        }
    }
    check_manifest(&m)?;
    Ok(m)
}

impl PackageSource for FsPackages {
    fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    fn scan(&self) -> Library {
        let mut found = Vec::new();
        let mut rejected = Vec::new();
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(_) => return Library::default(),
        };
        for entry in entries.flatten() {
            let id_dir = entry.path();
            if !id_dir.is_dir() {
                continue;
            }
            let id_name = id_dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if id_name.starts_with('.') {
                continue; // 暂存 / 回收目录是 hidden 的，包库不看
            }
            if id_dir.join("package.yaml").is_file() {
                rejected.push(format!(
                    "{}：直接放在 runtimes 下一层的 package.yaml 不再是合法布局，应为 runtimes/<id>/<version>/package.yaml",
                    id_name
                ));
                continue;
            }
            let versions = match std::fs::read_dir(&id_dir) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let mut any = false;
            for ventry in versions.flatten() {
                let version_dir = ventry.path();
                if !version_dir.is_dir() {
                    continue;
                }
                let version_name = version_dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                if version_name.starts_with('.') {
                    continue;
                }
                any = true;
                let label = format!("{}/{}", id_name, version_name);
                let text = match std::fs::read_to_string(version_dir.join("package.yaml")) {
                    Ok(t) => t,
                    Err(_) => {
                        rejected.push(format!("{}：缺少 package.yaml", label));
                        continue;
                    }
                };
                match yaml_serde::from_str::<PackageManifest>(&text) {
                    Ok(mut m) => {
                        if m.id != id_name || m.version != version_name {
                            rejected.push(format!(
                                "{}：package.yaml 的 id/version（{}@{}）与目录名不一致",
                                label, m.id, m.version
                            ));
                            continue;
                        }
                        m.source_dir = version_dir.clone();
                        // 认平台子目录（os-arch）：分平台包里只挂与目标匹配的那份（见 library_for_guest）。
                        if let Ok(subs) = std::fs::read_dir(&version_dir) {
                            for sub in subs.flatten() {
                                let sub_path = sub.path();
                                if !sub_path.is_dir() {
                                    continue;
                                }
                                let name = sub.file_name().to_string_lossy().to_string();
                                if is_platform_dir_name(&name) {
                                    m.platform_dirs.insert(name, sub_path);
                                }
                            }
                        }
                        found.push(m);
                    }
                    Err(e) => rejected.push(format!("{}：package.yaml 非法（{}）", label, e)),
                }
            }
            if !any {
                rejected.push(format!("{}：缺少 <version>/package.yaml", id_name));
            }
        }
        Library::build(found, rejected)
    }
}
