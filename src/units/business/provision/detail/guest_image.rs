//! 目的：guest 根文件系统镜像的装配根——把 deb 选型、initrd 配方、ext4 属性三块拼成一条 install。
//! 管：`Ext4Images` 适配器、`install_guest_rootfs` 的多步构造、基线打包与系统清理。
//! 不管：deb / 内核 / agent 的选型与解包（`deb.rs`）、initrd 配方与脚本（`initrd.rs`）、ext4 属性与 debugfs 工具（`image.rs`）。
//! 联动：service 的 guest-rootfs 分支经 GuestImage 调进来；本目录是 provision 里唯一碰 ext4 工具链的地方。

mod deb;
mod image;
mod initrd;
mod runtime;

pub(crate) use deb::*;
pub(crate) use image::*;
pub(crate) use initrd::*;
pub(crate) use runtime::*;

use crate::kernel::api::fs as kfs;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::units::business::provision::detail::host::{ensure_executable, run_tool, symlink};
use crate::units::business::provision::domain::{Dep, link, under};
use crate::units::business::provision::ports::{Fetcher, GuestImage};
use crate::units::business::sandbox::api::write_image;

/// 目的：ext4 基线镜像的适配器——下载（内核 / QGA）经 Fetcher，落盘与工具链在本文件。
pub struct Ext4Images {
    root: PathBuf,
    fetch: Arc<dyn Fetcher>,
}

impl Ext4Images {
    pub fn new(root: &Path, fetch: Arc<dyn Fetcher>) -> Ext4Images {
        Ext4Images {
            root: root.to_path_buf(),
            fetch,
        }
    }
}

impl GuestImage for Ext4Images {
    fn install(
        &self,
        dep: &Dep,
        cached: &Path,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        install_guest_rootfs(&self.root, dep, cached, self.fetch.as_ref(), on_line)
    }
}

/// 目的：清掉 cloud 镜像留下的、在 9p 根下会掉进 emergency 的东西。
pub(crate) fn sanitize_guest_base(base: &Path) -> Result<(), String> {
    kfs::write(
        None,
        &base.join("etc").join("fstab"),
        "# guest root 由内核命令行给出（磁盘镜像 /dev/vda），这里不写 fstab 条目。
"
        .as_bytes(),
        kfs::Expect::Any,
    )
    .map(|_| ())
    .map_err(|fault| format!("写 fstab 失败：{}", fault.message))?;
    let mask = base
        .join("etc")
        .join("systemd")
        .join("system")
        .join("systemd-remount-fs.service");
    if mask.symlink_metadata().is_err() {
        kfs::ensure_dir(mask.parent().expect("有父目录")).map_err(|fault| fault.message)?;
        symlink("/dev/null", &mask).map_err(|e| format!("mask remount 失败：{}", e))?;
    }
    Ok(())
}

/// 目的：Linux guest 基础根的多步构造——cloud 镜像 → rootfs 目录 + 通用内核 + 9p initrd + qemu-guest-agent。
/// 约束：只写项目内；调系统工具（sfdisk / dd / debugfs / ar / unshare），不依赖任何 Node 脚本；源在 links.yaml 的 guest.*，镜像 tar 已由调用方下到缓存。
pub(crate) fn install_guest_rootfs(
    root: &Path,
    dep: &Dep,
    image_tar: &Path,
    fetch: &dyn Fetcher,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let family = family_of(dep)?;
    let base = under(root, &dep.install);
    let cache = crate::units::resource::vmstore::api::paths(root).downloads();
    kfs::ensure_dir(&base)
        .map_err(|fault| format!("建 {} 失败：{}", base.display(), fault.message))?;
    let disk = cache.join("disk.raw");
    if !disk.is_file() {
        on_line("解开 cloud 镜像 tar（disk.raw）");
        let x = cache.join("image-x");
        let _ = kfs::remove_tree(&x);
        kfs::ensure_dir(&x)
            .map_err(|fault| format!("建 {} 失败：{}", x.display(), fault.message))?;
        // 2 GB 的 disk.raw 在 tar 里是 **GNU sparse**：用系统 tar 展开（纯 Rust 解包暂不支持稀疏项）。
        let tar = run_tool(
            "tar",
            vec![
                "-xf".to_string(),
                image_tar.to_string_lossy().into_owned(),
                "-C".to_string(),
                x.to_string_lossy().into_owned(),
            ],
            None,
            std::time::Duration::from_secs(600),
        )?;
        if !tar.ok() {
            return Err(format!(
                "tar 解 cloud 镜像失败：{}",
                tar.stderr_text().trim()
            ));
        }
        let found = fs::read_dir(&x)
            .map_err(|e| format!("读 {} 失败：{}", x.display(), e))?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| p.file_name().map(|n| n == "disk.raw").unwrap_or(false))
            .ok_or_else(|| "cloud 镜像 tar 里没有 disk.raw".to_string())?;
        kfs::move_file(&found, &disk)
            .map_err(|fault| format!("搬 disk.raw 失败：{}", fault.message))?;
        let _ = kfs::remove_tree(&x);
    } else {
        on_line("用已有 disk.raw（缓存）");
    }
    let rootfs = cache.join("rootfs.ext4");
    if !rootfs.is_file() {
        on_line("从 GPT 取 root 分区（sfdisk + dd）");
        let (start, size) = root_partition(&disk)?;
        let dd = run_tool(
            "dd",
            vec![
                format!("if={}", disk.display()),
                format!("of={}", rootfs.display()),
                "bs=512".to_string(),
                format!("skip={start}"),
                format!("count={size}"),
                "status=none".to_string(),
            ],
            None,
            std::time::Duration::from_secs(600),
        )?;
        if !dd.ok() {
            return Err(format!("dd 取 root 分区失败：{}", dd.stderr_text().trim()));
        }
    }
    // 重新构造前先清掉上一次的镜像产物：留着它，rdump 出来的目录里就多一份旧 rootfs.ext4，
    // 打新镜像时会被整个包进去（体积翻倍、内容还是过期的）。
    let stale_image = base.join("rootfs.ext4");
    if stale_image.is_file() {
        kfs::remove_tree(&stale_image)
            .map_err(|fault| format!("清旧镜像失败：{}", fault.message))?;
    }
    if !base.join("etc").join("os-release").is_file() {
        on_line(&format!("把 rootfs 解到 {}（debugfs rdump）", dep.install));
        extract_guest_rootfs(&rootfs, &base)?;
    }
    // 这时目录树与源镜像一一对应：先把"打包会丢的属性"读出来（之后会装内核 / agent，树不再对应）。
    let attrs = guest_attrs_to_restore(&rootfs, &base)?;
    let abi = ensure_guest_kernel(&cache, &base, fetch, on_line)?;
    ensure_guest_qga(&cache, &base, fetch, on_line)?;
    sanitize_guest_base(&base)?;
    bake_default_runtimes(&base, on_line)?;
    configure_guest_network(&base)?;
    disable_cloud_init(&base, on_line)?;
    ensure_guest_initrd(&base, &abi, family, on_line)?;
    link_guest_kernel(&base, &abi)?;
    let py3 = base.join("usr").join("bin").join("python3");
    let py = base.join("usr").join("bin").join("python");
    if py3.is_file() && !py.exists() {
        let _ = symlink("python3", &py);
    }
    // 画像：虚拟根对世界的自我介绍（列表显示名与 os 从这里读）；运行能力在构建期已逐个自证。
    let image = crate::units::business::sandbox::api::GuestImage::linux(
        "debian-13-genericcloud-amd64",
        base.join("rootfs.ext4"),
        None,
        None,
    );
    let runtimes: Vec<String> = DEFAULT_RUNTIMES.iter().map(|s| (*s).to_string()).collect();
    write_image(&base, &image, &runtimes, DEFAULT_CLIENTS)?;
    on_line("写 guest.yaml（QGA 通道、默认运行能力与共享客户端画像）");
    // 运行产物是**磁盘镜像**（会话靠每租约可写层并发，谁也不写基础镜像）；目录只在这条构造链里当中间产物。
    pack_guest_base(&base, &cache, on_line)?;
    // rdump 与 mke2fs 都拿不到源镜像里的特权位 / 属主、属组：按刚读出的清单在**镜像上**回填并核对。
    if !attrs.is_empty() {
        on_line(&format!(
            "按源镜像回填 {} 条属性（特权位 / 属主）",
            attrs.len()
        ));
    }
    restore_guest_image_attrs(&base.join("rootfs.ext4"), &attrs)?;
    Ok(())
}

/// 目的：CI 的 guest 虚根构建入口——以 links.yaml 的固定快照为输入，产出两平台共用的那一格虚拟根目录。
/// 约束：只跑在 Linux 宿主（`unshare -r` / `mke2fs -d` 等构造工具只在 Linux 有）；构建前清掉旧虚根与旧中间物，
///   不拿上一次的 disk.raw / rootfs.ext4 冒充这次快照。
pub(crate) fn build_guest_image_artifact(
    root: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let url = link("guest.debian.snapshot")
        .ok_or_else(|| "links.yaml 缺 guest.debian.snapshot".to_string())?;
    let pin = link("guest.debian.snapshot.sha256")
        .ok_or_else(|| "links.yaml 缺 guest.debian.snapshot.sha256".to_string())?;
    let name = url
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| format!("guest.debian.snapshot 不是可识别的 URL：{url}"))?;
    let cache = crate::units::resource::vmstore::api::paths(root).downloads();
    kfs::ensure_dir(&cache)
        .map_err(|fault| format!("建 {} 失败：{}", cache.display(), fault.message))?;
    let tar = cache.join(name);
    let fetch = crate::units::business::provision::detail::fetch::HttpFetch::new(15, 7200);
    if !tar.is_file() {
        on_line(&format!("下载固定快照 {name}"));
        fetch.download(&url, &tar, on_line)?;
    }
    let got = fetch.digest(&tar)?;
    if !got.eq_ignore_ascii_case(pin.trim()) {
        return Err(format!(
            "快照校验不符：{} 的 sha256 是 {got}，links.yaml 记的是 {pin}",
            tar.display()
        ));
    }
    let target = crate::units::business::provision::domain::deps()?
        .into_iter()
        .find(|d| d.guest.as_deref() == Some("debian-13"))
        .ok_or_else(|| "dependencies.yaml 没有共用的 debian-13 虚拟根归档条目".to_string())?;
    let base = under(root, &target.install);
    if base.exists() {
        kfs::remove_tree(&base)
            .map_err(|fault| format!("清旧虚拟根 {} 失败：{}", base.display(), fault.message))?;
    }
    for stale in ["disk.raw", "rootfs.ext4"] {
        let p = cache.join(stale);
        if p.is_file() {
            kfs::remove_tree(&p)
                .map_err(|fault| format!("清旧缓存 {} 失败：{}", p.display(), fault.message))?;
        }
    }
    let mut dep = target;
    dep.kind = "guest-rootfs".to_string();
    dep.family = Some("debian".to_string());
    dep.source = "guest.debian.snapshot".to_string();
    dep.sha256.clear();
    dep.size_mb = 0;
    install_guest_rootfs(root, &dep, &tar, &fetch, on_line)
}

/// 目的：把构造好的 rootfs 目录打成**磁盘镜像**（`rootfs.ext4`，raw），然后删掉目录中间产物。
/// 参数：base = 虚拟根目录（内核 / initrd / guest.yaml 与镜像并排）；cache = 打包临时落点；on_line = 进度行。
/// 约束：只在 Linux 宿主上跑——`unshare -r` 拿假 root，镜像里的属主才会是 0（否则会写成调用者 uid）；
///   调用前目录已定稿（内核 / agent / initrd / 画像都写完）。
pub(crate) fn pack_guest_base(
    base: &Path,
    cache: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    // 内核 / initrd 现在是软链（`vmlinuz` → `boot/vmlinuz-<abi>`）：落成实体文件，否则删目录后就成了悬空链。
    for name in ["vmlinuz", "initrd.img"] {
        let link = base.join(name);
        if fs::symlink_metadata(&link).is_err()
            || !fs::symlink_metadata(&link)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
        {
            continue;
        }
        let tmp = base.join(format!("{}.solid", name));
        kfs::copy_file(&link, &tmp)
            .map_err(|fault| format!("把 {name} 落成实体文件失败：{}", fault.message))?;
        kfs::remove_tree(&link)
            .map_err(|fault| format!("换掉 {name} 软链失败：{}", fault.message))?;
        kfs::move_file(&tmp, &link)
            .map_err(|fault| format!("放回 {name} 失败：{}", fault.message))?;
    }
    let used = dir_bytes(base)?;
    // 留足余量：guest 里 apt 要下索引（压缩的也有几十 MB）、装 C/C++（约 300 MB）、解 Node（约 200 MB）、写日志——
    // 1.6 GiB 的旧镜像在维护启动装基础工具链时会真的空间不足（Write error 28）。下限 1 GB、至少 1.5 GB 余量。
    let slack = std::cmp::max(1536 << 20, used / 2);
    let need = std::cmp::max(1u64 << 30, used + slack);
    let blocks = need.div_ceil(4096);
    let tmp_img = cache.join("pack.ext4");
    let _ = kfs::remove_tree(&tmp_img);
    on_line(&format!(
        "把 rootfs 打成磁盘镜像（{} MiB，目录占用 {} MiB）",
        need >> 20,
        used >> 20
    ));
    // `-d` 从目录灌内容；假 root 里跑，镜像属主才是 root。**必须显式 `-b 4096`**：位置参数按块大小解释，
    // 不给时 mke2fs 会按体积选 1024 字节块（并套用 small 的 4096 字节/inode），镜像缩成约四分之一而装不下。
    let made = run_tool(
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
            base.to_string_lossy().into_owned(),
            tmp_img.to_string_lossy().into_owned(),
            blocks.to_string(),
        ],
        None,
        std::time::Duration::from_secs(600),
    )?;
    if !made.ok() {
        return Err(format!(
            "unshare + mke2fs 失败（要 e2fsprogs 且内核允许非特权用户命名空间）：{}",
            made.stderr_text().trim()
        ));
    }
    let image = base.join("rootfs.ext4");
    kfs::move_file(&tmp_img, &image)
        .map_err(|fault| format!("放 rootfs.ext4 失败：{}", fault.message))?;
    // 中间产物删掉：虚拟根只剩 磁盘镜像 + 内核 + initrd + 画像（没有第二份真相）。
    purge_except(
        base,
        &["rootfs.ext4", "vmlinuz", "initrd.img", "guest.yaml"],
    )?;
    on_line("磁盘镜像就位，目录中间产物已清掉");
    Ok(())
}
