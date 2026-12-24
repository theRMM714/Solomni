//! 目的：Windows guest 虚拟根共用产物的 T4 探针——同一份 ext4 与画像事实足以走 `-kernel` 直启。
//! 管：经产品入口补齐虚拟根归档后，验 rootfs.ext4 超级块 4 KiB + vmlinuz / initrd.img / guest.yaml 的声明。
//! 不管：真正起 guest（T5 的 vm 旅程）、Linux 侧 debugfs 属性回填（tests/linux/probes/guest_image.rs）。
//! 联动：tests/windows/probes.rs；产物由 `.github/workflows/guest-image.yml` 构建。

use crate::probe::bin;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 目的：验 Windows 侧消费的统一 guest 虚拟根——与 Linux 同一份归档解出来的 ext4、内核、initrd 与画像。
/// 约束：要 `SOLOMNI_VM_LIVE=1` 才联网补齐（下载 `guest/debian-13-<快照>` 的 565 MiB 归档）；缺省打 `[探针]` 跳过。
#[test]
fn windows_consumes_the_same_guest_artifact() {
    let name = "windows_consumes_the_same_guest_artifact";
    if std::env::var("SOLOMNI_VM_LIVE").as_deref() != Ok("1") {
        eprintln!(
            "[探针] 未开启虚拟机档真机验收：{name} 会补齐统一的 guest 虚拟根（下载产物、要联网），已跳过；要真跑设 SOLOMNI_VM_LIVE=1"
        );
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    ensure_guest(&root);
    let install = guest_install(&root);
    let dir = root.join(&install);
    let disk = dir.join("rootfs.ext4");
    assert!(disk.is_file(), "统一产物缺 rootfs.ext4：{}", disk.display());
    for want in ["vmlinuz", "initrd.img", "guest.yaml"] {
        assert!(
            dir.join(want).is_file(),
            "共用虚拟根缺 {want}（不能 -kernel 直启）"
        );
    }
    let (magic, block) = superblock(&disk);
    assert_eq!(magic, 0xEF53, "rootfs.ext4 的 ext4 magic 不对");
    assert_eq!(block, 4096, "统一产物的块大小必须是 4096");
    let yaml = std::fs::read_to_string(dir.join("guest.yaml")).expect("读 guest.yaml");
    assert!(yaml.contains("agent: qga"), "{yaml}");
    assert!(
        yaml.contains("clients: [9p, virtiofs, cifs]"),
        "Windows 的 cifs 客户端要在共用画像里：{yaml}"
    );
    let runtimes = yaml
        .lines()
        .find_map(|line| line.strip_prefix("runtimes:"))
        .map(|line| line.trim().trim_start_matches('[').trim_end_matches(']'))
        .unwrap_or("");
    let runtimes: Vec<&str> = runtimes.split(',').map(str::trim).collect();
    for want in ["python", "node", "cc", "gcc"] {
        assert!(
            runtimes.contains(&want),
            "默认运行能力没写进画像（缺 {want}）：{yaml}"
        );
    }
    println!("[虚拟根] Windows 侧共用产物判据成立：ext4 4 KiB，内核 / initrd / 画像齐全");
}

/// 目的：按产品入口补齐统一 guest 归档（只点名这一条，下载走既有缓存 / pin 校验）。
fn ensure_guest(root: &Path) {
    let out = Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(["--provision", "--ensure=vm.guest.debian-13", "--yes"])
        .output()
        .expect("跑不了 --provision 补齐 guest");
    assert!(
        out.status.success(),
        "补齐 vm.guest.debian-13 失败：{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
}

/// 目的：从产品自己的 `--provision --json` 里读 guest 条目的安装落点（不另抄清单路径）。
fn guest_install(root: &Path) -> String {
    let out = Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(["--json", "--provision"])
        .output()
        .expect("跑不了 --provision --json");
    assert!(
        out.status.success(),
        "--provision --json 失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("--provision --json 给的是 JSON");
    let deps = v["deps"].as_array().expect("deps 是数组");
    let hit = deps
        .iter()
        .find(|d| {
            d["guest"].as_str() == Some("debian-13")
                && d["probe"]
                    .as_str()
                    .is_some_and(|p| p.ends_with("rootfs.ext4"))
        })
        .expect("清单里要有 probe 为 rootfs.ext4 的 debian-13 条目");
    hit["install"].as_str().expect("install 字段").to_string()
}

/// 目的：ext4 超级块两条事实——magic（1024+0x38）与块大小（`1024 << s_log_block_size`，1024+0x18）。
fn superblock(image: &Path) -> (u16, u32) {
    let mut f = std::fs::File::open(image).expect("打不开 rootfs.ext4");
    let mut raw = [0u8; 128];
    f.seek(SeekFrom::Start(1024)).expect("定位到超级块");
    f.read_exact(&mut raw).expect("读超级块");
    let magic = u16::from_le_bytes([raw[0x38], raw[0x39]]);
    let log = u16::from_le_bytes([raw[0x18], raw[0x19]]);
    (magic, 1024u32 << log)
}
