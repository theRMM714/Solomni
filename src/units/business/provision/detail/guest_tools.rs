//! 目的：guest-tools 独立工具层的构建入口——从基础 rootfs 出发装工具链，产出 qcow2 能力层与 manifest。
//! 管：build_guest_tools_artifact、版本指纹、manifest/SHA、qcow2 backing 与 current 指针的切换。
//! 不管：基础快照与内核 / initrd（guest_image）；guest 内 Landlock 强制（vm 的 guest helper）。
//! 联动：entry::probes::guest_tools 的隐藏构建模式；session_ops 起 guest 时把 current 工具盘叠在基础盘上。

use super::guest_image::{
    bake_default_runtimes, configure_guest_network, dir_bytes, extract_guest_rootfs,
    guest_attrs_to_restore, restore_guest_image_attrs,
};
use super::host::run_tool;
use crate::kernel::api::fs as kfs;
use crate::kernel::api::hash::Sha256;
use crate::units::business::sandbox::api::{
    GUEST_TOOLS_PROTOCOL, GUEST_TOOLS_SCHEMA, GuestToolsManifest, guest_tools_dir, safe_version,
    version_at_least, version_dir,
};
use crate::units::resource::vmstore::api::{paths, resolve_guest};
use std::path::Path;

/// 目的：这份 guest-tools 产物的平台名（当前基础快照只有 linux x86_64）。
const TARGET: &str = "linux-x86_64";
/// 目的：这份工具层所对应基础镜像的 ABI 名。
const BASE_ABI: &str = "debian-13";
/// 目的：guest 内安装清单路径（guest helper 从中取 PATH）。
const GUEST_MANIFEST_PATH: &str = "opt/solomni/guest-tools.json";

/// 目的：在 Linux CI 上从基础 rootfs 造出独立的 guest-tools qcow2 层与 manifest。
/// 参数：root = 产品根；mini = 已构建的 Linux solomni-mini；on_line = 进度行。
/// 错误：基础 rootfs / mini 缺失、chroot 装包自证失败、mke2fs / qemu-img 失败都如实返回；不修改基础 rootfs。
pub(crate) fn build_guest_tools_artifact(
    root: &Path,
    mini: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let guest_dir = resolve_guest(root, "debian-13")?;
    let base_disk = guest_dir.join("rootfs.ext4");
    if !base_disk.is_file() {
        return Err(format!(
            "基础虚拟根不在场：{}（先跑 --build-guest-image）",
            base_disk.display()
        ));
    }
    if !mini.is_file() {
        return Err(format!(
            "solomni-mini 不在场：{}（先跑 node build-guest-cli.js）",
            mini.display()
        ));
    }
    let base_sha = super::fetch::sha256_file(&base_disk)?;
    let version = version_for(&base_sha);
    if !safe_version(&version) {
        return Err(format!("guest-tools 版本号不合法：{version}"));
    }
    let tools = guest_tools_dir(&guest_dir);
    let final_dir = version_dir(&guest_dir, &version);
    let final_manifest = final_dir.join("guest-tools.json");
    let final_disk = final_dir.join("guest-tools.qcow2");
    if final_manifest.is_file() && final_disk.is_file() {
        on_line(&format!("guest-tools {version} 已构建，直接切当前指针"));
        return switch_current(&tools, &version);
    }
    on_line(&format!(
        "构建 guest-tools {version}（从基础 rootfs 出发，不改基础盘）"
    ));
    kfs::ensure_dir(&tools).map_err(|f| format!("建 {} 失败：{}", tools.display(), f.message))?;
    if final_dir.exists() {
        // 上次半成品不是可引用的版本：当前指针尚未切过去，清掉重来。
        let _ = crate::kernel::api::fs::remove_tree(&final_dir);
    }
    kfs::ensure_dir(&final_dir)
        .map_err(|f| format!("建 {} 失败：{}", final_dir.display(), f.message))?;
    match build_into_dir(root, &base_disk, mini, &final_dir, &version, on_line) {
        Ok(()) => {}
        Err(why) => {
            let _ = crate::kernel::api::fs::remove_tree(&final_dir);
            return Err(why);
        }
    }
    switch_current(&tools, &version)?;
    on_line(&format!(
        "guest-tools {version} 已发布到 tools/current.json"
    ));
    Ok(())
}

/// 目的：一次构建主体：解基础树 → 装工具链并自证 → 写清单 / mini / helper → mke2fs → qcow2 diff。
fn build_into_dir(
    root: &Path,
    base_disk: &Path,
    mini: &Path,
    final_dir: &Path,
    version: &str,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let work = paths(root)
        .downloads()
        .join(format!("guest-tools-build-{version}"));
    if work.exists() {
        let _ = crate::kernel::api::fs::remove_tree(&work);
    }
    kfs::ensure_dir(&work).map_err(|f| format!("建 {} 失败：{}", work.display(), f.message))?;
    let tree = work.join("rootfs");
    on_line("解基础 rootfs（debugfs rdump）");
    extract_guest_rootfs(base_disk, &tree)?;
    let attrs = guest_attrs_to_restore(base_disk, &tree)?;
    bake_default_runtimes(&tree, on_line)?;
    // 工具构建时 apt 会临时写宿主 resolv.conf；回到会话网络配置（slirp 10.0.2.3）。
    configure_guest_network(&tree)?;
    write_payload(&tree, mini, version)?;
    let full = work.join("guest-tools-full.ext4");
    make_ext4(&tree, &full, on_line)?;
    if !attrs.is_empty() {
        on_line(&format!("回填 {} 条基础属性到工具层镜像", attrs.len()));
    }
    restore_guest_image_attrs(&full, &attrs)?;
    on_line("qemu-img 生成以基础 rootfs 为 backing 的 qcow2 工具层");
    let backing = std::path::PathBuf::from("..")
        .join("..")
        .join("rootfs.ext4");
    let backing_flag = qemu_backing_flag()?;
    let out = final_dir.join("guest-tools.qcow2");
    let done = run_tool(
        "qemu-img",
        vec![
            "convert".to_string(),
            "-O".to_string(),
            "qcow2".to_string(),
            backing_flag.to_string(),
            backing.to_string_lossy().into_owned(),
            "-F".to_string(),
            "raw".to_string(),
            full.to_string_lossy().into_owned(),
            out.to_string_lossy().into_owned(),
        ],
        Some(final_dir),
        std::time::Duration::from_secs(1800),
    )?;
    if !done.ok() {
        return Err(format!(
            "qemu-img 生成 guest-tools qcow2 失败：{}",
            done.stderr_text().trim()
        ));
    }
    let manifest_text = manifest_json(version)?;
    write_file(&final_dir.join("guest-tools.json"), &manifest_text)?;
    let disk_sha = super::fetch::sha256_file(&out)?;
    let manifest_sha = super::fetch::sha256_file(&final_dir.join("guest-tools.json"))?;
    let sums = format!("{disk_sha}  guest-tools.qcow2\n{manifest_sha}  guest-tools.json\n");
    write_file(&final_dir.join("SHA256SUMS"), &sums)?;
    let _ = crate::kernel::api::fs::remove_tree(&work);
    Ok(())
}

/// 目的：把 manifest、mini 与 guest helper 写进工具树。
fn write_payload(tree: &Path, mini: &Path, version: &str) -> Result<(), String> {
    let opt = tree.join("opt").join("solomni");
    let bin = opt.join("bin");
    kfs::ensure_dir(&bin).map_err(|f| format!("建 {} 失败：{}", bin.display(), f.message))?;
    for name in ["solomni-mini", "solomni"] {
        let dest = bin.join(name);
        kfs::copy_file(mini, &dest)
            .map_err(|f| format!("复制 mini 到 {} 失败：{}", dest.display(), f.message))?;
        kfs::ensure_executable(&dest);
    }
    let helper =
        tree.join(crate::units::business::vm::api::HELPER_GUEST_PATH.trim_start_matches('/'));
    if let Some(parent) = helper.parent() {
        kfs::ensure_dir(parent)
            .map_err(|f| format!("建 {} 失败：{}", parent.display(), f.message))?;
    }
    crate::kernel::api::fs::write_executable(
        &helper,
        crate::units::business::vm::api::HELPER_SCRIPT,
    )
    .map_err(|e| format!("写 guest helper 失败：{e}"))?;
    let text = manifest_json(version)?;
    write_file(&tree.join(GUEST_MANIFEST_PATH), &text)?;
    Ok(())
}

/// 目的：本次输入对应的唯一版本号；基础盘内容或工具链配方一变就换版本，不让旧产物冒充新版本。
fn version_for(base_sha: &str) -> String {
    let mut h = Sha256::new();
    h.update(base_sha.as_bytes());
    h.update(b"\n");
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    h.update(b"\n");
    h.update(super::guest_image::RUNTIME_PACKAGES.as_bytes());
    h.update(b"\n");
    h.update(super::guest_image::NODE_TOP.as_bytes());
    h.update(b"\n");
    h.update(super::guest_image::TYPESCRIPT_VERSION.as_bytes());
    let digest = h.finish_hex();
    format!("{}-{}", env!("CARGO_PKG_VERSION"), &digest[..12])
}

/// 目的：本轮安装层的完整 manifest。
fn manifest(version: &str) -> GuestToolsManifest {
    GuestToolsManifest {
        schema: GUEST_TOOLS_SCHEMA,
        version: version.to_string(),
        generation: 1,
        target: TARGET.to_string(),
        base_abi: BASE_ABI.to_string(),
        protocol: GUEST_TOOLS_PROTOCOL,
        min_host: env!("CARGO_PKG_VERSION").to_string(),
        runtimes: super::guest_image::DEFAULT_RUNTIMES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        path: vec![
            "/opt/solomni/bin".to_string(),
            "/usr/local/sbin".to_string(),
            "/usr/local/bin".to_string(),
            "/usr/sbin".to_string(),
            "/usr/bin".to_string(),
            "/sbin".to_string(),
            "/bin".to_string(),
        ],
        commands: vec!["work".to_string(), "filetools".to_string()],
    }
}

/// 目的：manifest 的落盘文本。
fn manifest_json(version: &str) -> Result<String, String> {
    serde_json::to_string_pretty(&manifest(version))
        .map_err(|e| format!("manifest 序列化失败：{e}"))
}

/// 目的：用与基础打包同一条 mke2fs -d 路径造一个完整 ext4（包含基础与工具树），供 qcow2 比较生成。
fn make_ext4(tree: &Path, image: &Path, on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
    let used = dir_bytes(tree)?;
    let slack = std::cmp::max(1536 << 20, used / 2);
    let need = std::cmp::max(1u64 << 30, used + slack);
    let blocks = need.div_ceil(4096);
    on_line(&format!(
        "把工具树打成 ext4（{} MiB，目录占用 {} MiB）",
        need >> 20,
        used >> 20
    ));
    let done = run_tool(
        "unshare",
        vec![
            "-r".to_string(),
            "mke2fs".to_string(),
            "-q".to_string(),
            "-b".to_string(),
            "4096".to_string(),
            "-t".to_string(),
            "ext4".to_string(),
            "-F".to_string(),
            "-d".to_string(),
            tree.to_string_lossy().into_owned(),
            image.to_string_lossy().into_owned(),
            blocks.to_string(),
        ],
        None,
        std::time::Duration::from_secs(600),
    )?;
    if !done.ok() {
        return Err(format!(
            "guest-tools mke2fs 失败：{}",
            done.stderr_text().trim()
        ));
    }
    Ok(())
}

/// 目的：把 current.json 的版本指针指向 version，供下一台 guest 使用。
fn switch_current(tools: &Path, version: &str) -> Result<(), String> {
    let tmp = tools.join(format!("current.json.tmp-{}", std::process::id()));
    write_file(&tmp, &serde_json::json!({"version": version}).to_string())?;
    let pointer = tools.join("current.json");
    kfs::move_file(&tmp, &pointer).map_err(|f| format!("切 current.json 失败：{}", f.message))?;
    Ok(())
}

/// 目的：用 kernel 的写文件面落一段文本（锁 / 路径校验只走这一条）。
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    kfs::write(None, path, text.as_bytes(), kfs::Expect::Any)
        .map(|_| ())
        .map_err(|f| format!("写 {} 失败：{}", path.display(), f.message))
}

/// 目的：qemu-img convert 的 backing 参数在新版叫 -b、旧版叫 -B；从它自己的 help 里判定。
fn qemu_backing_flag() -> Result<&'static str, String> {
    let help = run_tool(
        "qemu-img",
        vec!["convert".to_string(), "--help".to_string()],
        None,
        std::time::Duration::from_secs(30),
    )?;
    if !help.ok() {
        return Err(format!(
            "读 qemu-img convert 帮助失败：{}",
            help.stderr_text().trim()
        ));
    }
    let text = String::from_utf8_lossy(&help.stdout);
    if text.contains("-b, --backing") || text.contains("-b BACKING_FILE") {
        Ok("-b")
    } else if text.contains("-B, --backing") || text.contains("-B BACKING_FILE") {
        Ok("-B")
    } else {
        Err("qemu-img convert 不支持 backing file 选项".to_string())
    }
}

/// 目的：按频道候选的一次已确认升级落盘到版本目录并切 current；先验证 qcow2 与 manifest 的 hash/size。
/// 约束：只影响之后启动的 guest；当前活跃租约仍用旧文件；任一校验失败不切指针，旧版本保留。
#[allow(
    dead_code,
    reason = "供启动提示确认后的更新动作接入；当前先由 --check-guest-tools 报告候选"
)]
pub(crate) fn install_channel_target(
    root: &Path,
    platform: &str,
    target: &crate::units::business::sandbox::api::GuestToolsChannelTarget,
    fetch: &dyn crate::units::business::provision::ports::Fetcher,
    on_line: &mut dyn FnMut(&str),
) -> Result<bool, String> {
    if !safe_version(&target.version) {
        return Err(format!("频道里的版本号不合法：{}", target.version));
    }
    let guest_dir = resolve_guest(root, "debian-13")?;
    let tools = guest_tools_dir(&guest_dir);
    let final_dir = version_dir(&guest_dir, &target.version);
    let final_disk = final_dir.join("guest-tools.qcow2");
    let final_manifest = final_dir.join("guest-tools.json");
    if final_disk.is_file() && final_manifest.is_file() {
        switch_current(&tools, &target.version)?;
        return Ok(false);
    }
    let cache = paths(root)
        .downloads()
        .join(format!("guest-tools-channel-{}", target.version));
    kfs::ensure_dir(&cache).map_err(|f| format!("建 {} 失败：{}", cache.display(), f.message))?;
    let manifest_file = cache.join("guest-tools.json");
    fetch.download(
        &target.manifest_url,
        &manifest_file,
        Some(&target.manifest_sha256),
        on_line,
    )?;
    let text = kfs::read_string(&manifest_file).map_err(|f| f.message)?;
    let manifest: GuestToolsManifest =
        serde_json::from_str(&text).map_err(|e| format!("guest-tools manifest 非法：{e}"))?;
    if manifest.version != target.version
        || manifest.target != platform
        || manifest.base_abi != target.base_abi
        || manifest.protocol != target.protocol
        || !version_at_least(env!("CARGO_PKG_VERSION"), &target.min_host)
        || manifest.schema != GUEST_TOOLS_SCHEMA
    {
        return Err("频道候选的 manifest 与 target/base_abi/protocol/min_host 不一致".to_string());
    }
    let disk_file = cache.join("guest-tools.qcow2");
    fetch.download(&target.url, &disk_file, Some(&target.sha256), on_line)?;
    let got = kfs::file_len(&disk_file).map_err(|f| f.message)?;
    if got != target.size {
        return Err(format!(
            "guest-tools 大小不符：频道写 {}，下载 {} 字节",
            target.size, got
        ));
    }
    if final_dir.exists() {
        let _ = kfs::remove_tree(&final_dir);
    }
    kfs::ensure_dir(&final_dir)
        .map_err(|f| format!("建 {} 失败：{}", final_dir.display(), f.message))?;
    kfs::copy_file(&disk_file, &final_disk)
        .map_err(|f| format!("安放 guest-tools 盘失败：{}", f.message))?;
    write_file(&final_manifest, &text)?;
    let sums = format!(
        "{}  guest-tools.qcow2\n{}  guest-tools.json\n",
        target.sha256, target.manifest_sha256
    );
    write_file(&final_dir.join("SHA256SUMS"), &sums)?;
    switch_current(&tools, &target.version)?;
    on_line(&format!(
        "guest-tools {} 已安装并成为 current（旧版本仍在）",
        target.version
    ));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_tools_version_is_stable_and_recipe_sensitive() {
        let a = version_for("aaaa");
        let same = version_for("aaaa");
        let b = version_for("bbbb");
        assert_eq!(a, same);
        assert_ne!(a, b);
        assert!(safe_version(&a));
    }

    #[test]
    fn manifest_pins_the_tool_layer_contract() {
        let m = manifest("0.1.0-test");
        assert_eq!(m.schema, GUEST_TOOLS_SCHEMA);
        assert_eq!(m.protocol, GUEST_TOOLS_PROTOCOL);
        assert_eq!(m.target, "linux-x86_64");
        assert_eq!(m.base_abi, "debian-13");
        assert!(m.runtimes.iter().any(|r| r == "python"));
        assert_eq!(m.path.first().map(String::as_str), Some("/opt/solomni/bin"));
    }
    struct FakeFetcher {
        manifest: String,
        disk: Vec<u8>,
        reject: bool,
    }

    fn sha(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        h.finish_hex()
    }

    impl crate::units::business::provision::ports::Fetcher for FakeFetcher {
        fn text(&self, _url: &str) -> Result<String, String> {
            Ok(String::new())
        }
        fn digest(&self, path: &Path) -> Result<String, String> {
            super::super::fetch::sha256_file(path)
        }
        fn download(
            &self,
            url: &str,
            dest: &Path,
            expected: Option<&str>,
            _on_line: &mut dyn FnMut(&str),
        ) -> Result<(), String> {
            let bytes = if url.ends_with(".json") {
                self.manifest.as_bytes().to_vec()
            } else {
                self.disk.clone()
            };
            if self.reject || expected.is_some_and(|want| want != sha(&bytes)) {
                return Err("hash mismatch".to_string());
            }
            std::fs::write(dest, bytes).map_err(|e| e.to_string())
        }
    }

    fn channel_target(
        version: &str,
        manifest: &str,
        disk: &[u8],
    ) -> crate::units::business::sandbox::api::GuestToolsChannelTarget {
        crate::units::business::sandbox::api::GuestToolsChannelTarget {
            version: version.to_string(),
            url: "https://example.invalid/guest-tools.qcow2".to_string(),
            sha256: sha(disk),
            size: disk.len() as u64,
            base_abi: "debian-13".to_string(),
            protocol: GUEST_TOOLS_PROTOCOL,
            min_host: "0.1.0".to_string(),
            manifest_url: "https://example.invalid/guest-tools.json".to_string(),
            manifest_sha256: sha(manifest.as_bytes()),
        }
    }

    #[test]
    fn install_channel_target_verifies_assets_before_switching_current() {
        let root = crate::tests::scratch("guest-tools-channel-install");
        let guest_dir = resolve_guest(&root, "debian-13").expect("guest path");
        std::fs::create_dir_all(&guest_dir).unwrap();
        let version = "0.1.0-test1";
        let manifest_text = manifest_json(version).unwrap();
        let disk = b"fake qcow".to_vec();
        let target = channel_target(version, &manifest_text, &disk);
        let fetch = FakeFetcher {
            manifest: manifest_text,
            disk: disk.clone(),
            reject: false,
        };
        assert!(
            install_channel_target(&root, "linux-x86_64", &target, &fetch, &mut |_| {}).unwrap()
        );
        let installed = crate::units::business::sandbox::api::installed_guest_tools(
            &guest_dir,
            &crate::kernel::detail::HostProbeAdapter,
        )
        .expect("installed manifest");
        assert_eq!(installed.version, version);
        let bad = channel_target("0.1.0-test2", &manifest_json("0.1.0-test2").unwrap(), &disk);
        let bad_fetch = FakeFetcher {
            manifest: manifest_json("0.1.0-test2").unwrap(),
            disk,
            reject: true,
        };
        assert!(
            install_channel_target(&root, "linux-x86_64", &bad, &bad_fetch, &mut |_| {}).is_err()
        );
        let installed = crate::units::business::sandbox::api::installed_guest_tools(
            &guest_dir,
            &crate::kernel::detail::HostProbeAdapter,
        )
        .expect("old current");
        assert_eq!(installed.version, version, "验证失败不得切 current");
    }
}
