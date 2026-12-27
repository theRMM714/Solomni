//! 目的：guest-tools 独立层从固定频道的确认安装——校验资产后写版本目录与 current 指针。
//! 管：install_channel_target、同目录的 current 切换与文件写入。
//! 不管：构建（detail::guest_tools）、频道检查（entry::guest_tools_update）、起 guest 时叠层（session_ops）。
//! 联动：ProvisionService 的 Web 设置→安装与更新 方法、entry 的 --install-guest-tools 入口与测试。

use crate::kernel::api::fs as kfs;
use crate::units::business::sandbox::api::{
    GUEST_TOOLS_SCHEMA, GuestToolsManifest, guest_tools_dir, manifest_path, safe_version,
    version_at_least, version_dir,
};
use crate::units::resource::vmstore::api::{paths, resolve_guest};
use std::path::Path;

/// 目的：service 读当前已装 guest-tools manifest（只走 kernel 文件面，避免拉 HostProbe 适配层）。
pub(crate) fn installed_manifest(guest: &Path) -> Option<GuestToolsManifest> {
    let pointer = guest.join("tools").join("current.json");
    let text = kfs::read_string(&pointer).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let version = v.get("version")?.as_str()?;
    let m = kfs::read_string(&manifest_path(guest, version)).ok()?;
    serde_json::from_str(&m).ok()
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
