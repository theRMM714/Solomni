//! 目的：补齐管线的适配器边界用例——真实端口下的缓存与哈希、状态、安装与续传。
//! 管：清单条目经真实文件系统与真实端口跑通整条管线；基础工具链「安装→启动期读回」的往返。
//! 不管：清单解析、身份判定、版本挑选这些纯规则（紧跟实现的内联用例）；端口实现（见 `ports.rs`）。
//! 联动：被测实现是 `units::business::provision::{service,detail}`，组合根 `crate::entry::assembly`。

use crate::units::business::provision::api::Provision;
use crate::units::business::provision::detail::guest_image::*;
use crate::units::business::provision::detail::host::RealHost;
use crate::units::business::provision::detail::install::HostInstallers;
use crate::units::business::provision::detail::ledger::{
    FileLedger, probe_present, read_ledger, record_installed, sync_toolchain_active,
};
use crate::units::business::provision::detail::procs::BookProcs;
use crate::units::business::provision::domain::*;
use crate::units::business::provision::ports::Fetcher;
use crate::units::business::provision::service::*;
use crate::units::business::provision::service::{
    run as run_pipeline, verify_cached as verify_cached_pinned,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// 目的：测试里用一个真实取数实现（不联网的用例只用它的摘要与路径函数）。
pub(super) fn test_fetch() -> Arc<dyn Fetcher> {
    crate::entry::assembly::fetcher()
}

/// 目的：一套真实端口实现的搬运包——测试构造服务时少写几行类型。
pub(super) fn adapters(root: &Path) -> ProvisionDeps {
    let fetch = test_fetch();
    ProvisionDeps {
        host: Arc::new(RealHost),
        ledger: Arc::new(FileLedger::new(root)),
        installers: Arc::new(HostInstallers),
        images: Arc::new(
            crate::units::business::provision::detail::guest_image::Ext4Images::new(
                root,
                Arc::clone(&fetch),
            ),
        ),
        procs: Arc::new(BookProcs::new(root)),
        fetch,
    }
}

/// 目的：测试用的服务构造——端口用真实实现，免得每条用例都写一遍装配。
pub(super) fn service(root: &Path) -> ProvisionService {
    ProvisionService::new(root, adapters(root))
}

/// 目的：遮蔽被测的 run，用例不必关心端口参数（真实实现即可）。
pub(super) fn run(
    root: &Path,
    all: &[Dep],
    links: &BTreeMap<String, String>,
    ids: &[String],
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let deps = adapters(root);
    let pipeline = Pipeline {
        root,
        host: deps.host.as_ref(),
        ledger: deps.ledger.as_ref(),
        installers: deps.installers.as_ref(),
        images: deps.images.as_ref(),
        fetch: deps.fetch.as_ref(),
    };
    run_pipeline(&pipeline, all, links, ids, cancel, on_line)
}

pub(super) fn verify_cached(
    id: &str,
    pinned: Option<&str>,
    cached: &Path,
    url: &str,
) -> Result<(), String> {
    let fetch = crate::entry::assembly::fetcher();
    verify_cached_pinned(id, pinned, cached, url, fetch.as_ref())
}

pub(super) fn sha256_file(path: &Path) -> Result<String, String> {
    crate::units::business::provision::detail::fetch::sha256_file(path)
}

/// 目的：造一条任意 kind 的清单条目（组别名/缺项判定的用例夹具）。
pub(super) fn dep_of(id: &str, kind: &str, install: &str, probe: &str) -> Dep {
    Dep {
        id: id.to_string(),
        os: "any".to_string(),
        arch: "any".to_string(),
        install: install.to_string(),
        probe: probe.to_string(),
        source: "release:x".to_string(),
        kind: kind.to_string(),
        guest: None,
        toolchain: None,
        family: None,
        strip: 0,
        size_mb: 0,
        sha256: String::new(),
        note: String::new(),
    }
}

/// 目的：组别名只挑「不在场」的条目——在位的不重装（260 MB 的包不重解）。
#[test]
fn pending_of_a_kind_lists_only_missing_entries() {
    let root = crate::tests::scratch("provision-kind-pending");
    let present = dep_of("toolchain.python.x", "toolchain", ".t/py", ".t/py/bin");
    let missing = dep_of("toolchain.node.x", "toolchain", ".t/node", ".t/node/bin");
    let other = dep_of("vm.qemu.x", "archive", ".t/q", ".t/q/bin");
    fs::create_dir_all(under(&root, ".t/py/bin")).expect("铺在位工具");
    record_installed(&root, &present).expect("台账");
    let all = [present, missing, other];
    assert_eq!(
        pending_of_kinds(&all, &FileLedger::new(&root), &["toolchain".to_string()]),
        vec!["toolchain.node.x".to_string()]
    );
    assert_eq!(
        pending_of_kinds(&all, &FileLedger::new(&root), &["archive".to_string()]),
        vec!["vm.qemu.x".to_string()]
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：探针在场但台账里没有记录 = 还没按当前清单装好（升级后第一次跑要重装）。
#[test]
fn a_probe_without_a_ledger_entry_is_not_installed() {
    let root = crate::tests::scratch("provision-ledger-missing");
    let dep = dep_of("vm.qemu.x", "archive", ".t/q", ".t/q/bin");
    fs::create_dir_all(under(&root, ".t/q/bin")).expect("铺 probe");
    assert!(probe_present(&root, &dep), "探针确实在场");
    assert!(
        !installed(&FileLedger::new(&root), &read_ledger(&root), &dep),
        "没台账不算装好"
    );
    record_installed(&root, &dep).expect("台账");
    assert!(
        installed(&FileLedger::new(&root), &read_ledger(&root), &dep),
        "登记后算装好"
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：台账里记的是旧身份（pin 升级）时，探针在场也要算缺项。
#[test]
fn a_changed_pin_makes_the_old_install_missing() {
    let root = crate::tests::scratch("provision-ledger-stale");
    let mut dep = dep_of("vm.qemu.x", "archive", ".t/q", ".t/q/bin");
    dep.sha256 = "a".repeat(64);
    fs::create_dir_all(under(&root, ".t/q/bin")).expect("铺 probe");
    record_installed(&root, &dep).expect("按旧身份登记");
    assert!(installed(
        &FileLedger::new(&root),
        &read_ledger(&root),
        &dep
    ));
    dep.sha256 = "b".repeat(64);
    assert!(
        !installed(&FileLedger::new(&root), &read_ledger(&root), &dep),
        "换了 pin 就是旧装"
    );
    assert_eq!(
        pending_of_kinds(
            &[dep.clone()],
            &FileLedger::new(&root),
            &["archive".to_string()]
        ),
        vec!["vm.qemu.x".to_string()]
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：`--ensure=toolchain` 在本机工具链都在场时是一条**不联网**的幂等命令（启动提示就靠它）。
/// 约束：按当前宿主清单铺出 probe（缺当前平台条目就如实跳过）；不下载、不写安装目录。
#[test]
fn ensure_spec_group_is_a_noop_when_every_toolchain_is_present() {
    let root = crate::tests::scratch("provision-ensure-group");
    let all = for_host(
        &deps().expect("清单"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    let toolchains: Vec<&Dep> = all.iter().filter(|d| d.kind == "toolchain").collect();
    if toolchains.is_empty() {
        eprintln!("[探针] 当前平台没有工具链条目，跳过");
        return;
    }
    for dep in &toolchains {
        fs::create_dir_all(under(&root, &dep.probe)).expect("铺 probe");
        record_installed(&root, dep).expect("台账");
    }
    let svc = service(&root);
    let mut lines: Vec<String> = Vec::new();
    svc.ensure_spec("toolchain", &mut |l| lines.push(l.to_string()))
        .expect("都在场时不该碰网络");
    assert!(lines.iter().any(|l| l.contains("没有缺项")), "{:?}", lines);
    let _ = fs::remove_dir_all(&root);
}

/// 目的：sha256 计算与已知向量一致（完整性闸的第一环：算法本身不能错）。
#[test]
fn sha256_matches_a_known_vector() {
    let dir = crate::tests::scratch("provision-sha256");
    let f = dir.join("abc.bin");
    fs::write(&f, b"abc").expect("写样本");
    assert_eq!(
        sha256_file(&f).expect("算 sha256"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 目的：缓存文件的校验按台账来——pin 对得上才放行；不符时**报出台账值、实际值与来源**（不删文件、不循环）；
///   没 pin 就如实不校验（`latest` 源 pin 上去必然腐烂）。
#[test]
fn cached_file_is_checked_against_the_pinned_hash() {
    let dir = crate::tests::scratch("provision-verify");
    let f = dir.join("asset.bin");
    fs::write(&f, b"abc").expect("写样本");
    let real = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let url = "https://example.test/asset.bin";
    // 大小写不敏感：台账里手抄的大写也要能对上。
    verify_cached("vm.demo", Some(&real.to_uppercase()), &f, url).expect("pin 对得上要放行");
    // 没 pin：不校验（否则 latest 源没法用）。
    verify_cached("vm.demo", None, &f, url).expect("没 pin 就不校验");
    // 不符：报台账值 / 实际值 / 来源，并且**不许删缓存**（删了就是重下死循环）。
    let bad = verify_cached("vm.demo", Some(&"0".repeat(64)), &f, url).expect_err("不符要拒绝");
    assert!(bad.contains(&"0".repeat(64)), "要报台账值：{}", bad);
    assert!(bad.contains(real), "要报实际值：{}", bad);
    assert!(bad.contains(url), "要报来源：{}", bad);
    assert!(
        f.is_file(),
        "不许静默删缓存（pin 过期时那会变成重下死循环）"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 目的：内核 ABI 必须带 9p 模块才算数——cloud 内核没有（`CONFIG_NET_9P` 没编），不能拿它当 9p 根的内核。
#[test]
fn only_a_kernel_with_9p_modules_counts() {
    let root = crate::tests::scratch("provision-kernel-9p");
    let base = root.join("base");
    let make = |abi: &str, with_9p: bool| {
        let dir = base
            .join("lib")
            .join("modules")
            .join(abi)
            .join("kernel")
            .join("net")
            .join("9p");
        fs::create_dir_all(&dir).expect("建模块目录");
        if with_9p {
            fs::write(dir.join("9pnet_virtio.ko.xz"), b"x").expect("写模块");
        }
    };
    make("7.0.0+deb13-cloud-amd64", false);
    make("6.12.111+deb13-amd64", true);
    assert!(
        !abi_has_9p(&base, "7.0.0+deb13-cloud-amd64"),
        "没有 9p 模块要判否"
    );
    assert!(
        abi_has_9p(&base, "6.12.111+deb13-amd64"),
        "带 9p 模块要判是"
    );
    // 已装的 ABI 里挑"能起 9p 根"的那个：`-rt-` 与 `-cloud-` 都不要。
    fs::create_dir_all(base.join("boot")).expect("建 boot");
    make("6.12.111+deb13-rt-amd64", true);
    fs::write(
        base.join("boot").join("vmlinuz-6.12.111+deb13-cloud-amd64"),
        b"k",
    )
    .expect("写内核");
    fs::write(
        base.join("boot").join("vmlinuz-6.12.111+deb13-rt-amd64"),
        b"k",
    )
    .expect("写内核");
    assert_eq!(usable_guest_abi(&base), None, "只有 cloud / rt 时不算可用");
    fs::write(base.join("boot").join("vmlinuz-6.12.111+deb13-amd64"), b"k").expect("写内核");
    assert_eq!(
        usable_guest_abi(&base).as_deref(),
        Some("6.12.111+deb13-amd64")
    );
    // 换内核要把两个稳定软链一起换指（否则 vmlinuz 还指着没 9p 的那个）；软链是 unix 概念。
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            "boot/vmlinuz-6.12.111+deb13-cloud-amd64",
            base.join("vmlinuz"),
        )
        .expect("先指 cloud");
        link_guest_kernel(&base, "6.12.111+deb13-amd64").expect("换指");
        assert_eq!(
            fs::read_link(base.join("vmlinuz")).expect("读链"),
            Path::new("boot/vmlinuz-6.12.111+deb13-amd64")
        );
    }
    // 没有软链的平台：换指如实报错，不假装成功。
    #[cfg(not(unix))]
    assert!(
        link_guest_kernel(&base, "6.12.111+deb13-amd64").is_err(),
        "不支持软链的平台要如实报错"
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：rootfs 的 Debian 大版本从 `/etc/debian_version` 读——没有就不挑版本。
#[test]
fn debian_major_reads_the_rootfs_version() {
    let root = crate::tests::scratch("provision-debian-major");
    assert_eq!(debian_major(&root), None, "没有 debian_version 就不挑版本");
    std::fs::create_dir_all(root.join("etc")).expect("建 etc");
    std::fs::write(root.join("etc").join("debian_version"), "13.1\n").expect("写版本");
    assert_eq!(debian_major(&root).as_deref(), Some("13"));
    let _ = std::fs::remove_dir_all(&root);
}
/// 目的：归档里的入口程序装完必须能跑——归档不带 unix 权限位时（0644）要补上可执行位。
#[cfg(unix)]
#[test]
fn archive_probe_gets_an_executable_bit() {
    use std::os::unix::fs::PermissionsExt;
    let root = crate::tests::scratch("provision-archive-exec");
    let cache = crate::units::pure::layout::api::vm(&root).join("cache");
    fs::create_dir_all(&cache).expect("建缓存");
    let src = root.join("src");
    fs::create_dir_all(&src).expect("建源目录");
    let tool = src.join("tool");
    fs::write(&tool, b"#!/bin/sh\n").expect("写入口程序");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o644)).expect("归档里就是 0644");
    {
        let f = fs::File::create(cache.join("t.tar")).expect("建 tar");
        let mut b = tar::Builder::new(f);
        b.append_dir_all(".", &src).expect("打包");
        b.finish().expect("收尾");
    }
    let dep = Dep {
        id: "x.archive".to_string(),
        os: "any".to_string(),
        arch: "any".to_string(),
        kind: "archive".to_string(),
        install: "data/.vm/tool".to_string(),
        probe: "data/.vm/tool/tool".to_string(),
        guest: None,
        family: None,
        toolchain: None,
        source: "release:t.tar".to_string(),
        strip: 0,
        size_mb: 1,
        sha256: String::new(),
        note: String::new(),
    };
    let links = BTreeMap::from([(
        "release.base".to_string(),
        "https://example.invalid/".to_string(),
    )]);
    run(
        &root,
        &[dep],
        &links,
        &[],
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("补齐");
    let mode = fs::metadata(
        crate::units::pure::layout::api::vm(&root)
            .join("tool")
            .join("tool"),
    )
    .expect("读入口程序")
    .permissions()
    .mode();
    assert!(
        mode & 0o111 != 0,
        "入口程序要能跑（拿到 {:o}）",
        mode & 0o777
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：单文件安装按 probe 的文件名落进安装目录。
#[test]
fn install_file_uses_probe_name() {
    let root = crate::tests::scratch("provision-file");
    let cache = crate::units::pure::layout::api::vm(&root).join("cache");
    fs::create_dir_all(&cache).expect("建缓存");
    fs::write(cache.join("a.bin"), b"qcow2").expect("写缓存");
    let dep = Dep {
        id: "g".to_string(),
        os: "any".to_string(),
        arch: "any".to_string(),
        kind: "file".to_string(),
        install: "data/.vm/guest/debian".to_string(),
        probe: "data/.vm/guest/debian/rootfs.qcow2".to_string(),
        guest: Some("debian".to_string()),
        family: None,
        toolchain: None,
        source: "release:a.bin".to_string(),
        strip: 0,
        size_mb: 0,
        sha256: String::new(),
        note: String::new(),
    };
    let mut links = BTreeMap::new();
    links.insert(
        "release.base".to_string(),
        "https://example.invalid".to_string(),
    );
    run(
        &root,
        &[dep],
        &links,
        &[],
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("单文件安装");
    assert!(
        crate::units::pure::layout::api::vm(&root)
            .join("guest")
            .join("debian")
            .join("rootfs.qcow2")
            .is_file()
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：虚拟根清单按 guest 归并——多条条目共用一个根，缺哪条如实列出来。
#[test]
fn guest_bases_merge_manifest_entries_by_guest() {
    let root = crate::tests::scratch("provision-guests");
    let base = crate::units::pure::layout::api::vm(&root)
        .join("guest")
        .join("debian");
    fs::create_dir_all(&base).expect("建虚拟根");
    fs::write(base.join("vmlinuz"), b"x").expect("写内核");
    fs::write(
        base.join("guest.yaml"),
        "id: debian-test\nos: linux\narch: amd64\nagent: qga\nclients: []\nruntimes: [python, node]\n",
    )
    .expect("写画像");
    let dep = |id: &str, probe: &str, guest: &str| Dep {
        id: id.to_string(),
        os: "any".to_string(),
        arch: "any".to_string(),
        kind: "file".to_string(),
        install: "data/.vm/guest/debian".to_string(),
        probe: probe.to_string(),
        guest: Some(guest.to_string()),
        family: None,
        toolchain: None,
        source: "release:a".to_string(),
        strip: 0,
        size_mb: 0,
        sha256: String::new(),
        note: String::new(),
    };
    // 镜像那条已按当前清单装好（台账登记过），运行期那条还没装。
    let image = dep("g.img", "data/.vm/guest/debian/vmlinuz", "debian");
    record_installed(&root, &image).expect("台账");
    let svc = service(&root);
    // 两条条目同属一个虚拟根：都在场 = 就绪；缺一条 = 如实列出缺哪条。
    let both = svc
        .guest_bases_of(&[
            dep("g.img", "data/.vm/guest/debian/vmlinuz", "debian"),
            dep("g.extra", "data/.vm/guest/debian/initrd.img", "debian"),
        ])
        .expect("清单");
    assert_eq!(both.len(), 1, "同一个虚拟根归并成一条：{:?}", both);
    assert_eq!(both[0].guest, "debian");
    assert_eq!(both[0].label, "debian-test", "显示名取画像 id");
    assert_eq!(both[0].os, "linux");
    assert_eq!(
        both[0].runtimes,
        vec!["python".to_string(), "node".to_string()],
        "画像声明的运行能力要带出来（界面据此说明它自带什么）"
    );
    assert!(!both[0].ready, "少一条就不算装齐");
    assert_eq!(both[0].missing, vec!["g.extra".to_string()]);
    assert_eq!(both[0].install, "data/.vm/guest/debian");
    let one = svc
        .guest_bases_of(&[dep("g.img", "data/.vm/guest/debian/vmlinuz", "debian")])
        .expect("清单");
    assert!(one[0].ready && one[0].missing.is_empty(), "{:?}", one[0]);
    // 已安装且兼容的 guest-tools manifest 的运行能力也要并入 GuestBase，选型界面才不会再报缺 python/node。
    let vdir = base.join("tools").join("v-test");
    fs::create_dir_all(&vdir).expect("建 guest-tools 版本目录");
    fs::write(
        base.join("tools").join("current.json"),
        "{\"version\":\"v-test\"}",
    )
    .expect("写指针");
    fs::write(
        vdir.join("guest-tools.json"),
        serde_json::json!({
            "schema": 1, "version": "v-test", "generation": 1, "target": "linux-x86_64",
            "base_abi": "debian-13", "protocol": 1, "min_host": "0.1.0",
            "runtimes": ["go", "python", "node"], "path": []
        })
        .to_string(),
    )
    .expect("写 guest-tools manifest");
    let merged = svc
        .guest_bases_of(&[dep("g.img", "data/.vm/guest/debian/vmlinuz", "debian")])
        .expect("清单");
    assert_eq!(
        merged[0].runtimes,
        vec!["python", "node", "go"],
        "guest-tools 的运行能力要并入 GuestBase"
    );
    let _ = fs::remove_dir_all(&root);
}

/// 目的：状态读真实文件系统——probe 在场才判在位。
#[test]
fn status_reads_real_filesystem() {
    let root = crate::tests::scratch("provision-status");
    let svc = service(&root);
    let items = svc.status().expect("状态");
    assert!(
        items.iter().all(|s| !s.present),
        "空根下都算缺：{:?}",
        items
    );
    // 按当前平台挑一条，把 probe 造出来（macOS 无清单条目，跳过）。
    let host = for_host(
        &deps().expect("清单"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    if let Some(dep) = host.into_iter().next() {
        let probe = under(&root, &dep.probe);
        fs::create_dir_all(probe.parent().expect("probe 有父目录")).expect("建目录");
        fs::write(&probe, b"x").expect("写 probe");
        record_installed(&root, &dep).expect("台账");
        let items = svc.status().expect("状态");
        let hit = items.iter().find(|s| s.id == dep.id).expect("条目在");
        assert!(hit.present, "probe 在场就该判在位：{}", dep.probe);
    }
    let _ = fs::remove_dir_all(&root);
}

/// 目的：补齐内核——缓存命中时只解包不下载，装完按 probe 校验（不依赖网络）。
#[test]
fn install_core_uses_cache_and_checks_probe() {
    let root = crate::tests::scratch("provision-install");
    let cache = crate::units::pure::layout::api::vm(&root).join("cache");
    fs::create_dir_all(&cache).expect("建缓存");
    let tar_path = cache.join("a.tar");
    {
        let f = fs::File::create(&tar_path).expect("建 tar");
        let mut b = tar::Builder::new(f);
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, "f.txt", &b"hello"[..])
            .expect("写文件");
        b.finish().expect("收尾");
    }
    let dep = Dep {
        id: "x".to_string(),
        os: "any".to_string(),
        arch: "any".to_string(),
        kind: "archive".to_string(),
        install: "data/.vm/x".to_string(),
        probe: "data/.vm/x/f.txt".to_string(),
        guest: None,
        family: None,
        toolchain: None,
        source: "release:a.tar".to_string(),
        strip: 0,
        size_mb: 0,
        sha256: String::new(),
        note: String::new(),
    };
    let mut links = BTreeMap::new();
    links.insert(
        "release.base".to_string(),
        "https://example.invalid".to_string(),
    );
    let mut lines: Vec<String> = Vec::new();
    run(
        &root,
        &[dep],
        &links,
        &[],
        &AtomicBool::new(false),
        &mut |l| lines.push(l.to_string()),
    )
    .expect("从缓存装");
    assert!(
        crate::units::pure::layout::api::vm(&root)
            .join("x")
            .join("f.txt")
            .is_file(),
        "装完 probe 要在：{:?}",
        lines
    );
    assert!(lines.iter().any(|l| l.contains("用缓存")), "{:?}", lines);
    let _ = fs::remove_dir_all(&root);
}

/// 目的：内容没变、清单只把落点改了时只搬家——不重下也不重解（连缓存都没了也照样成）。
/// 约束：搬家后旧位置不再留着，台账落点跟着新位置走（否则下次又判成位置变了）。
#[test]
fn a_moved_placement_relocates_without_downloading() {
    let root = crate::tests::scratch("provision-relocate");
    let cache = crate::units::pure::layout::api::vm(&root).join("cache");
    fs::create_dir_all(&cache).expect("建缓存");
    let tar_path = cache.join("a.tar");
    {
        let f = fs::File::create(&tar_path).expect("建 tar");
        let mut b = tar::Builder::new(f);
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, "f.txt", &b"hello"[..])
            .expect("写文件");
        b.finish().expect("收尾");
    }
    let mut dep = Dep {
        id: "x".to_string(),
        os: "any".to_string(),
        arch: "any".to_string(),
        kind: "archive".to_string(),
        install: "data/.vm/x".to_string(),
        probe: "data/.vm/x/f.txt".to_string(),
        guest: None,
        family: None,
        toolchain: None,
        source: "release:a.tar".to_string(),
        strip: 0,
        size_mb: 0,
        sha256: String::new(),
        note: String::new(),
    };
    let mut links = BTreeMap::new();
    links.insert(
        "release.base".to_string(),
        "https://example.invalid".to_string(),
    );
    run(
        &root,
        std::slice::from_ref(&dep),
        &links,
        &[],
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("先按旧落点装好");
    fs::remove_file(&tar_path).expect("删掉缓存");
    dep.install = "data/.vm/y".to_string();
    dep.probe = "data/.vm/y/f.txt".to_string();
    let mut lines: Vec<String> = Vec::new();
    run(
        &root,
        std::slice::from_ref(&dep),
        &links,
        &[],
        &AtomicBool::new(false),
        &mut |l| lines.push(l.to_string()),
    )
    .expect("换位置只该搬家，不该碰网络");
    assert!(
        lines.iter().any(|l| l.contains("位置变了")),
        "要如实说搬了：{:?}",
        lines
    );
    assert!(
        under(&root, "data/.vm/y/f.txt").is_file(),
        "产物要在新落点：{:?}",
        lines
    );
    assert!(!under(&root, "data/.vm/x").exists(), "旧落点不该留着");
    let entry = read_ledger(&root).remove("x").expect("台账还在");
    assert_eq!(entry.placement.install, "data/.vm/y", "台账落点跟新位置");
    let _ = fs::remove_dir_all(&root);
}

/// 目的：基础工具链装好后的登记与启动期读取是同一份事实：安装（补齐管线写 active.json）→
///   启动期（entry 读同一份）把项目 bin 前置到 PATH；缺 bin 的工具如实算缺，不假装装上。
#[test]
fn installed_toolchains_are_registered_and_read_back_at_startup() {
    let Some(target) = crate::entry::toolchains::target() else {
        return;
    };
    let root = crate::tests::scratch("toolchains-register");
    // 三个工具：python 的两个 bin 目录都在场；node 的安装目录不在场（缺件）；
    // pwsh 的 bin 声明是安装根本身（"."，PowerShell 便携包把 pwsh.exe 放在根）。
    let py = format!(".tools/toolchains/{}/python/9.9.9", target);
    let pwsh = format!(".tools/toolchains/{}/pwsh/9.9.9", target);
    std::fs::create_dir_all(root.join(&py).join("bin")).unwrap();
    std::fs::create_dir_all(root.join(&py).join("site")).unwrap();
    std::fs::create_dir_all(root.join(&pwsh)).unwrap();
    let deps = [
        toolchain_dep("toolchain.python", target, &py, &["bin", "site"], "python"),
        toolchain_dep(
            "toolchain.node",
            target,
            ".tools/toolchains/x/node/1",
            &["bin"],
            "node",
        ),
        toolchain_dep("toolchain.pwsh", target, &pwsh, &["."], "pwsh"),
    ];
    sync_toolchain_active(&root, &deps).expect("登记 active.json");
    let file = root.join(".tools").join("toolchains").join("active.json");
    let raw = std::fs::read_to_string(&file).expect("active.json 要在场");
    let c = crate::entry::toolchains::compose(&root, &raw, std::ffi::OsStr::new(""), target)
        .expect("启动期要能读");
    assert_eq!(
        c.active,
        vec![
            ("python".to_string(), "9.9.9".to_string()),
            ("pwsh".to_string(), "9.9.9".to_string()),
        ],
        "只登记 bin 目录都在场的工具"
    );
    assert_eq!(c.missing, vec!["node".to_string()], "缺件如实算缺");
    let parts: Vec<_> = std::env::split_paths(&c.path).collect();
    let first = parts.first().expect("PATH 有第一段");
    assert_eq!(first, &root.join(&py).join("bin"), "项目 bin 要前置到 PATH");
    assert!(
        parts.iter().any(|p| p == &root.join(&pwsh)),
        "bins 为 . 时安装根直接进 PATH：{:?}",
        parts
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：造一条 kind: toolchain 的清单条目（字段形状与 dependencies.yaml 一致）。
fn toolchain_dep(id: &str, target: &str, install: &str, bins: &[&str], tool: &str) -> Dep {
    Dep {
        id: id.to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        install: install.to_string(),
        probe: format!("{}/{}", install, bins.first().copied().unwrap_or("bin")),
        source: "toolchain.python.3.15.3.windows-x86_64".to_string(),
        kind: "toolchain".to_string(),
        guest: None,
        toolchain: Some(ToolchainSpec {
            tool: tool.to_string(),
            version: "9.9.9".to_string(),
            target: Some(target.to_string()),
            bins: bins.iter().map(|b| b.to_string()).collect(),
            wrappers: false,
            typescript: None,
        }),
        family: None,
        strip: 0,
        size_mb: 0,
        sha256: String::new(),
        note: String::new(),
    }
}

/// 目的：给 guest 更新状态测试的只读文本取数替身；不联网，下载/摘要路径不走它。
struct ChannelOnlyFetch(String);
impl Fetcher for ChannelOnlyFetch {
    fn text(&self, _url: &str) -> Result<String, String> {
        Ok(self.0.clone())
    }
    fn digest(&self, path: &Path) -> Result<String, String> {
        sha256_file(path)
    }
    fn download(
        &self,
        _url: &str,
        _dest: &Path,
        _expected_sha256: Option<&str>,
        _on_line: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        Err("状态测试不应下载".to_string())
    }
}

/// 目的：VM 启动前的更新状态按真实文件 hash 判定：manifest sha、guest pin sha、mini 二进制 sha。
#[test]
fn guest_status_compares_manifest_and_mini_hashes_not_only_versions() {
    if std::env::var_os("SOLOMNI_GUEST_CLI").is_some() {
        return; // 本机显式覆盖会影响 guest_cli_path；该用例只验证项目内路径。
    }
    let root = crate::tests::scratch("provision-guest-update-hash-status");
    crate::tests::doubles::assembly::test_guest_at(&root, "debian-13");
    let guest = crate::units::pure::layout::api::vm(&root)
        .join("guest")
        .join("debian-13");
    let version = "v-test";
    let vdir = guest.join("tools").join(version);
    fs::create_dir_all(&vdir).expect("建 tools 版本目录");
    fs::write(
        guest.join("tools").join("current.json"),
        "{\"version\":\"v-test\"}",
    )
    .expect("写 current");
    let manifest = serde_json::json!({
        "schema": 1, "version": version, "generation": 1, "target": "linux-x86_64",
        "base_abi": "debian-13", "protocol": 1, "min_host": "0.1.0",
        "runtimes": [], "path": []
    });
    fs::write(vdir.join("guest-tools.json"), manifest.to_string()).expect("写 manifest");
    let manifest_sha = sha256_file(&vdir.join("guest-tools.json")).expect("manifest sha");
    let cli = crate::units::pure::layout::api::vm(&root)
        .join("guest-cli")
        .join("solomni");
    fs::create_dir_all(cli.parent().expect("cli 有父目录")).expect("建 guest-cli");
    fs::write(&cli, b"fake local mini").expect("写 guest-cli");
    let mini_sha = sha256_file(&cli).expect("mini sha");
    let guest_dep = deps()
        .expect("依赖清单")
        .into_iter()
        .find(|d| d.id == "vm.guest.debian-13")
        .expect("debian-13 基础依赖");
    let channel = serde_json::json!({
        "schema": 1, "generation": 1,
        "targets": {"linux-x86_64": {
            "version": version, "url": "https://example.invalid/tools.qcow2",
            "sha256": "a".repeat(64), "size": 10, "base_abi": "debian-13",
            "protocol": 1, "min_host": "0.1.0",
            "manifest_url": "https://example.invalid/guest-tools.json",
            "manifest_sha256": manifest_sha
        }},
        "guests": {"debian-13": {
            "version": "debian-13-20261217-2695", "url": "https://example.invalid/guest.tar.xz",
            "sha256": guest_dep.sha256, "size": guest_dep.size_mb.max(1)
        }},
        "solomni_mini": {"linux-x86_64": {
            "version": "0.1.0-abc", "url": "https://example.invalid/mini.tar.gz",
            "sha256": "b".repeat(64), "size": 21, "binary_sha256": mini_sha
        }}
    });
    let mut deps_with_fetch = adapters(&root);
    deps_with_fetch.fetch = Arc::new(ChannelOnlyFetch(channel.to_string()));
    let svc = ProvisionService::new(&root, deps_with_fetch);
    let status = svc.guest_tools_status().expect("状态");
    assert_eq!(status["available"], false, "manifest sha 与版本都对齐");
    assert_eq!(status["guest"]["available"], false, "guest pin sha 对齐");
    assert_eq!(
        status["solomni_mini"]["available"], false,
        "mini 二进制 sha 对齐"
    );

    let mut changed = channel;
    changed["solomni_mini"]["linux-x86_64"]["binary_sha256"] = serde_json::json!("f".repeat(64));
    let mut deps_with_fetch = adapters(&root);
    deps_with_fetch.fetch = Arc::new(ChannelOnlyFetch(changed.to_string()));
    let svc = ProvisionService::new(&root, deps_with_fetch);
    let status = svc.guest_tools_status().expect("状态");
    assert_eq!(status["guest"]["available"], false);
    assert_eq!(
        status["solomni_mini"]["available"], true,
        "远端 binary hash 改变后要在 VM 启动前提示更新"
    );
    let _ = fs::remove_dir_all(&root);
}
