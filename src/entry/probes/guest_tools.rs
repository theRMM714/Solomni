//! 目的：隐藏模式 `--build-guest-tools`——在 Linux CI 上从基础虚拟根造独立 guest-tools qcow2 层。
//! 管：定位 `data/.vm/guest-cli/solomni` 的 mini、写进度行、退出码。
//! 不管：实际构建（provision::detail::guest_tools）；频道发布（workflow）。
//! 联动：`entry::args::before_root` 字面量分派。

use std::path::Path;

/// 目的：跑一次 guest-tools 构建；0 = 成功，1 = 失败。
pub(crate) fn build(root: &Path) -> i32 {
    let mut on_line = |line: &str| eprintln!("[guest-tools 构建] {line}");
    let mini = crate::units::pure::layout::api::vm(root)
        .join("guest-cli")
        .join("solomni");
    match crate::units::business::provision::detail::guest_tools::build_guest_tools_artifact(
        root,
        &mini,
        &mut on_line,
    ) {
        Ok(()) => {
            eprintln!("[guest-tools 构建] 完成：tools/current.json 已切到新版本");
            0
        }
        Err(e) => {
            eprintln!("[guest-tools 构建] 失败：{e}");
            1
        }
    }
}

/// 目的：隐藏探针 `--check-guest-tools`：取固定频道 manifest，按当前 target / ABI / 宿主版本筛选可用候选。
/// 返回：0 = 检查成功（stdout 是 JSON）；1 = 网络/manifest/目录失败。
pub(crate) fn check_channel(root: &Path) -> i32 {
    let url = match crate::units::business::provision::domain::link("guest.tools.channel") {
        Some(url) => url,
        None => {
            eprintln!("[guest-tools 频道] links.yaml 缺 guest.tools.channel");
            return 1;
        }
    };
    let fetch = crate::entry::assembly::fetcher();
    let text = match crate::units::business::provision::ports::Fetcher::text(fetch.as_ref(), &url) {
        Ok(text) => text,
        Err(why) => {
            eprintln!("[guest-tools 频道] 取 manifest 失败：{why}");
            return 1;
        }
    };
    let channel: crate::units::business::sandbox::api::GuestToolsChannel =
        match serde_json::from_str(&text) {
            Ok(c) => c,
            Err(why) => {
                eprintln!("[guest-tools 频道] manifest 不是合法 JSON：{why}");
                return 1;
            }
        };
    let guest = match crate::units::resource::vmstore::api::resolve_guest(root, "debian-13") {
        Ok(dir) => dir,
        Err(why) => {
            eprintln!("[guest-tools 频道] {why}");
            return 1;
        }
    };
    let installed = crate::units::business::sandbox::api::installed_guest_tools(
        &guest,
        &crate::kernel::detail::HostProbeAdapter,
    );
    let target = installed
        .as_ref()
        .map(|m| m.target.as_str())
        .unwrap_or("linux-x86_64");
    let base_abi = installed
        .as_ref()
        .map(|m| m.base_abi.as_str())
        .unwrap_or("debian-13");
    let candidate = channel.compatible_target(target, base_abi, env!("CARGO_PKG_VERSION"));
    let available =
        candidate.is_some_and(|c| installed.as_ref().is_none_or(|m| m.version != c.version));
    let out = serde_json::json!({
        "generation": channel.generation,
        "target": target,
        "base_abi": base_abi,
        "installed": installed.map(|m| m.version),
        "available": available,
        "candidate": candidate,
    });
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    0
}
