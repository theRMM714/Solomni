//! 目的：按安装方式落盘——归档、单文件、AppImage、工具链与 guest 磁盘。
//! 管：解归档（含 strip）、复制单文件、AppImage 自解包、Zig 包装脚本、guest 磁盘与画像。
//! 不管：下载与校验（在 fetch / service）、镜像内部构造（在 guest_image）、台账（在 ledger）。
//! 联动：service 按清单的 kind 选一个方法调用；本文件直接碰宿主文件系统与外部工具。

use crate::kernel::api::fs as kfs;
use std::fs;
use std::path::{Path, PathBuf};

use crate::units::business::provision::detail::host::write_exe;
use crate::units::business::provision::domain::Dep;
use crate::units::business::provision::ports::Installers;

/// 目的：宿主安装器的实现——每个方法对应清单里的一种 `kind`。
#[derive(Debug, Default)]
pub struct HostInstallers;

impl Installers for HostInstallers {
    fn extract(&self, archive: &Path, dest: &Path, strip: usize) -> Result<(), String> {
        crate::kernel::detail::unpack::extract_into(archive, dest, strip)
    }

    fn file(&self, cached: &Path, dest: &Path, probe: &str) -> Result<(), String> {
        install_file(cached, dest, probe)
    }

    fn appimage(
        &self,
        cached: &Path,
        dest: &Path,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        install_appimage(cached, dest, on_line)
    }

    fn toolchain(
        &self,
        cached: &Path,
        dest: &Path,
        dep: &Dep,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        install_toolchain(cached, dest, dep, on_line)
    }
}

/// 目的：基础工具链条目——解归档到安装目录；Zig 包再写 cc / gcc / g++ / clang 包装。
pub(crate) fn install_toolchain(
    cached: &Path,
    dest: &Path,
    dep: &Dep,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let spec = dep
        .toolchain
        .as_ref()
        .ok_or_else(|| "kind: toolchain 缺 toolchain 段".to_string())?;
    crate::kernel::detail::unpack::extract_into(cached, dest, dep.strip)?;
    if spec.wrappers {
        write_zig_wrappers(dest)?;
        on_line("已写 cc / gcc / g++ / clang 包装（Zig 提供）");
    }
    if let Some(version) = spec.typescript.as_deref().filter(|v| !v.trim().is_empty()) {
        install_node_typescript(dest, dep, version, on_line)?;
    }
    Ok(())
}

/// 目的：Node 工具链装完再用它自带的 npm 装固定版本的 TypeScript（离线时也随运行包可用）。
/// 约束：只用项目内缓存；--ignore-scripts；装完用 tsc --version 对版本，不对就硬失败。
fn install_node_typescript(
    dest: &Path,
    dep: &Dep,
    version: &str,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let rel = dep
        .probe
        .strip_prefix(&dep.install)
        .map(|s| s.trim_start_matches(['/', '\\']))
        .ok_or_else(|| format!("probe 不在 install 之下：{} / {}", dep.install, dep.probe))?;
    let node_exe = dest.join(rel);
    let dir = node_exe
        .parent()
        .ok_or_else(|| format!("node 探针没有父目录：{}", node_exe.display()))?;
    let win_npm = dir
        .join("node_modules")
        .join("npm")
        .join("bin")
        .join("npm-cli.js");
    let unix_npm = dir
        .join("..")
        .join("lib")
        .join("node_modules")
        .join("npm")
        .join("bin")
        .join("npm-cli.js");
    let (npm_cli, prefix, packages_dir) = if win_npm.is_file() {
        let root = dir.to_path_buf();
        let packages = root.join("node_modules");
        (win_npm, root, packages)
    } else if unix_npm.is_file() {
        let root = dir
            .parent()
            .ok_or_else(|| format!("node 没有安装根：{}", node_exe.display()))?
            .to_path_buf();
        let packages = root.join("lib").join("node_modules");
        (unix_npm, root, packages)
    } else {
        return Err(format!(
            "node 工具链里找不到自带 npm-cli.js，不能安装 TypeScript {version}：{}",
            dir.display()
        ));
    };
    on_line(&format!("用 Node 自带 npm 安装 TypeScript {version}…"));
    let cache = dest.join(".npm-cache");
    let args = vec![
        npm_cli.to_string_lossy().into_owned(),
        "install".to_string(),
        "--global".to_string(),
        "--prefix".to_string(),
        prefix.to_string_lossy().into_owned(),
        "--ignore-scripts".to_string(),
        "--no-audit".to_string(),
        "--no-fund".to_string(),
        "--cache".to_string(),
        cache.to_string_lossy().into_owned(),
        format!("typescript@{version}"),
    ];
    let out = crate::kernel::api::process::run_to_end(&crate::kernel::api::process::Run {
        program: &node_exe,
        args: &args,
        env: &[],
        cwd: Some(dest),
        timeout: std::time::Duration::from_secs(900),
        stdin: None,
        owner: "provision",
    })
    .map_err(|e| format!("TypeScript {version} 安装起不来：{e}"))?;
    if !out.ok() {
        let tail: String = String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(500)
            .collect();
        return Err(format!(
            "TypeScript {version} 安装失败（退出码 {:?}）：{tail}",
            out.code
        ));
    }
    let pkg = packages_dir.join("typescript");
    let tsc = pkg.join("bin").join("tsc");
    if !tsc.is_file() {
        return Err(format!(
            "TypeScript {version} 装完没有 tsc：{}",
            tsc.display()
        ));
    }
    let args = vec![tsc.to_string_lossy().into_owned(), "--version".to_string()];
    let out = crate::kernel::api::process::run_to_end(&crate::kernel::api::process::Run {
        program: &node_exe,
        args: &args,
        env: &[],
        cwd: Some(dest),
        timeout: std::time::Duration::from_secs(120),
        stdin: None,
        owner: "provision",
    })
    .map_err(|e| format!("TypeScript {version} 自证起不来：{e}"))?;
    if !out.ok() || !out.stdout_text().trim().contains(version) {
        return Err(format!(
            "TypeScript 版本自证失败：期望 {version}，实际 {}",
            out.stdout_text().trim()
        ));
    }
    on_line(&format!("TypeScript {version} 已装好并自证"));
    Ok(())
}

/// 目的：在安装目录里找 Zig 可执行文件（包根目录名带平台与版本，不写死）。
pub(crate) fn find_zig(root: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize) -> Option<PathBuf> {
        if depth > 4 {
            return None;
        }
        let mut subdirs = Vec::new();
        for e in fs::read_dir(dir).ok()? {
            let e = e.ok()?;
            let p = e.path();
            if e.file_type().ok()?.is_dir() {
                subdirs.push(p);
            } else {
                let name = e.file_name().to_string_lossy().into_owned();
                if name == "zig" || name == "zig.exe" {
                    return Some(p);
                }
            }
        }
        subdirs.into_iter().find_map(|d| walk(&d, depth + 1))
    }
    walk(root, 0)
}

/// 目的：把 `zig cc` / `zig c++` 包成常规编译器名（模块构建按 `gcc` / `g++` 这类能力名声明）。
/// 约束：包装用相对路径（`$DIR/../…`），产品根整体搬移后仍可用；unix 上给执行位（其它平台清单不用 Zig）。
pub(crate) fn write_zig_wrappers(install: &Path) -> Result<(), String> {
    let zig = find_zig(install)
        .ok_or_else(|| format!("包里找不到 zig 可执行文件：{}", install.display()))?;
    let rel = zig
        .strip_prefix(install)
        .map_err(|_| format!("zig 不在安装目录里：{}", zig.display()))?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    let bin = install.join("bin");
    kfs::ensure_dir(&bin)
        .map_err(|fault| format!("建 {} 失败：{}", bin.display(), fault.message))?;
    // Zig 默认把全局缓存写到 ~/.cache/zig（项目外）；钉进安装目录，项目根整体搬移后仍成立。
    let zig_body = format!(
        r#"#!/bin/sh
DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export ZIG_GLOBAL_CACHE_DIR="${{ZIG_GLOBAL_CACHE_DIR:-$DIR/../cache/global}}"
export ZIG_LOCAL_CACHE_DIR="${{ZIG_LOCAL_CACHE_DIR:-$DIR/../cache/local}}"
exec "$DIR/../{}" "$@"
"#,
        rel
    );
    write_exe(&bin.join("zig"), &zig_body)?;
    for (name, sub) in [
        ("cc", "cc"),
        ("gcc", "cc"),
        ("clang", "cc"),
        ("c++", "c++"),
        ("g++", "c++"),
        ("clang++", "c++"),
    ] {
        // cc-rs 把 clang 形编译器当跨平台 clang，传 Rust 三元组（x86_64-unknown-linux-gnu）；
        // Zig 不认 `unknown-`，不翻译时 ring 等 C 依赖直接构建失败。
        let body = format!(
            r#"#!/bin/sh
DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export ZIG_GLOBAL_CACHE_DIR="${{ZIG_GLOBAL_CACHE_DIR:-$DIR/../cache/global}}"
export ZIG_LOCAL_CACHE_DIR="${{ZIG_LOCAL_CACHE_DIR:-$DIR/../cache/local}}"
n=$#
i=0
while [ "$i" -lt "$n" ]; do
  a=$1
  shift
  case "$a" in
    --target=*unknown-*) a=$(printf '%s\n' "$a" | sed 's/^--target=\(.*\)-unknown-/--target=\1-/') ;
    --target=x86_64-apple-darwin) a=--target=x86_64-macos ;
    --target=aarch64-apple-darwin) a=--target=aarch64-macos ;
  esac
  set -- "$@" "$a"
  i=$((i + 1))
done
exec "$DIR/zig" {} "$@"
"#,
            sub
        );
        write_exe(&bin.join(name), &body)?;
    }
    Ok(())
}

/// 目的：单文件依赖——把缓存里的文件按 probe 的文件名放进安装目录（如 guest 的 qcow2）。
pub(crate) fn install_file(cached: &Path, dest: &Path, probe: &str) -> Result<(), String> {
    let name = Path::new(probe)
        .file_name()
        .ok_or_else(|| format!("probe 没有文件名：{}", probe))?;
    let to = dest.join(name);
    kfs::copy_file(cached, &to)
        .map_err(|fault| format!("复制到 {} 失败：{}", to.display(), fault.message))?;
    Ok(())
}

/// 目的：AppImage 便携包——跑它自带的 `--appimage-extract`（不依赖 FUSE），把解出的 AppDir 内容搬进安装目录。
/// 约束：`bin/` 里的 applet 按 argv[0] 解析 `../shared/bin/<名>`，所以**保持原布局**、不做包装脚本。
pub(crate) fn install_appimage(
    archive: &Path,
    dest: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    crate::kernel::api::fs::make_executable_checked(archive)
        .map_err(|e| format!("给 {} 加执行位失败：{}", archive.display(), e))?;
    // 解到安装目录里（同一文件系统，随后原地搬移，避免跨设备 rename）。
    let _ = kfs::remove_tree(&dest.join("AppDir"));
    let _ = kfs::remove_tree(&dest.join("squashfs-root"));
    on_line("解包 AppImage（--appimage-extract，不依赖 FUSE）");
    let args = vec!["--appimage-extract".to_string()];
    let out = crate::kernel::api::process::run_to_end(&crate::kernel::api::process::Run {
        program: archive,
        args: &args,
        env: &[],
        cwd: Some(dest),
        timeout: std::time::Duration::from_secs(600),
        stdin: None,
        owner: "provision",
    })
    .map_err(|e| format!("跑不了 AppImage 解包（{}）：{}", archive.display(), e))?;
    if !out.ok() {
        let msg: String = out.stderr_text().chars().take(200).collect();
        return Err(format!("AppImage 解包失败：{}", msg));
    }
    // pkgforge 的运行时解到 AppDir/（另留一个 squashfs-root 软链）；两种布局都认。
    let root = dest.join("AppDir");
    let root = if root.is_dir() {
        root
    } else {
        dest.join("squashfs-root")
    };
    if !root.is_dir() {
        return Err("AppImage 解包后没找到 AppDir / squashfs-root".to_string());
    }
    for entry in fs::read_dir(&root).map_err(|e| format!("读 {} 失败：{}", root.display(), e))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let to = dest.join(entry.file_name());
        if to.exists() {
            continue; // 重复安装时幂等：已在场的不覆盖
        }
        kfs::move_file(&entry.path(), &to).map_err(|fault| {
            format!(
                "搬 {} 失败：{}",
                entry.file_name().to_string_lossy(),
                fault.message
            )
        })?;
    }
    let _ = kfs::remove_tree(&dest.join("AppDir"));
    let _ = kfs::remove_tree(&dest.join("squashfs-root"));
    Ok(())
}
