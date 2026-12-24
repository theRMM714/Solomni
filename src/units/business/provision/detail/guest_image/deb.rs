//! 目的：guest 基础根里 deb 与内核 / agent 的选型、解包与落位。
//! 管：分区定位、版本比较、包名挑选、ar 解包、ABI 判定、通用内核与 qemu-guest-agent 的装入、vmlinuz / initrd.img 软链。
//! 不管：initrd 怎么生成（`initrd.rs`）、ext4 落盘与属性（`guest_image.rs` / `image.rs`）。
//! 联动：`install_guest_rootfs` 按 内核 → initrd → agent 的顺序调用本模块。

use super::*;
/// 目的：从 GPT 里取 Linux root 分区（type GUID 优先，退第一个）的 (start, size)，单位 512 字节扇区。
pub(crate) fn root_partition(disk: &Path) -> Result<(u64, u64), String> {
    let args = vec!["-J".to_string(), disk.to_string_lossy().into_owned()];
    let out = crate::kernel::api::process::run_to_end(&crate::kernel::api::process::Run {
        program: Path::new("sfdisk"),
        args: &args,
        env: &[],
        cwd: None,
        timeout: std::time::Duration::from_secs(120),
        stdin: None,
        owner: "guest-image",
    })
    .map_err(|e| format!("跑不了 sfdisk（需要 util-linux）：{}", e))?;
    if !out.ok() {
        return Err("sfdisk 读分区表失败".to_string());
    }
    let table: serde_json::Value = serde_json::from_str(&out.stdout_text())
        .map_err(|e| format!("sfdisk 输出不是 JSON：{}", e))?;
    let parts = table
        .get("partitiontable")
        .and_then(|t| t.get("partitions"))
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();
    let root = parts
        .iter()
        .find(|p| {
            p.get("type").and_then(|t| t.as_str()) == Some("4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709")
        })
        .or_else(|| parts.first())
        .ok_or_else(|| "cloud 镜像里没有分区".to_string())?;
    let start = root
        .get("start")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "分区缺 start".to_string())?;
    let size = root
        .get("size")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "分区缺 size".to_string())?;
    Ok((start, size))
}

/// 目的：把版本号里的数字段零填充，得到一个可字典序比较的键（数字感知排序）。
pub(crate) fn version_key(s: &str) -> String {
    let mut out = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push_str(&format!("{:0>12}", num));
                num.clear();
            }
            out.push(c);
        }
    }
    if !num.is_empty() {
        out.push_str(&format!("{:0>12}", num));
    }
    out
}

/// 目的：从目录页里挑出候选 .deb 名（前缀 + 必须包含两段判据），按版本号取最新。
pub(crate) fn pick_deb(text: &str, prefix: &str, must_contain: &str) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    for tok in text.split(|c: char| {
        !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '_' | '.' | '~' | ':'))
    }) {
        if tok.starts_with(prefix)
            && tok.ends_with(".deb")
            && tok.contains(must_contain)
            && !names.iter().any(|n| n == tok)
        {
            names.push(tok.to_string());
        }
    }
    names.into_iter().max_by_key(|n| version_key(n))
}

/// 目的：把 .deb 的 data.tar.* 解进目标（先 ar 取成员，不跑 maintainer 脚本）。
pub(crate) fn extract_deb(deb: &Path, dest: &Path, cache: &Path) -> Result<(), String> {
    let tmp = cache.join("deb-x");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("建 {} 失败：{}", tmp.display(), e))?;
    let args = vec!["x".to_string(), deb.to_string_lossy().into_owned()];
    let out = crate::kernel::api::process::run_to_end(&crate::kernel::api::process::Run {
        program: Path::new("ar"),
        args: &args,
        env: &[],
        cwd: Some(&tmp),
        timeout: std::time::Duration::from_secs(120),
        stdin: None,
        owner: "guest-image",
    })
    .map_err(|e| format!("跑不了 ar（需要 binutils）：{}", e))?;
    if !out.ok() {
        return Err(format!("ar 解 .deb 失败：{}", out.stderr_text().trim()));
    }
    let data = fs::read_dir(&tmp)
        .map_err(|e| format!("读 {} 失败：{}", tmp.display(), e))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with("data.tar"))
                .unwrap_or(false)
        })
        .ok_or_else(|| ".deb 里没有 data.tar.*".to_string())?;
    let r = crate::kernel::detail::unpack::extract(&data, dest);
    let _ = fs::remove_dir_all(&tmp);
    r
}

/// 目的：基础根里**能拿来起 9p 根**的已装内核 ABI——排除 `-rt-`（实时内核，不是我们要的）与 `-cloud-`（没编 9p）。
/// 约束：`boot/vmlinuz-*` 只是候选；还要它的模块树里真有 9pnet_virtio，才算数。
pub(crate) fn usable_guest_abi(base: &Path) -> Option<String> {
    let boot = base.join("boot");
    let mut abis: Vec<String> = fs::read_dir(&boot)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.strip_prefix("vmlinuz-").map(|s| s.to_string())
        })
        .collect();
    abis.sort();
    abis.into_iter()
        .find(|abi| !abi.contains("-rt-") && !abi.contains("-cloud-") && abi_has_9p(base, abi))
}

/// 目的：装入 Debian 通用内核（带 9p 的那些模块），返回内核 ABI。
/// 约束：cloud 镜像自带的 cloud 内核把 `CONFIG_NET_9P` 关了（`# CONFIG_NET_9P is not set`）——它**起不了 9p 根**，
///   所以只有"已装的 ABI 确实带 9pnet_virtio 模块"才算数，否则换与 rootfs 同 Debian 大版本的通用内核（deb 自带模块）。
pub(crate) fn ensure_guest_kernel(
    cache: &Path,
    base: &Path,
    fetch: &dyn Fetcher,
    on_line: &mut dyn FnMut(&str),
) -> Result<String, String> {
    if let Some(abi) = usable_guest_abi(base) {
        return Ok(abi);
    }
    let url =
        link("guest.debian.linux").ok_or_else(|| "links.yaml 缺 guest.debian.linux".to_string())?;
    let listing = fetch.text(&url)?;
    let major = debian_major(base);
    let name = pick_kernel_deb(&listing, major.as_deref())
        .ok_or_else(|| "内核源里没找到 amd64 通用内核包".to_string())?;
    let deb = cache.join(&name);
    if !deb.is_file() {
        fetch.download(&format!("{}{}", url, name), &deb, None, on_line)?;
    }
    on_line(&format!("装入通用内核（带 9p 模块）：{}", name));
    extract_deb(&deb, base, cache)?;
    let abi = abi_of_deb(&name).ok_or_else(|| format!("认不出内核包的 ABI：{}", name))?;
    // 换内核要连两个稳定软链一起换（否则 vmlinuz 还指着没有 9p 的 cloud 内核）。
    link_guest_kernel(base, &abi)?;
    Ok(abi)
}

/// 目的：这个 ABI 在基础根里有没有 9p 客户端模块（cloud 内核没有——它是模块，且 cloud 内核压根没编）。
pub(crate) fn abi_has_9p(base: &Path, abi: &str) -> bool {
    let dir = base
        .join("lib")
        .join("modules")
        .join(abi)
        .join("kernel")
        .join("net")
        .join("9p");
    fs::read_dir(dir)
        .map(|it| {
            it.filter_map(|e| e.ok()).any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("9pnet_virtio.ko")
            })
        })
        .unwrap_or(false)
}

/// 目的：基础根是 Debian 第几版（`/etc/debian_version` 的主版本号）；读不到给 None（那就别挑版本）。
pub(crate) fn debian_major(base: &Path) -> Option<String> {
    let text = fs::read_to_string(base.join("etc").join("debian_version")).ok()?;
    let digits: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

/// 目的：从内核包文件名取 ABI（`linux-image-<abi>-unsigned_<版本>_<arch>.deb`）。
pub(crate) fn abi_of_deb(name: &str) -> Option<String> {
    let rest = name.strip_prefix("linux-image-")?;
    let rest = rest.split('_').next()?;
    rest.strip_suffix("-unsigned").map(|s| s.to_string())
}
/// 目的：从内核源清单里挑一个**普通**通用内核包名——`-rt-`（实时）与 `-cloud-`（没编 9p）都不能要。
/// 参数：major = rootfs 的 Debian 大版本号（有就优先同代内核，避免拿 deb14 的内核配 deb13 的 rootfs）。
pub(crate) fn pick_kernel_deb(listing: &str, major: Option<&str>) -> Option<String> {
    let pick =
        |must: &str| pick_deb(listing, "linux-image-", must).filter(|n| n.ends_with("_amd64.deb"));
    let exact = major.map(|m| format!("+deb{}-amd64-unsigned_", m));
    exact.as_deref().and_then(pick).or_else(|| {
        pick("-amd64-unsigned_").filter(|n| !n.contains("-rt-") && !n.contains("-cloud-"))
    })
}
/// 目的：候选 qemu-guest-agent 包名（版本新→旧），**与 rootfs 同代的排在前面**。
/// 参数：major = rootfs 的 Debian 大版本号（`debian_major`）；None = 没有偏好，按最新排。
/// 约束：Debian 的 `pool/main/q/qemu/` 跨 suite 共用一个目录，只看"数字最新"会拿到 sid 的 RC——
///   它依赖的 liburing 符号版本比 stable 镜像里那份新，`qemu-ga` 每次启动就被 ld.so 判死
///   （`version 'LIBURING_2.10' not found`），guest 里 agent 单元烧光 systemd 的重启预算后永不再起。
///   同代优先只是少走弯路，**最终判据是 `qga_runs` 的自证**。
///   组内序按 `version_key` 的数字感知比较，不复刻 dpkg 的 `+b1` 那类尾部修订规则——同代的两份
///   都能过自证，先后不影响正确性，只影响第一次命中哪个。
pub(crate) fn qga_candidates(listing: &str, major: Option<&str>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for tok in listing.split(|c: char| {
        !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '_' | '.' | '~' | ':'))
    }) {
        if tok.starts_with("qemu-guest-agent_")
            && tok.ends_with("_amd64.deb")
            && !all.iter().any(|n| n == tok)
        {
            all.push(tok.to_string());
        }
    }
    let same_generation = |n: &str| match major {
        Some(m) => n.contains(&format!("+deb{m}")),
        None => false,
    };
    let (mut preferred, mut rest): (Vec<String>, Vec<String>) =
        all.into_iter().partition(|n| same_generation(n));
    // 两组内部都按版本号新→旧（`version_key` 把数字段零填充成可比较的键）。
    let desc = |v: &mut Vec<String>| {
        v.sort_by_key(|n| std::cmp::Reverse(version_key(n)));
    };
    desc(&mut preferred);
    desc(&mut rest);
    preferred.extend(rest);
    preferred
}

/// 目的：自证——这个 `qemu-ga` 能不能**在基础根里**跑起来（chroot 里问一次 `--version`）。
/// 参数：staged = 要看的那份二进制（候选解到暂存目录的那份，或基础根里已装的那份）；
///   副本一律落在基础根的临时名下，判完就删，试错不留下第二份真相。
/// 约束：走 `unshare -r` + `chroot`，与生成 initrd 同一条非特权通道；动态链接发生在解析参数之前，
///   所以缺库与符号版本不够都会非零退出——正是这条要挡的东西；探针用临时名，试错不留残留。
fn qga_runs(base: &Path, staged: &Path) -> Result<(), String> {
    const PROBE: &str = ".solomni-qga-probe";
    let probe = base.join("usr").join("sbin").join(PROBE);
    fs::copy(staged, &probe).map_err(|e| format!("放探针副本失败：{}", e))?;
    ensure_executable(&probe);
    let done = run_tool(
        "unshare",
        vec![
            "-r".to_string(),
            "chroot".to_string(),
            base.to_string_lossy().into_owned(),
            format!("/usr/sbin/{PROBE}"),
            "--version".to_string(),
        ],
        None,
        std::time::Duration::from_secs(60),
    );
    let _ = fs::remove_file(&probe);
    let done = done.map_err(|e| format!("跑不了 unshare + chroot（需要 util-linux）：{}", e))?;
    if done.ok() {
        return Ok(());
    }
    let why = done.stderr_text().trim().to_string();
    if !why.is_empty() {
        return Err(why);
    }
    Err(if done.timed_out {
        "问 --version 超时（60 秒）".to_string()
    } else {
        format!("退出码 {:?}", done.code)
    })
}

/// 目的：装入 qemu-guest-agent 并让它随 virtio-serial 端口出现而启动。
/// 约束：装哪一份由 `qga_candidates` 排序 + `qga_runs` 自证决定，**不把跑不起来的 agent 交给用户**；
///   基础根里已有一份但自证不过（例如上一次装到了跨代的包）也重走这条链换掉它。
pub(crate) fn ensure_guest_qga(
    cache: &Path,
    base: &Path,
    fetch: &dyn Fetcher,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let installed = base.join("usr").join("sbin").join("qemu-ga");
    // 可执行位：解归档没还原权限位的安装靠它自愈——agent 起不来就是这里的锅。
    ensure_executable(&installed);
    if installed.is_file() && qga_runs(base, &installed).is_ok() {
        return Ok(());
    }
    let url =
        link("guest.debian.pool").ok_or_else(|| "links.yaml 缺 guest.debian.pool".to_string())?;
    let listing = fetch.text(&url)?;
    let candidates = qga_candidates(&listing, debian_major(base).as_deref());
    if candidates.is_empty() {
        return Err("qemu 源里没找到 guest agent 包".to_string());
    }
    // 自证最多试这么多个候选：再往下就是拿网络与磁盘换一个"总能碰上一个能跑的"，
    // 碰不到就该把原因摊开给人看（全部候选的失败原文），而不是一直试下去。
    const MAX_TRIED: usize = 3;
    let stage = cache.join("qga-stage");
    let mut tried: Vec<String> = Vec::new();
    let mut chosen = false;
    for name in candidates.iter().take(MAX_TRIED) {
        let deb = cache.join(name);
        if !deb.is_file() {
            fetch.download(&format!("{}{}", url, name), &deb, None, on_line)?;
        }
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(&stage).map_err(|e| format!("建 {} 失败：{}", stage.display(), e))?;
        extract_deb(&deb, &stage, cache)?;
        let staged = stage.join("usr").join("sbin").join("qemu-ga");
        if !staged.is_file() {
            tried.push(format!("{}（包里没有 usr/sbin/qemu-ga）", name));
            continue;
        }
        match qga_runs(base, &staged) {
            Ok(()) => {
                on_line(&format!(
                    "装入 qemu-guest-agent：{}（在基础根里自证通过）",
                    name
                ));
                extract_deb(&deb, base, cache)?;
                let _ = fs::remove_dir_all(&stage);
                chosen = true;
                break;
            }
            Err(e) => {
                tried.push(format!("{}：{}", name, e));
                on_line(&format!(
                    "qemu-guest-agent {} 在基础根里起不来，换下一个候选：{}",
                    name, e
                ));
            }
        }
    }
    let _ = fs::remove_dir_all(&stage);
    if !chosen {
        return Err(format!(
            "{} 个候选 qemu-guest-agent 都没在基础根里自证通过（试到 {} 个）：{}",
            candidates.len(),
            MAX_TRIED,
            tried.join("；")
        ));
    }
    let wants = base
        .join("etc")
        .join("systemd")
        .join("system")
        .join("multi-user.target.wants");
    fs::create_dir_all(&wants).map_err(|e| format!("建 {} 失败：{}", wants.display(), e))?;
    let unit = wants.join("qemu-guest-agent.service");
    // 按**链接本身**在不在判断：它的目标是绝对路径，`exists()` 会在宿主上找，永远找不到。
    if unit.symlink_metadata().is_err() {
        symlink("/usr/lib/systemd/system/qemu-guest-agent.service", &unit)
            .map_err(|e| format!("建 qemu-guest-agent.service 软链失败：{}", e))?;
    }
    Ok(())
}

/// 目的：vmlinuz / initrd.img 这两个稳定软链指向当前 ABI（指错了就换指——换内核时会用到）。
pub(crate) fn link_guest_kernel(base: &Path, abi: &str) -> Result<(), String> {
    for (link_name, target) in [
        ("vmlinuz", format!("boot/vmlinuz-{}", abi)),
        ("initrd.img", format!("boot/initrd.img-{}", abi)),
    ] {
        let p = base.join(link_name);
        if let Ok(cur) = fs::read_link(&p)
            && cur == Path::new(&target)
        {
            continue;
        }
        // 名字被占着就先清掉（软链 / 普通文件都算）；再无条件建——不看 `exists()`（它跟着目标走，会骗人）。
        if p.symlink_metadata().is_ok() {
            fs::remove_file(&p).map_err(|e| format!("换 {} 软链失败：{}", link_name, e))?;
        }
        symlink(&target, &p).map_err(|e| format!("建 {} 软链失败：{}", link_name, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：目录页里按版本挑最新 .deb（数字感知，不受字典序影响）。
    #[test]
    fn picks_newest_deb_numerically() {
        let listing = r#"<a href="linux-image-6.9.0-amd64-unsigned_6.9.0-1_amd64.deb">x</a>
<a href="linux-image-6.12.111+deb13-amd64-unsigned_6.12.111-1_amd64.deb">y</a>"#;
        let got = pick_deb(listing, "linux-image-", "-amd64-unsigned_").expect("有候选");
        assert_eq!(
            got,
            "linux-image-6.12.111+deb13-amd64-unsigned_6.12.111-1_amd64.deb"
        );
    }

    /// 目的：guest agent 的候选顺序——与 rootfs 同代的那份排在最前，跨代的（sid 的 RC）退到最后。
    /// 约束：只看"数字最新"会拿到需要更新 liburing 符号版本的那份，agent 在镜像里根本起不来。
    #[test]
    fn qga_candidates_prefer_the_rootfs_generation() {
        let listing = r#"<a href="qemu-guest-agent_5.2+dfsg-11+deb11u3_amd64.deb">a</a>
<a href="qemu-guest-agent_7.2+dfsg-7+deb12u18+b3_amd64.deb">b</a>
<a href="qemu-guest-agent_10.0.13+ds-0+deb13u1_amd64.deb">c</a>
<a href="qemu-guest-agent_10.0.13+ds-0+deb13u1+b1_amd64.deb">d</a>
<a href="qemu-guest-agent_11.1.4+ds-1_amd64.deb">e</a>
<a href="qemu-guest-agent_11.2.0~rc2+ds-1_amd64.deb">f</a>
<a href="qemu-guest-agent_9.9.9+ds-0_amd64.deb">g</a>
<a href="qemu-guest-agent_10.0.13+ds-0+deb13u1+b1_arm64.deb">h</a>"#;
        let got = qga_candidates(listing, Some("13"));
        let same_generation: Vec<&String> = got.iter().take(2).collect();
        assert!(
            same_generation
                .iter()
                .all(|n| n.contains("+deb13u1") && n.starts_with("qemu-guest-agent_10.0.13")),
            "最前两位必须是同代（trixie）的那批：{:?}",
            same_generation
        );
        // 判据是"同代整体在前"，不是"跨代垫底"：同代都自证不过时才轮到跨代的最新那份。
        let last_same = got
            .iter()
            .rposition(|n| n.contains("+deb13"))
            .expect("同代的那份要在候选里");
        let first_other = got
            .iter()
            .position(|n| !n.contains("+deb13"))
            .expect("非同代的也要留在候选里兜底");
        assert!(
            last_same < first_other,
            "同代必须整体排在跨代前面（跨代的 sid RC 数字最新也不行）：{:?}",
            got
        );
        assert!(
            !got.iter().any(|n| n.ends_with("_arm64.deb")),
            "只要本机能用的 amd64 包"
        );
        assert_eq!(
            qga_candidates(listing, None).first().map(String::as_str),
            Some("qemu-guest-agent_11.2.0~rc2+ds-1_amd64.deb"),
            "读不出 rootfs 大版本时不猜代际，按最新排"
        );
        assert_eq!(
            qga_candidates(listing, Some("14"))
                .first()
                .map(String::as_str),
            Some("qemu-guest-agent_11.2.0~rc2+ds-1_amd64.deb"),
            "那一代还没进源时退回最新，让自证去判能不能用"
        );
    }

    /// 目的：内核包名要能取出 ABI，包的选择要排除 `-rt-` / `-cloud-`（它们起不了 / 不是我们要的 9p 根）。
    #[test]
    fn kernel_pick_avoids_rt_and_cloud_flavors() {
        let listing = r#"<a href="linux-image-6.12.111+deb13-amd64-unsigned_6.12.111-1_amd64.deb">a</a>
<a href="linux-image-6.12.111+deb13-rt-amd64-unsigned_6.12.111-1_amd64.deb">b</a>
<a href="linux-image-6.12.111+deb13-cloud-amd64-unsigned_6.12.111-1_amd64.deb">c</a>
<a href="linux-image-7.2.11+deb14-amd64-unsigned_7.2.11-1_amd64.deb">d</a>"#;
        assert_eq!(
            pick_kernel_deb(listing, Some("13")).as_deref(),
            Some("linux-image-6.12.111+deb13-amd64-unsigned_6.12.111-1_amd64.deb"),
            "同代内核里挑普通那个"
        );
        let only_bad = r#"<a href="linux-image-6.12.111+deb13-rt-amd64-unsigned_6.12.111-1_amd64.deb">b</a>
<a href="linux-image-6.12.111+deb13-cloud-amd64-unsigned_6.12.111-1_amd64.deb">c</a>"#;
        assert_eq!(pick_kernel_deb(only_bad, Some("13")), None);
        assert_eq!(
            pick_kernel_deb(only_bad, None),
            None,
            "兜底也要排除 rt / cloud"
        );
        assert_eq!(
            pick_kernel_deb(listing, None).as_deref(),
            Some("linux-image-7.2.11+deb14-amd64-unsigned_7.2.11-1_amd64.deb"),
            "没有版本偏好时挑最新的普通内核"
        );
        assert_eq!(
            abi_of_deb("linux-image-6.12.111+deb13-amd64-unsigned_6.12.111-1_amd64.deb").as_deref(),
            Some("6.12.111+deb13-amd64")
        );
        assert_eq!(abi_of_deb("nope.deb"), None);
    }
}
