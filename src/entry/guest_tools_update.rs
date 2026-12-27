//! 目的：guest 更新频道的候选查询、产品启动的异步更新提醒与首次安装入口。
//! 管：固定频道 manifest 获取、只读查询频道候选、`data/.vm/update-check.json` 的 24h 限频状态、
//!   `--install-guest-tools` 与 `--check-guest-tools` 的既有入口。
//! 不管：频道 manifest 形状（sandbox::guest_tools）、下载校验（provision::detail::guest_tools）、实际安装（Provision::guest_tools_install / solomni_mini_install）。
//! 联动：main.rs 在交互式 CLI 启动时调 `startup`；`solomni system update` 是用户显式升级入口；Web 由 shell.js 产品启动时读 /api/guest-tools。

use crate::units::business::provision::api::Provision;
use crate::units::business::provision::guest_tools::install_channel_target;
use crate::units::business::provision::ports::Fetcher;
use crate::units::business::sandbox::api::{GuestToolsChannel, installed_guest_tools};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const UPDATE_CHECK_STATE: &str = "update-check.json";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct UpdateCheckState {
    checked_at: u64,
    generation: u64,
    available: Vec<String>,
}

fn state_path(root: &Path) -> PathBuf {
    crate::units::pure::layout::api::vm(root).join(UPDATE_CHECK_STATE)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_state(root: &Path) -> UpdateCheckState {
    crate::kernel::api::fs::read_string(&state_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_state(root: &Path, state: &UpdateCheckState) -> Result<(), String> {
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    crate::kernel::api::fs::write(
        None,
        &state_path(root),
        text.as_bytes(),
        crate::kernel::api::fs::Expect::Any,
    )
    .map(|_| ())
    .map_err(|f| f.message)
}

/// 目的：把频道状态 JSON 压成可提醒的人读候选列表；只读不改任何安装。
fn available_labels(status: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    if status["available"].as_bool() == Some(true)
        && let Some(v) = status["candidate"]["version"].as_str()
    {
        out.push(format!("guest-tools {v}"));
    }
    if status["guest"]["available"].as_bool() == Some(true)
        && let Some(v) = status["guest"]["candidate"]["version"].as_str()
    {
        out.push(format!("虚拟根 {v}"));
    }
    if status["solomni_mini"]["available"].as_bool() == Some(true)
        && let Some(v) = status["solomni_mini"]["candidate"]["version"].as_str()
    {
        out.push(format!("solomni-mini {v}"));
    }
    out
}

/// 目的：产品启动时（交互式 CLI）先读上次缓存结论提醒，再按 24h 限频在后台刷新；不下载、不安装。
pub(crate) fn startup(root: &Path) {
    use crate::units::business::catalog::registry::ports::SettingsStore as _;
    let enabled = crate::entry::assembly::settings_store(root)
        .load()
        .map(|s| s.app.check_updates)
        .unwrap_or(true);
    if !enabled {
        return;
    }
    let state = read_state(root);
    if !state.available.is_empty() {
        eprintln!(
            "[更新] 发现可用更新：{}。运行 `solomni system update` 查看并升级（或用 设置 → 安装与更新）。",
            state.available.join("、")
        );
    }
    if now_secs().saturating_sub(state.checked_at) < CHECK_INTERVAL_SECS {
        return;
    }
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        let labels = crate::entry::assembly::provision(&root)
            .guest_tools_status()
            .ok()
            .map(|status| {
                let generation = status["generation"].as_u64().unwrap_or(0);
                (generation, available_labels(&status))
            });
        let mut state = read_state(&root);
        state.checked_at = now_secs();
        if let Some((generation, available)) = labels {
            state.generation = generation;
            state.available = available;
        }
        let _ = write_state(&root, &state);
    });
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_only_list_available_components() {
        let status = serde_json::json!({
            "available": true,
            "installed": {"version": "tools-old"},
            "candidate": {"version": "tools-new"},
            "guest": {"available": true, "candidate": {"version": "debian-new"}},
            "solomni_mini": {"available": false, "candidate": {"version": "mini-new"}}
        });
        assert_eq!(
            available_labels(&status),
            vec![
                "guest-tools tools-new".to_string(),
                "虚拟根 debian-new".to_string()
            ]
        );
        let none = serde_json::json!({"available": false, "guest": {"available": false}, "solomni_mini": {"available": false}});
        assert!(available_labels(&none).is_empty());
    }
}
