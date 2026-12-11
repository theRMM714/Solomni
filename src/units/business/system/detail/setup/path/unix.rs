//! 目的：`path` 的 unix 后端——把 `<root>/bin` 以标记块写进用户 shell rc，配 unset / undo / 状态。
//! 管：标记块的渲染、幂等替换与摘除；rc 备份（多目标、含"由我创建"）；三个命令入口与状态段。
//! 不管：注册表（Windows 后端）；rc 文件的探测与读写机制（kernel 的 `ShellRc` 端口）；shim 内容（shim.rs）。
//! 联动：由 `setup/path.rs` 在 unix 目标选中；写用户文件前经呈现层给的 `confirm` 问答，答案 false 只回执不写。

use super::{PathInfo, backup_path, bin_text};
use crate::kernel::api::fs;
use crate::kernel::ports::{RcDialect, RcTarget, ShellRc};
use crate::units::pure::layout::api as layout;
use std::path::{Path, PathBuf};

/// 目的：标记块的两端（注释形态，POSIX 与 fish 同形）。
const BEGIN: &str = "# >>> solomni >>>";
const END: &str = "# <<< solomni <<<";

/// 目的：备份里一份 rc 的目标条目：路径、是否由我们创建、我们第一次改之前的全文（创建则为 None）。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub(crate) struct RcBackupEntry {
    pub(crate) path: String,
    pub(crate) created: bool,
    pub(crate) original: Option<String>,
}

/// 目的：unix 的备份形状：undo 逐字节还原的唯一依据。
/// 约束：v 固定写 1；at 记 Unix 秒。与 Windows 的注册表备份同文件不同形（备份不跨平台迁移）。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub(crate) struct RcBackup {
    pub(crate) v: u8,
    pub(crate) entries: Vec<RcBackupEntry>,
    pub(crate) at: u64,
}

/// 目的：当前 Unix 秒（备份时间戳用）。
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 目的：把路径渲染成 POSIX 单引号串（与 shim 同一转义规则：`'` 以 `'\''` 断开-转义-重开）。
fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', r"'\''"))
}

/// 目的：一份 rc 的目标块文本：两端标记 + 一行 PATH 追加。
/// 参数：`bin` 是产品根的 bin 目录绝对写法（`bin_text`）。
/// 约束：POSIX 的新段用单引号接在双引号展开之外——双引号内的单引号是字面量，会把引号带进 PATH。
pub(crate) fn wanted_block(dialect: RcDialect, bin: &str) -> String {
    let body = match dialect {
        RcDialect::Posix => format!("export PATH=\"$PATH\":{}", quote(bin)),
        RcDialect::Fish => format!(
            "fish_add_path -g \"{}\"",
            bin.replace('\\', r"\\").replace('"', r#"\""#)
        ),
    };
    format!("{BEGIN}\n{body}\n{END}")
}

/// 目的：文本里是否有我们的块（按起始标记行判定）。
pub(crate) fn has_block(text: &str) -> bool {
    text.lines().any(|l| l.trim_end() == BEGIN)
}

/// 目的：摘掉文本里所有我们的块（含结束标记前的每一行；起始标记没闭合时到文件尾一并摘）。
/// 返回：剩余文本 + 摘掉的块数。
pub(crate) fn strip_blocks(text: &str) -> (String, usize) {
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    let mut blocks = 0usize;
    for line in text.lines() {
        if line.trim_end() == BEGIN {
            inside = true;
            blocks += 1;
            continue;
        }
        if inside {
            if line.trim_end() == END {
                inside = false;
            }
            continue;
        }
        kept.push(line);
    }
    (kept.join("\n"), blocks)
}

/// 目的：把块以规范形态拼到全文尾部：剥掉全部旧块、去掉尾部空行、空一行接块、单尾换行——重复生成逐字节稳定。
pub(crate) fn compose(current: Option<&str>, block: &str) -> String {
    let base = strip_blocks(current.unwrap_or("")).0;
    let base = base.trim_end();
    if base.is_empty() {
        return format!("{block}\n");
    }
    format!("{base}\n\n{block}\n")
}

/// 目的：读备份；没有、读不懂或不是本后端的形状给空表。
pub(crate) fn read_rc_backup(home: &Path) -> Vec<RcBackupEntry> {
    std::fs::read_to_string(backup_path(home))
        .ok()
        .and_then(|t| serde_json::from_str::<RcBackup>(&t).ok())
        .map(|b| b.entries)
        .unwrap_or_default()
}

/// 目的：把一份目标在第一次真改之前记进备份（同路径已有条目就不覆盖——undo 永远回到最初那份）。
fn record_backup(port: &dyn ShellRc, home: &Path, target: &RcTarget) -> Result<(), String> {
    let path = backup_path(home);
    let mut entries = read_rc_backup(home);
    let key = target.path.display().to_string();
    if entries.iter().any(|e| e.path == key) {
        return Ok(());
    }
    let current = port.read(target)?;
    entries.push(RcBackupEntry {
        path: key,
        created: current.is_none(),
        original: current,
    });
    let backup = RcBackup {
        v: 1,
        entries,
        at: now_secs(),
    };
    if let Some(dir) = path.parent() {
        fs::ensure_dir(dir)
            .map_err(|fault| format!("建私有区失败（{}）：{}", dir.display(), fault.message))?;
    }
    let text = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    fs::write(None, &path, text.as_bytes(), fs::Expect::Any)
        .map(|_| ())
        .map_err(|fault| format!("写备份失败（{}）：{}", path.display(), fault.message))
}

/// 目的：写候选的并集：探测目标在前，备份里出现过的路径在后（换过 `$SHELL` 也能摘干净），按路径去重。
fn candidates(port: &dyn ShellRc, home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.iter().any(|x| x == &p) {
            out.push(p);
        }
    };
    if let Ok(targets) = port.targets() {
        for t in targets {
            push(t.path);
        }
    }
    for e in read_rc_backup(home) {
        push(PathBuf::from(e.path));
    }
    out
}

/// 目的：`--setup=path` 的核心（端口注入，便于测试）：先确保 shim，再经确认把块写进 rc。
/// 返回：一句话结果；确认被拒、探测不到 HOME 都算成功回执（如实说明写没写）。
/// 错误：shim 写失败、rc 读写失败——真动盘而动不了才失败。
pub(crate) fn do_path(
    port: &dyn ShellRc,
    home: &Path,
    root: &Path,
    confirm: &mut dyn FnMut(&str) -> bool,
) -> Result<String, String> {
    let (shim, shim_changed) = crate::units::business::system::detail::setup::shim::ensure(root)?;
    let shim_part = format!(
        "shim {}（{}）",
        shim.display(),
        if shim_changed {
            "已写入"
        } else {
            "已是最新"
        }
    );
    let bin = bin_text(root);
    let targets = match port.targets() {
        Ok(t) if !t.is_empty() => t,
        Ok(_) => {
            return Ok(format!(
                "{shim_part}；没有可用的 rc 落点：请手动把 {bin} 加进 shell 的 PATH"
            ));
        }
        Err(e) => {
            return Ok(format!(
                "{shim_part}；没定位到 shell rc（{e}）：请手动把 {bin} 加进 PATH"
            ));
        }
    };
    let target = &targets[0];
    let current = port.read(target)?;
    let wanted = compose(current.as_deref(), &wanted_block(target.dialect, &bin));
    if current.as_deref() == Some(wanted.as_str()) {
        return Ok(format!(
            "{shim_part}；{} 已含 PATH 块（无需改动）",
            target.path.display()
        ));
    }
    let fresh = current.is_none();
    let question = format!(
        "把 {bin} 的 PATH 块写进 {}{}？只动 >>> solomni <<< 标记块，改前备份，--setup=undo 可还原 [y/N]",
        target.path.display(),
        if fresh {
            "（文件不存在，会新建）"
        } else {
            ""
        }
    );
    if !confirm(&question) {
        return Ok(format!(
            "{shim_part}；未写 rc（没确认）：要手动加就把这行放进 {}：{}",
            target.path.display(),
            wanted_block(target.dialect, &bin)
                .lines()
                .nth(1)
                .unwrap_or_default()
        ));
    }
    record_backup(port, home, target)?;
    port.write(target, &wanted)?;
    Ok(format!(
        "{shim_part}；已把 PATH 块写进 {}（新开终端生效；undo 按备份还原）",
        target.path.display()
    ))
}

/// 目的：`--setup=unset` 的核心：从探测目标与备份条目并集里摘掉我们的块；我们创建的文件连文件删；幂等。
pub(crate) fn do_unset(port: &dyn ShellRc, home: &Path, root: &Path) -> Result<String, String> {
    let bin = bin_text(root);
    let backup = read_rc_backup(home);
    let mut removed = 0usize;
    for path in candidates(port, home) {
        let target = RcTarget {
            path: path.clone(),
            dialect: RcDialect::Posix,
        };
        let entry = backup.iter().find(|e| Path::new(&e.path) == path.as_path());
        let current = match port.read(&target)? {
            Some(t) => t,
            None => continue,
        };
        let (rest, blocks) = strip_blocks(&current);
        if blocks == 0 {
            continue;
        }
        removed += blocks;
        match entry {
            Some(e) if e.created => port.remove(&target)?,
            _ => {
                let rest = rest.trim_end();
                let target = RcTarget {
                    path,
                    dialect: RcDialect::Posix,
                };
                if rest.is_empty() {
                    port.write(&target, "")?;
                } else {
                    port.write(&target, &format!("{rest}\n"))?;
                }
            }
        }
    }
    if removed == 0 {
        return Ok(format!("shell rc 未含 {bin} 的 PATH 块（无需改动）"));
    }
    Ok(format!("已从 shell rc 摘掉 {removed} 个 PATH 块（{bin}）"))
}

/// 目的：`--setup=undo` 的核心：按备份逐字节还原每份 rc（我们创建的连文件删），还原后删备份；无备份如实失败。
pub(crate) fn do_undo(port: &dyn ShellRc, home: &Path) -> Result<String, String> {
    let entries = read_rc_backup(home);
    if entries.is_empty() {
        return Err(format!(
            "没有 shell rc 备份（{}），无法还原；可先跑 --setup=unset 摘掉我们的块",
            backup_path(home).display()
        ));
    }
    for e in &entries {
        let target = RcTarget {
            path: PathBuf::from(&e.path),
            dialect: RcDialect::Posix,
        };
        if e.created {
            port.remove(&target)?;
        } else {
            let original = e.original.clone().unwrap_or_default();
            port.write(&target, &original)?;
        }
    }
    let _ = fs::remove_tree(&backup_path(home));
    Ok(format!(
        "已按备份还原 {} 份 shell rc（含由我们创建的删除）",
        entries.len()
    ))
}

/// 目的：状态段（只读）：探测 rc 目标，逐份报块在否与是否最新；探测失败把原因放进回执。
pub(crate) fn info(root: &Path) -> PathInfo {
    let bin = bin_text(root);
    let (shim_present, shim_current) =
        crate::units::business::system::detail::setup::shim::inspect(root);
    let port = crate::kernel::detail::UnixShellRc::new();
    let mut has_bin = false;
    let targets: Vec<serde_json::Value> = match port.targets() {
        Ok(targets) => targets
            .iter()
            .map(|t| {
                let current = port.read(t).ok().flatten();
                let present = current.as_deref().map(has_block).unwrap_or(false);
                let wanted = compose(current.as_deref(), &wanted_block(t.dialect, &bin));
                let current_now = current.as_deref() == Some(wanted.as_str());
                has_bin |= present;
                serde_json::json!({
                    "file": t.path.display().to_string(),
                    "dialect": match t.dialect { RcDialect::Posix => "posix", RcDialect::Fish => "fish" },
                    "hasBlock": present,
                    "current": current_now,
                })
            })
            .collect(),
        Err(e) => vec![serde_json::json!({ "error": e })],
    };
    PathInfo {
        supported: true,
        bin,
        has_bin,
        shim: crate::units::business::system::detail::setup::shim::shim_path(root)
            .display()
            .to_string(),
        shim_present,
        shim_current,
        backup_present: backup_path(&layout::state(root)).exists(),
        targets,
    }
}

/// 目的：path 模式的一句话结果（确认问答由呈现层注入）。
pub(crate) fn path_line(
    root: &Path,
    confirm: &mut dyn FnMut(&str) -> bool,
) -> Result<String, String> {
    let port = crate::kernel::detail::UnixShellRc::new();
    do_path(&port, &layout::state(root), root, confirm)
        .map_err(|e| format!("便携 PATH 维护失败：{e}"))
}

/// 目的：unset 模式的一句话结果。
pub(crate) fn unset_line(root: &Path) -> Result<String, String> {
    let port = crate::kernel::detail::UnixShellRc::new();
    do_unset(&port, &layout::state(root), root).map_err(|e| format!("摘 PATH 失败：{e}"))
}

/// 目的：undo 模式的一句话结果。
pub(crate) fn undo_line(root: &Path) -> Result<String, String> {
    let port = crate::kernel::detail::UnixShellRc::new();
    do_undo(&port, &layout::state(root)).map_err(|e| format!("还原 rc 失败：{e}"))
}
