//! 目的：guest-tools 频道更新的启动期状态与用户确认流——异步检查、下次启动提示、安装只在新券生效。
//! 管：24h 限频缓存的 update-check 状态、y/n/s 三选提示、调用 detail::guest_tools 的已验证安装函数。
//! 不管：频道 manifest 形状（sandbox::guest_tools）、下载校验细节（provision::detail::guest_tools）、证据展示（Boot）。
//! 联动：main.rs 启动后 spawn_check；装配完成后 maybe_prompt；隐藏探针 --check-guest-tools 复用 fetch_channel。

use crate::kernel::api::fs as kfs;
use crate::units::business::provision::detail::guest_tools::install_channel_target;
use crate::units::business::provision::ports::Fetcher;
use crate::units::business::sandbox::api::{
    GuestToolsChannel, GuestToolsChannelTarget, installed_guest_tools,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingState {
    generation: u64,
    /// 目的：频道 target key（如 linux-x86_64）——安装时按它与 manifest 对账。
    target: String,
    candidate: GuestToolsChannelTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct UpdateState {
    #[serde(default)]
    checked_at: u64,
    #[serde(default)]
    pending: Option<PendingState>,
    #[serde(default)]
    skipped_version: Option<String>,
}

fn state_path(root: &Path) -> PathBuf {
    crate::units::pure::layout::api::vm(root).join("guest-tools-update.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_state(root: &Path) -> UpdateState {
    kfs::read_string(&state_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_state(root: &Path, state: &UpdateState) -> Result<(), String> {
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    kfs::write(None, &state_path(root), text.as_bytes(), kfs::Expect::Any)
        .map(|_| ())
        .map_err(|f| f.message)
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

/// 目的：启动后在后台做频道检查（24h 限频）；结果写状态，不阻塞界面。
pub(crate) fn spawn_check(root: PathBuf) {
    let fetch = crate::entry::assembly::fetcher();
    std::thread::spawn(move || {
        let mut state = read_state(&root);
        if now_secs().saturating_sub(state.checked_at) < CHECK_INTERVAL_SECS {
            return;
        }
        let checked = (|| -> Result<UpdateState, String> {
            let guest = crate::units::resource::vmstore::api::resolve_guest(&root, "debian-13")?;
            let installed = installed_guest_tools(&guest, &crate::kernel::detail::HostProbeAdapter);
            let (target, abi) = match installed.as_ref() {
                Some(m) => (m.target.clone(), m.base_abi.clone()),
                None => ("linux-x86_64".to_string(), "debian-13".to_string()),
            };
            let url = crate::units::business::provision::domain::link("guest.tools.channel")
                .ok_or_else(|| "links.yaml 缺 guest.tools.channel".to_string())?;
            let text = fetch.text(&url)?;
            let channel: GuestToolsChannel =
                serde_json::from_str(&text).map_err(|e| format!("频道 manifest 非法：{e}"))?;
            let pending = channel
                .compatible_target(&target, &abi, env!("CARGO_PKG_VERSION"))
                .and_then(|c| {
                    installed
                        .as_ref()
                        .filter(|m| m.version == c.version)
                        .map(|_| None)
                        .unwrap_or(Some(PendingState {
                            generation: channel.generation,
                            target: target.clone(),
                            candidate: c.clone(),
                        }))
                });
            Ok(UpdateState {
                checked_at: now_secs(),
                pending,
                skipped_version: state.skipped_version.clone(),
            })
        })();
        if let Ok(fresh) = checked {
            state = fresh;
            let _ = write_state(&root, &state);
        }
    });
}

/// 目的：启动提示的回答三态——y 更新、s 跳过此版本，其余一律稍后（不记跳过）。
#[derive(Debug, PartialEq, Eq)]
enum PromptChoice {
    Update,
    Later,
    Skip,
}

fn prompt_choice(answer: &str) -> PromptChoice {
    match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => PromptChoice::Update,
        "s" | "skip" => PromptChoice::Skip,
        _ => PromptChoice::Later,
    }
}

/// 目的：交互式启动时显示上次异步检查的候选，让用户三选一：更新 / 稍后 / 跳过此版本。
pub(crate) fn maybe_prompt(root: &Path) {
    let mut state = read_state(root);
    let Some(pending) = state.pending.clone() else {
        return;
    };
    if state.skipped_version.as_deref() == Some(pending.candidate.version.as_str()) {
        return;
    }
    let prompt = format!(
        "发现 guest-tools 新版本 {}（{} MiB，base_abi {}）。输入 y 更新、n 稍后、s 跳过此版本：",
        pending.candidate.version,
        pending.candidate.size / (1024 * 1024),
        pending.candidate.base_abi
    );
    let Some(answer) = crate::presentation::cli::boot_prompt(&prompt) else {
        return;
    };
    match prompt_choice(&answer) {
        PromptChoice::Update => {
            let fetch = crate::entry::assembly::fetcher();
            let mut line = |text: &str| eprintln!("[guest-tools 更新] {text}");
            match install_channel_target(
                root,
                &pending.target,
                &pending.candidate,
                fetch.as_ref(),
                &mut line,
            ) {
                Ok(_) => {
                    state.pending = None;
                    let _ = write_state(root, &state);
                    eprintln!("[guest-tools 更新] 完成；新 guest 生效。");
                }
                Err(why) => eprintln!("[guest-tools 更新] 失败（旧版本仍可用）：{why}"),
            }
        }
        PromptChoice::Skip => {
            state.skipped_version = Some(pending.candidate.version);
            let _ = write_state(root, &state);
        }
        PromptChoice::Later => eprintln!("[guest-tools 更新] 已稍后；下次启动继续提示。"),
    }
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
    fn prompt_choice_is_strict_about_skip() {
        assert_eq!(prompt_choice(" Y "), PromptChoice::Update);
        assert_eq!(prompt_choice("skip"), PromptChoice::Skip);
        assert_eq!(prompt_choice("s"), PromptChoice::Skip);
        assert_eq!(prompt_choice("n"), PromptChoice::Later);
        assert_eq!(prompt_choice("以后再说"), PromptChoice::Later);
    }
}
