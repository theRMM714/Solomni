//! 目的：guest-tools 独立工具层在真实落盘上的边界用例。
//! 管：频道目标安装先验资产、验证失败不切 current。
//! 不管：版本指纹与清单形状（`provision/detail/guest_tools.rs` 内联纯函数用例）。
//! 联动：`provision/guest_tools.rs`、`provision/detail/guest_tools.rs`、`detail/fetch.rs`；隔离根 `tests::scratch`。

use crate::kernel::api::hash::Sha256;
use crate::tests::scratch;
use crate::units::business::provision::detail::fetch::sha256_file;
use crate::units::business::provision::detail::guest_tools::manifest_json;
use crate::units::business::provision::guest_tools::install_channel_target;
use crate::units::business::provision::ports::Fetcher;
use crate::units::business::sandbox::api::{
    GUEST_TOOLS_PROTOCOL, GuestToolsChannelTarget, installed_guest_tools,
};
use crate::units::resource::vmstore::api::resolve_guest;
use std::path::Path;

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

impl Fetcher for FakeFetcher {
    fn text(&self, _url: &str) -> Result<String, String> {
        Ok(String::new())
    }
    fn digest(&self, path: &Path) -> Result<String, String> {
        sha256_file(path)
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

fn channel_target(version: &str, manifest: &str, disk: &[u8]) -> GuestToolsChannelTarget {
    GuestToolsChannelTarget {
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
    let root = scratch("guest-tools-channel-install");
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
    assert!(install_channel_target(&root, "linux-x86_64", &target, &fetch, &mut |_| {}).unwrap());
    let installed = installed_guest_tools(&guest_dir, &crate::kernel::detail::HostProbeAdapter)
        .expect("installed manifest");
    assert_eq!(installed.version, version);
    let bad = channel_target("0.1.0-test2", &manifest_json("0.1.0-test2").unwrap(), &disk);
    let bad_fetch = FakeFetcher {
        manifest: manifest_json("0.1.0-test2").unwrap(),
        disk,
        reject: true,
    };
    assert!(install_channel_target(&root, "linux-x86_64", &bad, &bad_fetch, &mut |_| {}).is_err());
    let installed = installed_guest_tools(&guest_dir, &crate::kernel::detail::HostProbeAdapter)
        .expect("old current");
    assert_eq!(installed.version, version, "验证失败不得切 current");
    let _ = std::fs::remove_dir_all(&root);
}
