//! 目的：沙箱镜像画像在真实磁盘上的边界用例。
//! 管：guest-tools manifest 只并入目标平台兼容的运行能力。
//! 不管：镜像路径与平台判定纯逻辑（在 sandbox 单元内联用例）。
//! 联动：`src/units/business/sandbox/domain/image.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::business::sandbox::api::{
    GUEST_TOOLS_PROTOCOL, GUEST_TOOLS_SCHEMA, GuestToolsManifest, classify_base,
};

#[test]
fn guest_tools_manifest_merges_compatible_runtimes_only() {
    let dir = scratch("guest-tools-profile");
    std::fs::write(dir.join("rootfs.ext4"), b"x").unwrap();
    std::fs::write(dir.join("guest.yaml"), "arch: amd64\nos: linux\n").unwrap();
    let version = "0.1.0-test";
    let vdir = dir.join("tools").join(version);
    std::fs::create_dir_all(&vdir).unwrap();
    let mut manifest = GuestToolsManifest {
        schema: GUEST_TOOLS_SCHEMA,
        version: version.to_string(),
        generation: 1,
        target: "linux-x86_64".to_string(),
        base_abi: "debian-13".to_string(),
        protocol: GUEST_TOOLS_PROTOCOL,
        min_host: "0.1.0".to_string(),
        runtimes: vec!["python".to_string(), "node".to_string()],
        path: vec!["/opt/solomni/bin".to_string()],
    };
    std::fs::write(
        vdir.join("guest-tools.json"),
        serde_json::to_string(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("tools").join("current.json"),
        r#"{"version":"0.1.0-test"}"#,
    )
    .unwrap();
    let probe = crate::kernel::detail::HostProbeAdapter;
    let image = classify_base(&dir, &probe).unwrap();
    assert!(image.runtimes.contains(&"python".to_string()));
    assert!(image.runtimes.contains(&"node".to_string()));
    assert!(!image.runtimes.contains(&"gcc".to_string()));
    manifest.target = "linux-aarch64".to_string();
    std::fs::write(
        vdir.join("guest-tools.json"),
        serde_json::to_string(&manifest).unwrap(),
    )
    .unwrap();
    let image = classify_base(&dir, &probe).unwrap();
    assert!(
        image.runtimes.is_empty(),
        "不兼容 target 的 manifest 不能并入画像"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
