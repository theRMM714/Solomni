//! 目的：guest-tools 频道候选的只读筛选与首次安装入口。
//! 管：固定频道 manifest 获取、已装 guest-tools 的 target/base_abi 过滤、`--install-guest-tools` 的确认后安装。
//! 不管：频道 manifest 形状（sandbox::guest_tools）、下载校验（provision::detail::guest_tools）、VM 启动的 hash 更新检查（在 provision status + Web 向导）。
//! 联动：main.rs 的 `--install-guest-tools`；`--check-guest-tools` 自含实现同读 `guest.tools.channel`。

use crate::units::business::provision::guest_tools::install_channel_target;
use crate::units::business::provision::ports::Fetcher;
use crate::units::business::sandbox::api::{GuestToolsChannel, installed_guest_tools};
use std::path::Path;

/// 目的：取固定频道 manifest 并按本机已安装 guest-tools 的 target/base_abi 过滤候选。
#[allow(dead_code, reason = "频道探针可复用此纯查询；当前探针保留自含实现")]
pub(crate) fn fetch_channel(
    root: &Path,
    fetch: &dyn Fetcher,
) -> Result<(GuestToolsChannel, String, String, String), String> {
    let url = crate::units::business::provision::domain::link("guest.tools.channel")
        .ok_or_else(|| "links.yaml 缺 guest.tools.channel".to_string())?;
    let text = fetch.text(&url)?;
    let channel: GuestToolsChannel =
        serde_json::from_str(&text).map_err(|e| format!("频道 manifest 非法：{e}"))?;
    let guest = crate::units::resource::vmstore::api::resolve_guest(root, "debian-13")?;
    let installed = installed_guest_tools(&guest, &crate::kernel::detail::HostProbeAdapter);
    let (target, abi, installed_version) = match installed {
        Some(m) => (m.target, m.base_abi, Some(m.version)),
        None => ("linux-x86_64".to_string(), "debian-13".to_string(), None),
    };
    let Some(candidate) = channel.compatible_target(&target, &abi, env!("CARGO_PKG_VERSION"))
    else {
        return Err("没有兼容当前 target / base_abi / 宿主版本的 guest-tools 频道候选".to_string());
    };
    let version = candidate.version.clone();
    if installed_version.as_deref() == Some(version.as_str()) {
        return Err("已安装的 guest-tools 已是最新版本".to_string());
    }
    Ok((channel, target, abi, version))
}

/// 目的：无已装 guest-tools 层时的首次安装入口（隐藏命令 `--install-guest-tools --yes`）。
/// 约束：仍走频道 manifest 的兼容筛选与 `install_channel_target` 的哈希/size 校验；缺 --yes 只报告候选。
pub(crate) fn install_from_channel(root: &Path, yes: bool) -> i32 {
    let fetch = crate::entry::assembly::fetcher();
    let (channel, target, abi, version) = match fetch_channel(root, fetch.as_ref()) {
        Ok(x) => x,
        Err(why) => {
            eprintln!("[guest-tools 安装] {why}");
            return 1;
        }
    };
    let Some(candidate) = channel.compatible_target(&target, &abi, env!("CARGO_PKG_VERSION"))
    else {
        eprintln!("[guest-tools 安装] 频道候选已不兼容本机");
        return 1;
    };
    if !yes {
        println!(
            "guest-tools {version}（{} MiB）可用；加 --yes 才会下载并安装。",
            candidate.size / (1024 * 1024)
        );
        return 2;
    }
    let mut line = |text: &str| eprintln!("[guest-tools 安装] {text}");
    match install_channel_target(root, &target, candidate, fetch.as_ref(), &mut line) {
        Ok(_) => {
            println!("guest-tools {version} 已安装并成为 current。");
            0
        }
        Err(why) => {
            eprintln!("[guest-tools 安装] 失败（未改 current）：{why}");
            1
        }
    }
}
