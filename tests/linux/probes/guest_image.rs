//! 目的：Linux 虚拟根产物（`rootfs.ext4`）的真机验收——4 KiB 块与"打包会丢"的特权位 / 属主。
//! 管：经产品入口还原虚拟根后，读镜像超级块与 debugfs 属性做判据。
//! 不管：镜像怎么构造（provision 的实现分区）、guest 起不起来（e2e 的 `vm` 旅程）。
//! 联动：tests/linux/probes.rs 挂载；缺口 test.real-machine-behavior（tests/gaps.yaml）；docs/vm/README.md 的虚拟根构造。

use crate::probe::bin;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 目的：本探针钉的每条"打包会丢的属性"——镜像内路径 + debugfs 的完整 mode + uid / gid。
/// 约束：mode 含**文件类型位**（`ls -l -p` 打的是 `104755` 这种全值，不是 `4755`）；
///   三类特殊位都要有覆盖（setuid / setgid / sticky），否则这条用例退化成永真；
///   `rdump` 以普通用户身份剥特权位、也改不动属主，`mke2fs -d` 也拿不到它们——只有回填对了这些值才成立。
///   gid 取自 Debian 13 genericcloud 的画像（`ssh-agent` 属 `ssh` 组 = 103，`shadow` 组 = 42，`mail` 组 = 8）；
///   这份画像里 `/var/spool/mail` 是指向 `../mail` 的软链，带 setgid 的目录是 `/var/mail`，所以钉后者。
const PRESERVED: &[(&str, u32, u32, u32)] = &[
    ("/usr/bin/sudo", 0o104755, 0, 0),
    ("/usr/bin/ssh-agent", 0o102755, 0, 103),
    ("/etc/shadow", 0o100640, 0, 42),
    ("/tmp", 0o041777, 0, 0),
    ("/var/mail", 0o042775, 0, 8),
];

/// 目的：构造链要用的宿主工具（与清单条目 `vm.guest.linux` 的 note 同一份）。
const HOST_TOOLS: &[&str] = &[
    "sfdisk", "dd", "debugfs", "ar", "tar", "unshare", "mke2fs", "chroot",
];

/// 目的：验 Linux 虚拟根产物：ext4 块大小是 4 KiB，`PRESERVED` 那几条特权位 / 属主如实回填。
/// 约束：先经产品入口还原虚拟根再验——判的是**当前配方**刚造出来的镜像，不是盘上可能过期的残留；
///   因此这条探针要几十分钟且必须联网，只作收口用的真机档（`SOLOMNI_VM_LIVE=1`），不进 CI。
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "非 Linux 宿主：Windows 落的是 rootfs.qcow2，看不到 ext4 镜像"
)]
#[test]
fn guest_root_image_is_4k_blocked_and_keeps_privileged_attrs() {
    let name = "guest_root_image_is_4k_blocked_and_keeps_privileged_attrs";
    if std::env::var("SOLOMNI_VM_LIVE").as_deref() != Ok("1") {
        eprintln!(
            "[探针] 未开启虚拟机档真机验收：{name} 会还原并重建虚拟根（几十分钟、要联网），已跳过；要真跑设 SOLOMNI_VM_LIVE=1"
        );
        return;
    }
    let missing = missing_host_tools();
    if !missing.is_empty() {
        eprintln!(
            "[探针] 本机缺构造工具（{}）：{name} 已跳过；装 e2fsprogs / binutils / util-linux 后重跑",
            missing.join("、")
        );
        return;
    }
    let root = product_root();
    if !Path::new("/dev/kvm").exists() {
        eprintln!(
            "[探针] 本机没有硬件加速（/dev/kvm 不在场，清单的运行期编排要真起一次 guest）：{name} 已跳过"
        );
        return;
    }
    let Some((guest, install)) = ext4_guest_dep(&root) else {
        eprintln!("[探针] 本机清单没有产出 rootfs.ext4 的虚拟根条目：{name} 已跳过");
        return;
    };

    // 两条都走产品自己的入口（补齐 + 还原），探针不复制清单知识：条目名与落点都从 `--provision --json` 读。
    ensure_deps(&root);
    reset_guest(&root, &guest);

    let image = root.join(&install).join("rootfs.ext4");
    assert!(
        image.is_file(),
        "还原之后 {} 不在场（构造链没落盘）",
        image.display()
    );
    let size = std::fs::metadata(&image).expect("看镜像大小").len();
    assert!(size >= 1 << 20, "镜像只有 {size} 字节，不像一份虚拟根");

    let (magic, block) = superblock(&image);
    assert_eq!(magic, 0xEF53, "ext4 超级块 magic 不对（这份镜像不是 ext4）");
    assert_eq!(
        block, 4096,
        "块大小必须是 4096：打包时不显式给 -b，mke2fs 会按体积选 1024 字节块，镜像缩成约四分之一而装不下"
    );

    let got = debugfs_attrs(&image, &parent_dirs());
    let mut classes = [0usize; 3];
    for (path, want_mode, want_uid, want_gid) in PRESERVED {
        let Some(&(mode, uid, gid)) = got.get(*path) else {
            panic!("{path} 不在镜像里（清单钉的判据对不上现实：Debian 画像变了就同次改 PRESERVED）")
        };
        assert_eq!(
            (mode, uid, gid),
            (*want_mode, *want_uid, *want_gid),
            "{path} 的属性没按源镜像回填：镜像里是 mode {mode:o} {uid}/{gid}"
        );
        if mode & 0o4000 != 0 {
            classes[0] += 1;
        }
        if mode & 0o2000 != 0 {
            classes[1] += 1;
        }
        if mode & 0o1000 != 0 {
            classes[2] += 1;
        }
    }
    let names = ["setuid", "setgid", "sticky"];
    for (kind, hit) in names.iter().zip(classes) {
        assert!(
            hit > 0,
            "{kind} 这一类没被 PRESERVED 覆盖（判据会退化成永真）"
        );
    }
    println!(
        "[虚拟根] {guest} 的镜像判据成立：块 4096，{} 条属性（{} {} 条 / {} {} 条 / {} {} 条）",
        PRESERVED.len(),
        names[0],
        classes[0],
        names[1],
        classes[1],
        names[2],
        classes[2]
    );
}

/// 目的：产品根（仓库根）——取 cargo 给的编译期事实，不靠工作目录约定。
fn product_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// 目的：宿主 PATH 上找不到的构造工具（空表 = 齐了）。
fn missing_host_tools() -> Vec<String> {
    let dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var("PATH").unwrap_or_default())
        .filter(|d| d.is_dir())
        .collect();
    HOST_TOOLS
        .iter()
        .filter(|t| !dirs.iter().any(|d| d.join(*t).is_file()))
        .map(|t| (*t).to_string())
        .collect()
}

/// 目的：`PRESERVED` 那几条的父目录（去重后一个目录一次 debugfs 会话）。
fn parent_dirs() -> Vec<String> {
    PRESERVED
        .iter()
        .map(|(p, _, _, _)| parent_of(p))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect()
}

/// 目的：镜像内路径的父目录（根下的条目归 `/`）。
fn parent_of(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((p, _)) if !p.is_empty() => p.to_string(),
        _ => "/".to_string(),
    }
}

/// 目的：本机清单里"产出 rootfs.ext4 的虚拟根条目"，回 (虚拟根名, 装到产品根下的哪一格)。
/// 约束：读产品自己的状态命令（清单已按宿主过滤过）；本机没有这条就返回 None，调用方如实 env-skip。
fn ext4_guest_dep(root: &Path) -> Option<(String, PathBuf)> {
    let out = Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(["--json", "--provision"])
        .output()
        .expect("跑产品的依赖状态命令");
    assert!(
        out.status.success(),
        "--provision 状态命令要能跑完：{}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("--provision --json 给的是 JSON");
    v["deps"].as_array()?.iter().find_map(|d| {
        if !d["probe"].as_str()?.ends_with("rootfs.ext4") {
            return None;
        }
        Some((
            d["guest"].as_str()?.to_string(),
            PathBuf::from(d["install"].as_str()?),
        ))
    })
}

/// 目的：按清单把缺的依赖补齐（QEMU / 共享 helper / 虚拟根镜像的下载与解包）。
fn ensure_deps(root: &Path) {
    run_solomni(root, &["--provision", "--ensure", "--yes"], "补齐依赖");
}

/// 目的：还原并重建虚拟根（缺口原文的 reset_guest）——断言的对象因此是当前配方刚造出来的那份。
fn reset_guest(root: &Path, guest: &str) {
    run_solomni(
        root,
        &["--provision", "--reset", guest, "--yes"],
        "还原虚拟根",
    );
}

/// 目的：跑一条会写盘的产品命令并如实判掉结果。
/// 约束：进度行留在 stderr（实时进测试日志，几十分钟的构造不是静默黑箱）；stdout 收下来当失败原文。
fn run_solomni(root: &Path, args: &[&str], what: &str) {
    let started = std::time::Instant::now();
    let mut child = Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|e| panic!("起不了{what}命令（{e}）"));
    let mut buf = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut buf);
    }
    let done = child
        .wait()
        .unwrap_or_else(|e| panic!("等{what}命令的进程失败（{e}）"));
    let secs = started.elapsed().as_secs();
    assert!(
        done.success(),
        "{what}失败（{secs} 秒，退出码 {:?}）：{}",
        done.code(),
        tail(&buf, 1200)
    );
    println!("[虚拟根] {what}完成（{secs} 秒）");
}

/// 目的：ext4 超级块的两条事实——magic（1024+0x38）与块大小（`1024 << s_log_block_size`，1024+0x18）。
fn superblock(image: &Path) -> (u16, u32) {
    let mut f = std::fs::File::open(image).unwrap_or_else(|e| panic!("打不开镜像（{e}）"));
    let mut raw = [0u8; 128];
    f.seek(SeekFrom::Start(1024))
        .expect("定位到主超级块（1024 偏移起算）");
    f.read_exact(&mut raw).expect("读超级块前 128 字节");
    let magic = u16::from_le_bytes([raw[0x38], raw[0x39]]);
    let log = u16::from_le_bytes([raw[0x18], raw[0x19]]);
    (magic, 1024u32 << log)
}

/// 目的：用 debugfs 读镜像里那几个目录的直接条目，回 镜像内路径 → (mode, uid, gid)。
/// 约束：`ls -l -p` 的行是 `/inode/mode/uid/gid/name/size/`，mode 是**含文件类型位**的八进制全值
///   （普通文件 `104755`、目录 `041777`；与产品同一份 debugfs 事实）；
///   只看给定目录不递归；mode / uid / gid 解析不出来就如实失败，不当成"没有这条"。
fn debugfs_attrs(image: &Path, dirs: &[String]) -> BTreeMap<String, (u32, u32, u32)> {
    let mut out = BTreeMap::new();
    for dir in dirs {
        let done = Command::new("debugfs")
            .args(["-R", &format!("ls -l -p \"{dir}\"")])
            .arg(image)
            .output()
            .unwrap_or_else(|e| panic!("跑不了 debugfs（要 e2fsprogs）：{e}"));
        assert!(
            done.status.success(),
            "debugfs 读 {dir} 失败：{}",
            String::from_utf8_lossy(&done.stderr).trim()
        );
        for line in String::from_utf8_lossy(&done.stdout).lines() {
            if !line.starts_with('/') {
                continue;
            }
            let parts: Vec<&str> = line.splitn(7, '/').collect();
            if parts.len() < 7 {
                continue;
            }
            let mode = u32::from_str_radix(parts[2], 8)
                .unwrap_or_else(|_| panic!("看不懂 debugfs 的 mode：{line}"));
            let uid = parts[3]
                .parse::<u32>()
                .unwrap_or_else(|_| panic!("看不懂 debugfs 的 uid：{line}"));
            let gid = parts[4]
                .parse::<u32>()
                .unwrap_or_else(|_| panic!("看不懂 debugfs 的 gid：{line}"));
            // splitn(7) 把行尾多余的 `/` 全留给第 7 段，名字段本身不带斜杠（与产品同一份解析）。
            let name = parts[5];
            if name == "." || name == ".." {
                continue;
            }
            out.insert(
                format!("{}/{name}", dir.trim_end_matches('/')),
                (mode, uid, gid),
            );
        }
    }
    out
}

/// 目的：长输出只留尾巴（失败原文进报告要放得下）。
fn tail(s: &str, keep: usize) -> String {
    let trimmed = s.trim_end();
    if trimmed.len() <= keep {
        return trimmed.to_string();
    }
    format!("…{}", &trimmed[trimmed.len() - keep..])
}
