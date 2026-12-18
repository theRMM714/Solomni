//! 目的：工作区根的策略——按档位判一条外部工作区根能不能用，并在会话重开时用同一套判定复检。
//! 管：网络路径与档位的匹配（本机档拒绝网络工作区）、根的形态（不能是文件系统根 / UNC 共享根）、虚拟机档要求
//!   UTF-8、与产品根的互包含（文本 + 落点身份），以及目录与可写性。
//! 不管：会话 meta 的读写（在 session）；锁（在 workspace 能力）；挂载计划（在 guest_job）。
//! 联动：`runtime` 建会话走 `resolve`、加载复检走 `recheck`（都经 `workspace::api`）；两者共用一个 `policy`，手改 meta
//!   也过不去；规范化、元数据与可写探测都走 `HostProbe`。

use crate::kernel::ports::HostProbe;
use crate::units::pure::exec_model::api::Side;
use std::path::{Path, PathBuf};

/// 目的：把产品根规范化成判定用的写法（规范化失败时退回原样）。
pub fn product_root(root: &Path, probe: &dyn HostProbe) -> PathBuf {
    crate::kernel::api::path::native(
        &probe
            .canonicalize(root)
            .unwrap_or_else(|_| root.to_path_buf()),
    )
}

/// 目的：不需要 IO 的那部分策略——绝对路径、档位与网络路径、根的形态、虚拟机档的编码。
/// 约束：本机档的网络路径在 canonicalize **之前**就拒绝——不为了报一条错去连一次共享。canonicalize 之后
///   再跑一遍：目录联接与映射盘的真身要到那时才露出来。
pub fn policy(path: &Path, side: Side) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("工作区必须是绝对路径：{}", path.display()));
    }
    if side == Side::Host && crate::kernel::api::locus::is_network_path(path) {
        return Err(host_network(path));
    }
    if crate::kernel::api::path::is_unc(path)
        && let Some((_, _, rest)) = crate::kernel::api::path::unc_parts(path)
        && rest.as_os_str().is_empty()
    {
        return Err(format!(
            "工作区不能是网络共享的根目录：{}（请绑到共享下的具体目录）",
            path.display()
        ));
    }
    if path.parent().is_none() {
        return Err("工作区不能是文件系统根目录".to_string());
    }
    // 虚拟机档要把根编进 guest 写法：非 UTF-8 会在 to_string_lossy 下丢字节，单射不成立。
    if side == Side::Guest && path.to_str().is_none() {
        return Err(format!(
            "虚拟机档的工作区必须是 UTF-8 路径：{}",
            path.display()
        ));
    }
    Ok(())
}

/// 目的：创建时的完整校验——策略 → 存在且是目录 → 与产品根互不包含 → 可写。
/// 返回：规范化后的根（native 写法，绑定与投影都按它存）。
pub fn resolve(
    raw: &Path,
    side: Side,
    product: &Path,
    probe: &dyn HostProbe,
) -> Result<PathBuf, String> {
    let root = checked_dir(raw, side, product, probe, "工作区")?;
    // 写探测：外部目录必须真的可写；探针由端口在根目录下建删。
    probe
        .probe_writable(&root)
        .map_err(|_| format!("工作区不可写：{}", root.display()))?;
    Ok(root)
}

/// 目的：把「启动目录」收成外部工作区根——与 `resolve` 同一条判定阶梯，但**不探可写**。
/// 约束：启动目录可不可写不阻塞建会话（真动手时才由具体动作如实报告）；越界、网络路径进本机档、
///   共享根、非目录一律拒绝，原因原样交回调用方（呈现层据此回退到产品内 work/ 并说明）。
pub fn ambient(
    raw: &Path,
    side: Side,
    product: &Path,
    probe: &dyn HostProbe,
) -> Result<PathBuf, String> {
    checked_dir(raw, side, product, probe, "启动目录")
}

/// 目的：两条入口共用的阶梯——策略 → 规范化 → 再策略 → 必须存在且是目录 → 与产品根互不包含。
/// 参数：`what` 只用于报错文案（「工作区」/「启动目录」），判定本身与来源无关。
fn checked_dir(
    raw: &Path,
    side: Side,
    product: &Path,
    probe: &dyn HostProbe,
    what: &str,
) -> Result<PathBuf, String> {
    policy(raw, side)?;
    let root = crate::kernel::api::path::native(
        &probe
            .canonicalize(raw)
            .map_err(|e| format!("{}不可达：{}（{}）", what, raw.display(), e))?,
    );
    policy(&root, side)?;
    let meta = probe
        .host_metadata(&root)
        .map_err(|e| format!("读{}失败：{}（{}）", what, root.display(), e))?;
    if !meta.is_dir {
        return Err(format!("{}不是目录：{}", what, root.display()));
    }
    check_bounds(&root, product)?;
    Ok(root)
}

/// 目的：加载复检——会话记录里的绑定按 meta 的档位重跑策略。
/// 约束：目录暂时不可达不算策略违例（会话仍能打开，工作区操作按真实原因报错）；越界、网络路径进本机档、
///   共享根、非 UTF-8 都如实拒绝——否则手改 meta 就能绕过创建时的拦截。
pub fn recheck(
    root: &Path,
    side: Side,
    product: &Path,
    probe: &dyn HostProbe,
) -> Result<(), String> {
    policy(root, side)?;
    if probe.host_metadata(root).is_err() {
        return Ok(());
    }
    check_bounds(root, product)
}

/// 目的：本机档的网络工作区——说清为什么不行（容器围栏只放互联网、文件围栏要递归改共享权限）。
fn host_network(path: &Path) -> String {
    format!(
        "本机档不能用网络工作区：{}（Windows 容器围栏访问不了私有网络与回环，文件围栏还会递归改共享的权限；把工作区放到本机目录，或改用虚拟机档）",
        path.display()
    )
}

/// 目的：外部根与产品根互不包含——文本一次，落点身份再一次（UNC 别名、映射盘、8.3 短名都骗不过身份）。
fn check_bounds(root: &Path, product: &Path) -> Result<(), String> {
    let text = root == product || product.starts_with(root) || root.starts_with(product);
    let place = crate::kernel::api::locus::place_contains(root, product)
        || crate::kernel::api::locus::place_contains(product, root);
    if text || place {
        return Err("工作区不能与产品目录互相包含（会越过会话 / 模块 / 配置的边界）".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_pure_checks_refuse_relative_roots_and_non_utf8_guest_paths() {
        let err = policy(Path::new("relative"), Side::Host).expect_err("相对路径不是绝对路径");
        assert!(err.contains("绝对路径"), "{err}");
        let err = policy(Path::new("relative"), Side::Guest).expect_err("相对路径两档都不行");
        assert!(err.contains("绝对路径"), "{err}");

        #[cfg(unix)]
        {
            use std::ffi::OsString;
            let path = PathBuf::from("/").join(
                <OsString as std::os::unix::ffi::OsStringExt>::from_vec(vec![b'x', 0xff]),
            );
            assert!(path.to_str().is_none());
            let err = policy(&path, Side::Guest).expect_err("非 UTF-8 的根编不进 guest");
            assert!(err.contains("UTF-8"), "{err}");
            policy(&path, Side::Host).expect("本机档不要求根是 UTF-8");
        }
        #[cfg(windows)]
        {
            use std::ffi::OsString;
            let path = PathBuf::from(r"C:\").join(
                <OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0xD800]),
            );
            assert!(path.to_str().is_none());
            let err = policy(&path, Side::Guest).expect_err("非 UTF-8 的根编不进 guest");
            assert!(err.contains("UTF-8"), "{err}");
            policy(&path, Side::Host).expect("本机档不要求根是 UTF-8");
        }
    }

    #[test]
    fn host_network_says_why_and_names_the_path() {
        let msg = host_network(Path::new("/mnt/share/work"));
        assert!(msg.contains("/mnt/share/work"), "{msg}");
        assert!(msg.contains("本机档不能用网络工作区"), "{msg}");
        assert!(msg.contains("改用虚拟机档"), "{msg}");
    }

    #[test]
    fn check_bounds_catches_text_containment_in_both_directions() {
        let base = std::env::temp_dir().join("solomni-roots-no-such");
        let root = base.join("root");
        let child = root.join("product");
        assert!(check_bounds(&root, &child).is_err(), "产品在根下要拒");
        assert!(check_bounds(&child, &root).is_err(), "根在产品下要拒");
        assert!(check_bounds(&root, &root).is_err(), "同路径要拒");
        assert!(
            check_bounds(&root, &base.join("other")).is_ok(),
            "互不包含要放行"
        );
    }

    #[test]
    fn check_bounds_catches_place_identity_containment_when_text_differs() {
        let base = crate::tests::scratch("ws-roots-place-bounds");
        std::fs::create_dir_all(base.join("a")).expect("建中间目录");
        std::fs::create_dir_all(base.join("real").join("prod")).expect("建真实目录");
        let alias = base.join("a").join("..").join("real");
        let real = base.join("real");
        let prod = real.join("prod");
        assert!(
            !alias.starts_with(&prod) && !prod.starts_with(&alias) && alias != prod,
            "两边文本写法互不包含：{alias:?} / {prod:?}"
        );
        let first = crate::kernel::api::locus::place_contains(&alias, &prod);
        let reverse = crate::kernel::api::locus::place_contains(&prod, &alias);
        assert!(
            first && !reverse,
            "只有 root 物理包含 product：{first}/{reverse}"
        );
        assert!(
            check_bounds(&alias, &prod).is_err(),
            "落点身份要抓住 alias 根"
        );

        let alias_prod = alias.join("prod");
        assert!(
            !alias_prod.starts_with(&real) && !real.starts_with(&alias_prod) && alias_prod != real,
            "反向的两边文本写法也互不包含"
        );
        let first = crate::kernel::api::locus::place_contains(&alias_prod, &real);
        let reverse = crate::kernel::api::locus::place_contains(&real, &alias_prod);
        assert!(
            !first && reverse,
            "只有 product 物理包含 root：{first}/{reverse}"
        );
        assert!(
            check_bounds(&alias_prod, &real).is_err(),
            "落点身份要抓住 alias 的产品根"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
