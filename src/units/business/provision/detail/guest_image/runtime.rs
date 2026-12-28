//! 目的：构建期把默认运行能力、网络与 cloud-init 收口写进 guest 根。
//! 管：chroot 的 apt 装包、Node 固定版解包、gcc/g++ 包装、运行能力自证、systemd-networkd 配置、cloud-init 禁用与镜像清理。
//! 不管：内核 / qga / initrd / ext4 打包（deb.rs / initrd.rs / guest_image.rs）。
//! 联动：install_guest_rootfs 在打包前调用 bake_default_runtimes / configure_guest_network / disable_cloud_init。

use super::*;
use crate::units::business::provision::domain::{links, source_url};
use std::time::Duration;

/// 目的：guest-tools 工具层提供的运行能力——Python、Node、C/C++ 与 bash（cc / gcc 同名能力）。
/// 约束：这些能力不在基础镜像里烘入；由独立 guest-tools 构建读取本清单。
pub(crate) const DEFAULT_RUNTIMES: &[&str] = &["python", "node", "cc", "gcc", "bash", "typescript"];

/// 目的：基础镜像仍必须有的共享客户端包（cifs-utils）；默认运行工具链一律归 guest-tools。
pub(crate) const BASE_PACKAGES: &str = "cifs-utils";

/// 目的：统一产物实际装上的共享客户端。Linux 用 9p / virtiofs，Windows 用 cifs，一份画像把三者都列出来。
pub(crate) const DEFAULT_CLIENTS: &[&str] = &["9p", "virtiofs", "cifs"];

/// 目的：默认运行能力的 apt 包名——Python、C/C++ 工具链与 cifs 客户端都在构建期装齐。
pub(crate) const RUNTIME_PACKAGES: &str = "python3 gcc g++ make libc6-dev xz-utils curl ca-certificates cifs-utils bash gdb pkg-config cmake ninja-build autoconf automake patch zip unzip git python3-pip python3-venv python3-dev";

/// 目的：guest 的 Node 用固定版本官方二进制安装。
/// 约束：版本 / URL / sha256 的唯一真相在 links.yaml；升级时同 diff 改那两行与这里的版本常量。
pub(crate) const NODE_TOP: &str = "node-v26.15.1-linux-x64";
pub(crate) const NODE_ROOT: &str = "/opt/solomni/toolchains/node/26.15.1";
pub(crate) const NODE_KEY: &str = "toolchain.node.26.15.1.linux-x86_64";
pub(crate) const NODE_SHA_KEY: &str = "toolchain.node.26.15.1.linux-x86_64.sha256";
/// 目的：guest 的 Node 工具链还要用自带 npm 装的 TypeScript 版本；与 dependencies.yaml 的 toolchain.typescript 同口径（有测试比对）。
pub(crate) const TYPESCRIPT_VERSION: &str = "7.1.2";

/// 目的：在基础根里跑一段 chroot 脚本（非特权用户命名空间 + 新 PID 命名空间挂 proc）——apt / Node / 自证共用这一条通道。
/// 参数：name = 基础根 /tmp 下的脚本名；body = 脚本全文；timeout = 子进程预算。
/// 返回：子进程原始回执；起不了 unshare 或脚本无法落盘如实报错。
pub(crate) fn run_in_guest_root(
    base: &Path,
    name: &str,
    body: &str,
    timeout: Duration,
) -> Result<crate::kernel::api::process::Done, String> {
    let script = base.join("tmp").join(name);
    fs::create_dir_all(script.parent().expect("有父目录")).map_err(|e| e.to_string())?;
    fs::write(&script, body).map_err(|e| format!("写 {name} 失败：{e}"))?;
    let proc_dir = base.join("proc");
    fs::create_dir_all(&proc_dir).map_err(|e| format!("建 {} 失败：{e}", proc_dir.display()))?;
    let out = run_tool("unshare", guest_root_args(base, name), None, timeout);
    let _ = fs::remove_file(&script);
    let out = out.map_err(|e| format!("起不了 unshare（需要 util-linux）：{e}"))?;
    Ok(out)
}

/// 目的：给 chroot 造带可用 /proc 的 unshare 参数——原生 Go 写的 tsc 启动时要读 /proc/self/exe。
/// 约束：/proc 只能在调用者拥有的 PID 命名空间里挂，所以同时 -p --fork；路径逐项传参，不拼 shell。
fn guest_root_args(base: &Path, name: &str) -> Vec<String> {
    vec![
        "-r".to_string(),
        "-m".to_string(),
        "-p".to_string(),
        "--fork".to_string(),
        format!("--mount-proc={}", base.join("proc").display()),
        "chroot".to_string(),
        base.display().to_string(),
        "/bin/bash".to_string(),
        format!("/tmp/{name}"),
    ]
}

/// 目的：把 `run_in_guest_root` 的失败折成一句带退出码与输出尾的话。
fn chroot_failure(what: &str, out: &crate::kernel::api::process::Done) -> String {
    let tail = output_tail(&out.stderr, &out.stdout);
    let status = match out.code {
        Some(code) => format!("退出码 {code}"),
        None => "被信号终止".to_string(),
    };
    if tail.is_empty() {
        format!("{what} 失败（{status}，无输出）")
    } else {
        format!("{what} 失败（{status}）：{tail}")
    }
}

/// 目的：在 chroot 根里安装一组 apt 包并清缓存——基础镜像与 guest-tools 施工共用这一条通道。
fn install_apt_packages(
    base: &Path,
    packages: &str,
    what: &str,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    // 临时用宿主的 resolv.conf；装完由 configure_guest_network 换成 slirp 的固定 DNS。
    if let Ok(host) = fs::read("/etc/resolv.conf") {
        let resolv = base.join("etc").join("resolv.conf");
        let _ = fs::remove_file(&resolv);
        fs::write(&resolv, host).map_err(|e| format!("写 resolv.conf 失败：{e}"))?;
    }
    on_line(&format!("在 chroot 里装 {what}…"));
    let script = format!(
        "#!/bin/bash\nset -euo pipefail\nexport PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nexport DEBIAN_FRONTEND=noninteractive\nmkdir -p /etc/apt/apt.conf.d\nprintf '%s\\n' 'Acquire::CompressionTypes::Order {{ \"xz\"; \"gz\"; }};' > /etc/apt/apt.conf.d/99solomni-compressed\nsed -i 's/^Types: deb deb-src/Types: deb/' /etc/apt/sources.list.d/debian.sources 2>/dev/null || true\nrm -rf /var/lib/apt/lists /var/cache/apt/archives\nmkdir -p /var/lib/apt/lists\napt-get -o APT::Sandbox::User=root update -o Acquire::Languages=none\napt-get -o APT::Sandbox::User=root install -y --no-install-recommends {packages}\napt-get clean\nrm -rf /var/lib/apt/lists/* /var/cache/apt/archives/*\n",
    );
    let out = run_in_guest_root(base, "solomni-apt.sh", &script, Duration::from_secs(1800))?;
    if !out.ok() {
        return Err(chroot_failure(&format!("chroot apt 安装 {what}"), &out));
    }
    Ok(())
}

/// 目的：基础镜像只装共享客户端依赖；Python / C-C++ / Node 等运行工具链不在基础层。
pub(crate) fn install_base_packages(
    base: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    install_apt_packages(base, BASE_PACKAGES, "基础共享客户端（cifs-utils）", on_line)
}

/// 目的：guest-tools 层的 Python / C/C++ 等工具链由本函数 chroot apt 安装（不写基础镜像）。
pub(crate) fn install_runtime_packages(
    base: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    install_apt_packages(
        base,
        RUNTIME_PACKAGES,
        "guest-tools 运行工具链（python3 / C-C++ / 开发工具）",
        on_line,
    )
}

/// 目的：guest 内安装固定版本 Node 的 shell 片段（版本 / URL / sha256 只从 links.yaml 来）。
/// 错误：links.yaml 缺 URL 或 sha256 时如实拒绝（不静默换版本 / 不跳过校验）。
pub(crate) fn node_install_script() -> Result<String, String> {
    let all = links()?;
    let url = source_url(NODE_KEY, &all)?;
    let sha = all
        .get(NODE_SHA_KEY)
        .ok_or_else(|| format!("links.yaml 缺 {NODE_SHA_KEY}"))?;
    Ok(format!(
        "set -e; \
         rm -rf {root}; mkdir -p {root} /usr/local/bin; \
         curl -fsSL --retry 3 --retry-all-errors -o /tmp/solomni-node.tar.xz '{url}'; \
         echo '{sha}  /tmp/solomni-node.tar.xz' | sha256sum -c -; \
         tar --no-same-owner -xJf /tmp/solomni-node.tar.xz -C {root}; \
         ln -sfn {root}/{top}/bin/node /usr/local/bin/node; \
         ln -sfn {root}/{top}/bin/npm /usr/local/bin/npm; \
         ln -sfn {root}/{top}/bin/npx /usr/local/bin/npx; \
         npm install --global --prefix {root}/{top} --ignore-scripts --no-audit --no-fund --cache /tmp/solomni-npm-cache typescript@{ts}; \
         ln -sfn {root}/{top}/bin/tsc /usr/local/bin/tsc; \
         rm -rf /tmp/solomni-npm-cache; \
         rm -f /tmp/solomni-node.tar.xz; sync",
        root = NODE_ROOT,
        top = NODE_TOP,
        url = url,
        sha = sha,
        ts = TYPESCRIPT_VERSION
    ))
}

/// 目的：把 Node 装进构建根，并写好 gcc/g++/cc/c++ 的固定 PATH 包装。
/// 约束：包装固定 /usr/bin 的 libexec 绝对路径，避免 QGA 环境按相对路径找 cc1plus 失败。
pub(crate) fn install_node_and_wrappers(
    base: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    on_line("在 chroot 里装 Node（固定版本官方二进制）…");
    let node = node_install_script()?;
    let out = run_in_guest_root(base, "solomni-node.sh", &node, Duration::from_secs(900))?;
    if !out.ok() {
        return Err(chroot_failure("chroot 安装 Node", &out));
    }
    let wrappers = "#!/bin/bash\nset -euo pipefail\nexport PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nmkdir -p /usr/local/bin\nprintf '#!/bin/sh\\nexec /usr/bin/gcc -B/usr/bin \"$@\"\\n' > /usr/local/bin/gcc\nprintf '#!/bin/sh\\nexec /usr/bin/g++ -B/usr/bin \"$@\"\\n' > /usr/local/bin/g++\nprintf '#!/bin/sh\\nexec /usr/bin/gcc -B/usr/bin \"$@\"\\n' > /usr/local/bin/cc\nprintf '#!/bin/sh\\nexec /usr/bin/g++ -B/usr/bin \"$@\"\\n' > /usr/local/bin/c++\nchmod 0755 /usr/local/bin/gcc /usr/local/bin/g++ /usr/local/bin/cc /usr/local/bin/c++\nsync\n";
    let out = run_in_guest_root(
        base,
        "solomni-gcc-wrapper.sh",
        wrappers,
        Duration::from_secs(120),
    )?;
    if !out.ok() {
        return Err(chroot_failure("写 gcc/g++ 包装", &out));
    }
    Ok(())
}

/// 目的：构建期逐项自证默认工具链（Python / Node / bash / TypeScript / C 与 C++ / make / 常用开发工具）。
pub(crate) fn prove_default_runtimes(base: &Path) -> Result<(), String> {
    let script = r#"#!/bin/bash
set -euo pipefail
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
python3 -V
node --version
command -v bash
bash --version | head -1
bash -c 'set -o pipefail; [[ "bash" == "bash" ]] && echo bash-ok'
command -v tsc
tsc --version | grep -F 'Version {ts}'
printf 'const n: number = 1;\n' > /tmp/solomni.ts
tsc --noEmit /tmp/solomni.ts
rm -f /tmp/solomni.ts
for tool in gdb cmake ninja pkg-config autoconf automake patch zip unzip git; do
  command -v "$tool" >/dev/null || { echo "missing: $tool" >&2; exit 1; }
done
python3 -m pip --version
python3 -m venv --help >/dev/null
command -v gcc
command -v g++
gcc --version | head -1
g++ --version | head -1
g++ -print-prog-name=cc1plus
printf '#include <iostream>\nint main(){return 0;}\n' > /tmp/solomni-cc.cpp
g++ -std=c++17 /tmp/solomni-cc.cpp -o /tmp/solomni-cc
/tmp/solomni-cc
rm -f /tmp/solomni-cc.cpp /tmp/solomni-cc
printf '#include <stdio.h>\nint main(void){return 0;}\n' > /tmp/solomni-c.c
gcc -std=c11 /tmp/solomni-c.c -o /tmp/solomni-c
/tmp/solomni-c
rm -f /tmp/solomni-c.c /tmp/solomni-c
mkdir -p /tmp/solomni-make
printf 'all:\n\t@echo make-ok > /tmp/solomni-make/out\n' > /tmp/solomni-make/Makefile
make -C /tmp/solomni-make
grep -q '^make-ok$' /tmp/solomni-make/out
rm -rf /tmp/solomni-make
"#
    .replace("{ts}", TYPESCRIPT_VERSION);
    let out = run_in_guest_root(base, "solomni-prove.sh", &script, Duration::from_secs(300))?;
    if !out.ok() {
        return Err(chroot_failure("chroot 运行能力自证", &out));
    }
    Ok(())
}

/// 目的：把默认运行能力一次装齐并自证——apt 包、Node、包装、自证四段。
pub(crate) fn bake_default_runtimes(
    base: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    install_runtime_packages(base, on_line)?;
    install_node_and_wrappers(base, on_line)?;
    on_line("自证 python / node / C++…");
    prove_default_runtimes(base)?;
    Ok(())
}

/// 目的：把网络配置烘进镜像——cloud-init 禁用后没人写网卡配置，QEMU slirp 下 systemd-networkd 的 DHCP 是统一两平台的解。
/// 约束：同时把 resolv.conf 指到 slirp 的 DNS（10.0.2.3）；启用失败即硬失败。
pub(crate) fn configure_guest_network(base: &Path) -> Result<(), String> {
    let dir = base.join("etc").join("systemd").join("network");
    fs::create_dir_all(&dir).map_err(|e| format!("建 {} 失败：{e}", dir.display()))?;
    fs::write(
        dir.join("10-solomni.network"),
        "[Match]\nName=en* eth*\n\n[Network]\nDHCP=yes\n",
    )
    .map_err(|e| format!("写 10-solomni.network 失败：{e}"))?;
    let script = "#!/bin/bash\nset -euo pipefail\nexport PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nsystemctl enable systemd-networkd.service systemd-resolved.service\n";
    let out = run_in_guest_root(
        base,
        "solomni-network-enable.sh",
        script,
        Duration::from_secs(120),
    )?;
    if !out.ok() {
        return Err(chroot_failure(
            "启用 systemd-networkd / systemd-resolved",
            &out,
        ));
    }
    let resolv = base.join("etc").join("resolv.conf");
    let _ = fs::remove_file(&resolv);
    fs::write(&resolv, "nameserver 10.0.2.3\n").map_err(|e| format!("写 resolv.conf 失败：{e}"))?;
    Ok(())
}

/// 目的：关掉 cloud-init 并做成可复制的 golden image——官方开关文件 + 清理实例状态 / 日志 / machine-id。
/// 约束：cloud-init 在场时先跑官方 `cloud-init clean --logs --machine-id`；不在场（别的发行版输入）就跳过清理。
pub(crate) fn disable_cloud_init(base: &Path, on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
    let cli = base.join("usr").join("bin").join("cloud-init");
    if cli.is_file() {
        on_line("清理 cloud-init 实例状态（cloud-init clean --logs --machine-id）…");
        let script = "#!/bin/bash\nset -euo pipefail\nexport PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\ncloud-init clean --logs --machine-id\n";
        let out = run_in_guest_root(
            base,
            "solomni-cloud-init-clean.sh",
            script,
            Duration::from_secs(300),
        )?;
        if !out.ok() {
            return Err(chroot_failure("cloud-init clean", &out));
        }
    }
    let cloud = base.join("etc").join("cloud");
    kfs::ensure_dir(&cloud)
        .map_err(|fault| format!("建 {} 失败：{}", cloud.display(), fault.message))?;
    fs::write(cloud.join("cloud-init.disabled"), b"")
        .map_err(|e| format!("写 cloud-init.disabled 失败：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：guest 镜像的 TypeScript 版本与 `dependencies.yaml` 的 Node 工具链条目同口径——两处事实由测试钉住，改一边不改另一边即失败。
    #[test]
    fn typescript_version_matches_toolchain_manifest() {
        let mut nodes = 0;
        for dep in
            crate::units::business::provision::domain::deps().expect("dependencies.yaml 可解析")
        {
            let Some(tc) = dep.toolchain.as_ref() else {
                continue;
            };
            if tc.tool == "node" {
                nodes += 1;
                assert_eq!(
                    tc.typescript.as_deref(),
                    Some(TYPESCRIPT_VERSION),
                    "Node 工具链条目 {} 的 typescript 必须与 guest 镜像常量一致",
                    dep.id
                );
            } else if let Some(ts) = tc.typescript.as_deref() {
                assert_eq!(
                    ts, TYPESCRIPT_VERSION,
                    "工具链条目 {} 的 typescript 必须与 guest 镜像常量一致",
                    dep.id
                );
            }
        }
        assert!(nodes >= 4, "dependencies.yaml 应包含各平台 Node 工具链条目");
    }

    /// 目的：chroot 自证必须带可用的 /proc——原生 tsc 的 os.Executable 要读 /proc/self/exe，缺它会 panic。
    #[test]
    fn guest_root_args_mount_proc_in_a_pid_namespace() {
        let args = guest_root_args(Path::new("/guest-root"), "solomni-prove.sh");
        assert!(
            args.iter().any(|a| a == "-p"),
            "要新 PID 命名空间：{args:?}"
        );
        assert!(args.iter().any(|a| a == "--fork"), "要 --fork：{args:?}");
        let want = format!(
            "--mount-proc={}",
            Path::new("/guest-root").join("proc").display()
        );
        assert!(
            args.iter().any(|a| a == &want),
            "要在 chroot 根自己的 /proc 挂 procfs：{args:?}"
        );
        assert!(
            !args.iter().any(|a| a.contains("mount --bind")),
            "不再用挂不上的 bind 写法"
        );
    }

    /// 目的：guest-tools 的运行能力只声明自证过的那几项（别把别的能力说成已装）。
    #[test]
    fn guest_tools_runtimes_are_only_the_proven_ones() {
        assert_eq!(
            DEFAULT_RUNTIMES,
            &["python", "node", "cc", "gcc", "bash", "typescript"]
        );
        assert_eq!(DEFAULT_CLIENTS, &["9p", "virtiofs", "cifs"]);
    }

    /// 目的：apt 包表里 python / C++ / cifs 客户端齐全，不依赖运行期再联网装。
    #[test]
    fn runtime_packages_cover_default_runtime_and_cifs() {
        for want in [
            "python3",
            "gcc",
            "g++",
            "make",
            "libc6-dev",
            "cifs-utils",
            "bash",
            "gdb",
            "pkg-config",
            "cmake",
            "ninja-build",
            "autoconf",
            "automake",
            "patch",
            "zip",
            "unzip",
            "git",
            "python3-pip",
            "python3-venv",
            "python3-dev",
        ] {
            assert!(
                RUNTIME_PACKAGES.split_whitespace().any(|p| p == want),
                "{want}"
            );
        }
    }

    /// 目的：基础镜像只留共享客户端包；运行工具链必须留在 guest-tools，不能回烘进基础。
    #[test]
    fn base_packages_do_not_include_toolchains() {
        assert!(BASE_PACKAGES.split_whitespace().any(|p| p == "cifs-utils"));
        for banned in ["python3", "gcc", "g++", "node", "typescript"] {
            assert!(
                !BASE_PACKAGES.split_whitespace().any(|p| p == banned),
                "{banned}"
            );
        }
    }
}
