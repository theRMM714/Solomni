//! 目的：写类命令的编排——write / edit / delete / move / patch 一律经 `solomni_fs` 的锁内事务（CAS），失败不落盘；edit / patch 另有不写盘的 `--dry-run` 预览。
//! 管：路径规整后进事务、锁内先比对整文件版本再定位锚点、暂存与一次提交、回执形状、dry-run 的差异预览；锁空间默认落系统临时目录（产品已装则沿用产品锁目录）。
//! 不管：命令行参数解析（在产品 `filetools` 单元的统一命令 schema）；纯字面 / 整行匹配规则（在 `text.rs` / `patch.rs`）；锁、暂存、发布与回滚机制（在 `solomni-fs`）。
//! 联动：`api.rs` 调用各 `*_file`；`patch.rs` 提供解析后的块。

use crate::diff;
use crate::error::Fault;
use crate::patch;
use crate::paths;
use crate::text;
use serde::Serialize;
use solomni_fs::fs::{self as fsops, Expect, LockSpace, Tx};
use solomni_fs::hash::content_hash;
use std::path::{Path, PathBuf};
use std::sync::Once;

/// 目的：装一次默认锁空间：把跨进程锁文件放在系统临时目录下的 `solomni-filetools/locks`。
/// 约束：产品装配期若已装过 `solomni_fs` 的默认锁空间，这里沿用那一个（`install_lock_space` 只认第一次）。
pub(crate) fn ensure_lock_space() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join("solomni-filetools").join("locks");
        let _ = fsops::install_lock_space(LockSpace::new(dir));
    });
}

/// 目的：在一笔锁内事务里执行写类操作，把 `solomni-fs` 的失败码原样带回。
fn transact<T>(
    paths: &[&Path],
    what: &str,
    body: impl FnOnce(&mut Tx<'_>) -> Result<T, Fault>,
) -> Result<T, Fault> {
    fsops::transact_with(None, paths, what, |tx| {
        body(tx).map_err(solomni_fs::fs::Fault::from)
    })
    .map_err(Fault::from)
}

/// 目的：判断两个用户路径是不是同一个落点（规整后比较；Windows 忽略大小写）。
pub(crate) fn is_same_path(a: &Path, b: &Path) -> Result<bool, Fault> {
    let left = paths::resolve(a)?;
    let right = paths::resolve(b)?;
    Ok(paths::key(&left) == paths::key(&right))
}

/// 目的：改已有文件前的锁内检查：目标必须存在且是普通文件（目录 / 链接不收）；返回锁内读到的旧内容。
fn read_existing(tx: &Tx<'_>, abs: &Path, label: &Path) -> Result<Vec<u8>, Fault> {
    match std::fs::symlink_metadata(abs) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(meta) if meta.is_dir() => {
            return Err(Fault::not_file(label, "是目录", "本命令只改普通文件。"));
        }
        Ok(_) => {
            return Err(Fault::not_file(
                label,
                "是链接等特殊文件",
                "本命令只改普通文件。",
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Fault::missing(label)),
        Err(e) => return Err(Fault::io(label, e)),
    }
    match tx.read(abs)? {
        Some(bytes) => Ok(bytes),
        None => Err(Fault::missing(label)),
    }
}

/// 目的：write 之前的检查：目标不存在，或存在且是普通文件；目录 / 链接不覆盖。
fn guard_writable_target(abs: &Path, label: &Path) -> Result<(), Fault> {
    match std::fs::symlink_metadata(abs) {
        Ok(meta) if meta.file_type().is_file() => Ok(()),
        Ok(meta) if meta.is_dir() => Err(Fault::not_file(label, "是目录", "write 只写普通文件。")),
        Ok(_) => Err(Fault::not_file(
            label,
            "是链接等特殊文件",
            "write 不覆盖链接本身。",
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Fault::io(label, e)),
    }
}

/// 目的：一次 write 的回执：写后整文件版本、字节数与是否为新建。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct WriteReceipt {
    pub command: &'static str,
    pub path: String,
    pub version: String,
    pub bytes: usize,
    pub created: bool,
}

impl WriteReceipt {
    /// 目的：给人看的回执。
    pub(crate) fn to_text(&self) -> String {
        format!(
            "path: {}\nversion: {}\nbytes: {}\ncreated: {}\n",
            self.path, self.version, self.bytes, self.created
        )
    }
}

/// 目的：write：不带 expect 只新建（目标已存在 → `FS_EXISTS`）；带 expect 才整份覆盖，锁内版本不符 → `FS_STALE`。
pub(crate) fn write_file(
    path: &Path,
    content: &[u8],
    expect: Option<&str>,
) -> Result<WriteReceipt, Fault> {
    ensure_lock_space();
    let abs = paths::resolve(path)?;
    let display = paths::display(path);
    let bytes = content.len();
    let created = expect.is_none();
    let fs_expect = match expect {
        Some(version) => Expect::Version(version.to_string()),
        None => Expect::Absent,
    };
    let version = transact(&[&abs], "写入", |tx| {
        guard_writable_target(&abs, path)?;
        tx.stage(&abs, Some(content), fs_expect)?;
        let mut versions = tx.commit()?;
        Ok(versions.pop().unwrap_or_default())
    })?;
    Ok(WriteReceipt {
        command: "write",
        path: display,
        version,
        bytes,
        created,
    })
}

/// 目的：一次 edit 的回执：写后整文件版本、字节数与替换处数。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct EditReceipt {
    pub command: &'static str,
    pub path: String,
    pub version: String,
    pub bytes: usize,
    pub replaced: usize,
}

/// 目的：一次 edit `--dry-run` 的预览：锁内校验后的当前版本、写入后的候选版本与统一差异；不写盘。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct EditPreview {
    pub command: &'static str,
    pub dry_run: bool,
    pub path: String,
    pub current_version: String,
    pub next_version: String,
    pub bytes: usize,
    pub replaced: usize,
    pub changed: bool,
    pub diff: String,
}

impl EditPreview {
    /// 目的：给人看的预览回执：版本、替换处数、是否真的有变化与统一差异。
    pub(crate) fn to_text(&self) -> String {
        let mut out = format!(
            "dry_run: {}\npath: {}\ncurrent_version: {}\nnext_version: {}\nbytes: {}\nreplaced: {}\nchanged: {}\n",
            self.dry_run,
            self.path,
            self.current_version,
            self.next_version,
            self.bytes,
            self.replaced,
            self.changed
        );
        if !self.diff.is_empty() {
            out.push_str("---\n");
            out.push_str(&self.diff);
            out.push('\n');
        }
        out
    }
}

/// 目的：edit 的结果——真正写入后的回执，或 `--dry-run` 的预览。
pub(crate) enum EditOutcome {
    Written(EditReceipt),
    Preview(EditPreview),
}

impl EditReceipt {
    /// 目的：给人看的回执。
    pub(crate) fn to_text(&self) -> String {
        format!(
            "path: {}\nversion: {}\nbytes: {}\nreplaced: {}\n",
            self.path, self.version, self.bytes, self.replaced
        )
    }
}

/// 目的：edit：锁内先比对整文件版本（不符 → `FS_STALE`），再在同一份内容上按字面定位锚点并替换。
pub(crate) fn edit_file(
    path: &Path,
    expect: &str,
    old: &str,
    new: &str,
    replace_all: bool,
    dry_run: bool,
) -> Result<EditOutcome, Fault> {
    ensure_lock_space();
    let abs = paths::resolve(path)?;
    let display = paths::display(path);
    transact(&[&abs], "编辑", |tx| {
        let current = read_existing(tx, &abs, path)?;
        let current_hash = content_hash(&current);
        if current_hash != expect {
            return Err(Fault::stale(path, expect, &current_hash));
        }
        let body_text = String::from_utf8(current).map_err(|_| Fault::invalid_utf8(path))?;
        let (out, replaced) = text::apply_literal_edit(&body_text, old, new, replace_all).map_err(
            |fault| match fault {
                text::AnchorFault::NotFound => text::anchor_not_found(path, old),
                text::AnchorFault::Ambiguous { lines } => text::anchor_ambiguous(path, &lines),
            },
        )?;
        if dry_run {
            let next_version = content_hash(out.as_bytes());
            return Ok(EditOutcome::Preview(EditPreview {
                command: "edit",
                dry_run: true,
                path: display.clone(),
                current_version: current_hash,
                next_version,
                bytes: out.len(),
                replaced,
                changed: out != body_text,
                diff: diff::preview_change(path, &body_text, &out),
            }));
        }
        tx.stage(
            &abs,
            Some(out.as_bytes()),
            Expect::Version(expect.to_string()),
        )?;
        let mut versions = tx.commit()?;
        Ok(EditOutcome::Written(EditReceipt {
            command: "edit",
            path: display.clone(),
            version: versions.pop().unwrap_or_default(),
            bytes: out.len(),
            replaced,
        }))
    })
}

/// 目的：一次 delete 的回执：删掉的是哪个版本。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DeleteReceipt {
    pub command: &'static str,
    pub path: String,
    pub version: String,
    pub deleted: bool,
}

impl DeleteReceipt {
    /// 目的：给人看的回执。
    pub(crate) fn to_text(&self) -> String {
        format!(
            "path: {}\ndeleted: {}\nversion: {}\n",
            self.path, self.deleted, self.version
        )
    }
}

/// 目的：delete：仅普通文件；锁内版本匹配后经事务删除（暂存 `None` + `Expect::Version`）。
pub(crate) fn delete_file(path: &Path, expect: &str) -> Result<DeleteReceipt, Fault> {
    ensure_lock_space();
    let abs = paths::resolve(path)?;
    let display = paths::display(path);
    transact(&[&abs], "删除", |tx| {
        let current = read_existing(tx, &abs, path)?;
        let current_hash = content_hash(&current);
        if current_hash != expect {
            return Err(Fault::stale(path, expect, &current_hash));
        }
        tx.stage(&abs, None, Expect::Version(expect.to_string()))?;
        tx.commit()?;
        Ok(DeleteReceipt {
            command: "delete",
            path: display.clone(),
            version: current_hash,
            deleted: true,
        })
    })
}

/// 目的：一次 move 的回执：落到目标的版本与是否覆盖了原有目标。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct MoveReceipt {
    pub command: &'static str,
    pub from: String,
    pub to: String,
    pub version: String,
    pub overwritten: bool,
}

impl MoveReceipt {
    /// 目的：给人看的回执。
    pub(crate) fn to_text(&self) -> String {
        format!(
            "from: {}\nto: {}\nversion: {}\noverwritten: {}\n",
            self.from, self.to, self.version, self.overwritten
        )
    }
}

/// 目的：move：锁住源与目标两个路径，一个事务里完成「先写目标、再删源」；源必须匹配 expect，目标存在须匹配 expect-dest。
/// 约束：目标不存在时即使给了 expect-dest 也按「新建目标」处理（不覆盖任何东西）；目标已存在但未给 expect-dest → `FS_EXISTS`。
pub(crate) fn move_file(
    from: &Path,
    to: &Path,
    expect: &str,
    expect_dest: Option<&str>,
) -> Result<MoveReceipt, Fault> {
    ensure_lock_space();
    let from_abs = paths::resolve(from)?;
    let to_abs = paths::resolve(to)?;
    let from_display = paths::display(from);
    let to_display = paths::display(to);
    if paths::key(&from_abs) == paths::key(&to_abs) {
        return Err(Fault::new(
            solomni_fs::fs::FS_IO,
            "move 的源和目标不能是同一个路径。",
        ));
    }
    transact(&[&from_abs, &to_abs], "移动", |tx| {
        let current = read_existing(tx, &from_abs, from)?;
        let source_hash = content_hash(&current);
        if source_hash != expect {
            return Err(Fault::stale(from, expect, &source_hash));
        }
        let dest_meta = match std::fs::symlink_metadata(&to_abs) {
            Ok(meta) => Some(meta),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(Fault::io(to, e)),
        };
        let (dest_expect, overwritten) = match dest_meta {
            None => (Expect::Absent, false),
            Some(meta) => {
                if !meta.file_type().is_file() {
                    return Err(Fault::new(
                        solomni_fs::fs::FS_EXISTS,
                        format!("目标 {to_display} 已存在且不是普通文件；不会覆盖目录或链接。"),
                    ));
                }
                let dest_bytes = tx.read(&to_abs)?.ok_or_else(|| Fault::missing(to))?;
                let dest_hash = content_hash(&dest_bytes);
                match expect_dest {
                    None => {
                        return Err(Fault::new(
                            solomni_fs::fs::FS_EXISTS,
                            format!(
                                "目标 {to_display} 已存在（当前版本 {dest_hash}）：要覆盖必须带 --expect-dest <sha256>；不会无条件覆盖。"
                            ),
                        ));
                    }
                    Some(want) if want != dest_hash.as_str() => {
                        return Err(Fault::stale(to, want, &dest_hash));
                    }
                    Some(_) => {}
                }
                (Expect::Version(dest_hash), true)
            }
        };
        tx.stage(&to_abs, Some(&current), dest_expect)?;
        tx.stage(&from_abs, None, Expect::Version(expect.to_string()))?;
        let versions = tx.commit()?;
        let version = versions.into_iter().next().unwrap_or_default();
        Ok(MoveReceipt {
            command: "move",
            from: from_display.clone(),
            to: to_display.clone(),
            version,
            overwritten,
        })
    })
}

/// 目的：补丁里一个文件的回执：路径、动作、写后版本、字节数与替换处数。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PatchFileReceipt {
    pub path: String,
    pub action: &'static str,
    pub version: String,
    pub bytes: usize,
    pub replaced: usize,
}

/// 目的：一次 patch 的回执：按块顺序的成功文件列表（全部成功才有回执）。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PatchReceipt {
    pub command: &'static str,
    pub files: Vec<PatchFileReceipt>,
}

impl PatchReceipt {
    /// 目的：给人看的回执。
    pub(crate) fn to_text(&self) -> String {
        let mut out = format!("applied: {}\n", self.files.len());
        for (i, file) in self.files.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&format!(
                "path: {}\naction: {}\nversion: {}\nbytes: {}\nreplaced: {}\n",
                file.path, file.action, file.version, file.bytes, file.replaced
            ));
        }
        out
    }
}

/// 目的：patch `--dry-run` 里一个文件的预览：动作、当前与候选版本、替换数、是否变化和统一差异。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PatchPreviewFile {
    pub path: String,
    pub action: &'static str,
    pub current_version: Option<String>,
    pub next_version: String,
    pub bytes: usize,
    pub replaced: usize,
    pub changed: bool,
    pub diff: String,
}

/// 目的：一次 patch `--dry-run` 的预览：按块顺序的候选改动（全部校验通过才有预览；不写盘）。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PatchPreview {
    pub command: &'static str,
    pub dry_run: bool,
    pub files: Vec<PatchPreviewFile>,
}

impl PatchPreview {
    /// 目的：给人看的预览回执：先给计划文件数，再逐文件给版本、动作与统一差异。
    pub(crate) fn to_text(&self) -> String {
        let mut out = format!("dry_run: {}\nplanned: {}\n", self.dry_run, self.files.len());
        for (i, file) in self.files.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&format!(
                "path: {}\naction: {}\ncurrent_version: {}\nnext_version: {}\nbytes: {}\nreplaced: {}\nchanged: {}\n",
                file.path,
                file.action,
                file.current_version.as_deref().unwrap_or("(absent)"),
                file.next_version,
                file.bytes,
                file.replaced,
                file.changed
            ));
            if !file.diff.is_empty() {
                out.push_str(&file.diff);
                out.push('\n');
            }
        }
        out
    }
}

/// 目的：patch 的结果——真正写入后的回执，或 `--dry-run` 的预览。
pub(crate) enum PatchOutcome {
    Written(PatchReceipt),
    Preview(PatchPreview),
}

/// 目的：给补丁校验阶段的失败补上「整笔不写」的说明（已有该说明的锚点错误不重复加）。
fn with_patch_note(mut fault: Fault) -> Fault {
    if !fault.message.contains("没有任何文件被写入") {
        fault
            .message
            .push_str("（整笔补丁不写：没有任何文件被写入。）");
    }
    fault
}

/// 目的：执行一个已解析的补丁：先在同一把锁内逐个校验版本 / 锚点并算好新内容，再全部暂存、一次提交；任一失败整体不写。
/// 参数：`blocks` 解析结果；`resolved` 按块顺序、已规整去重的绝对路径（`api.rs` 已查过重复路径）。
pub(crate) fn apply_patch(
    blocks: &[patch::Block],
    resolved: &[PathBuf],
    dry_run: bool,
) -> Result<PatchOutcome, Fault> {
    ensure_lock_space();
    if blocks.len() != resolved.len() {
        return Err(Fault::new(
            solomni_fs::fs::FS_IO,
            "补丁块与已解析路径数量不一致。",
        ));
    }
    let displays: Vec<String> = blocks
        .iter()
        .map(|block| paths::display(Path::new(block.path())))
        .collect();
    let refs: Vec<&Path> = resolved.iter().map(PathBuf::as_path).collect();
    transact(&refs, "补丁", |tx| {
        enum Plan<'a> {
            Add {
                index: usize,
                bytes: Vec<u8>,
                next_version: String,
                diff: String,
            },
            Update {
                index: usize,
                bytes: Vec<u8>,
                replaced: usize,
                expect: &'a str,
                current_version: String,
                next_version: String,
                changed: bool,
                diff: String,
            },
        }
        let prepared: Result<Vec<Plan<'_>>, Fault> = (|| {
            let mut plans: Vec<Plan<'_>> = Vec::with_capacity(blocks.len());
            for (index, block) in blocks.iter().enumerate() {
                let label = Path::new(block.path());
                match block {
                    patch::Block::Add { content, .. } => {
                        match std::fs::symlink_metadata(&resolved[index]) {
                            Ok(_) => {
                                return Err(Fault::new(
                                    solomni_fs::fs::FS_EXISTS,
                                    format!(
                                        "{} 已存在；patch 的 Add File 只允许新建（覆盖已有文件请用 Update File 并带 *** Expect:）。",
                                        displays[index]
                                    ),
                                ));
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(e) => return Err(Fault::io(label, e)),
                        }
                        let next_version = content_hash(content.as_bytes());
                        let diff = if dry_run {
                            diff::preview_new_file(label, content)
                        } else {
                            String::new()
                        };
                        plans.push(Plan::Add {
                            index,
                            bytes: content.as_bytes().to_vec(),
                            next_version,
                            diff,
                        });
                    }
                    patch::Block::Update { expect, edits, .. } => {
                        let current = read_existing(tx, &resolved[index], label)?;
                        let current_hash = content_hash(&current);
                        if &current_hash != expect {
                            return Err(Fault::stale(label, expect, &current_hash));
                        }
                        let body_text =
                            String::from_utf8(current).map_err(|_| Fault::invalid_utf8(label))?;
                        let (out, replaced) = patch::apply_edits(&body_text, edits)
                            .map_err(|fault| fault.into_fault(index + 1, label))?;
                        let next_version = content_hash(out.as_bytes());
                        let changed = out != body_text;
                        let diff = if dry_run {
                            diff::preview_change(label, &body_text, &out)
                        } else {
                            String::new()
                        };
                        plans.push(Plan::Update {
                            index,
                            bytes: out.into_bytes(),
                            replaced,
                            expect: expect.as_str(),
                            current_version: current_hash,
                            next_version,
                            changed,
                            diff,
                        });
                    }
                }
            }
            Ok(plans)
        })();
        let plans = match prepared {
            Ok(plans) => plans,
            Err(fault) => return Err(with_patch_note(fault)),
        };
        if dry_run {
            let mut files = Vec::with_capacity(plans.len());
            for plan in plans {
                match plan {
                    Plan::Add {
                        index,
                        bytes,
                        next_version,
                        diff,
                    } => files.push(PatchPreviewFile {
                        path: displays[index].clone(),
                        action: "add",
                        current_version: None,
                        next_version,
                        bytes: bytes.len(),
                        replaced: 0,
                        changed: true,
                        diff,
                    }),
                    Plan::Update {
                        index,
                        bytes,
                        replaced,
                        current_version,
                        next_version,
                        changed,
                        diff,
                        ..
                    } => files.push(PatchPreviewFile {
                        path: displays[index].clone(),
                        action: "update",
                        current_version: Some(current_version),
                        next_version,
                        bytes: bytes.len(),
                        replaced,
                        changed,
                        diff,
                    }),
                }
            }
            return Ok(PatchOutcome::Preview(PatchPreview {
                command: "patch",
                dry_run: true,
                files,
            }));
        }
        for plan in &plans {
            match plan {
                Plan::Add { index, bytes, .. } => {
                    tx.stage(&resolved[*index], Some(bytes.as_slice()), Expect::Absent)?;
                }
                Plan::Update {
                    index,
                    bytes,
                    expect,
                    ..
                } => {
                    tx.stage(
                        &resolved[*index],
                        Some(bytes.as_slice()),
                        Expect::Version((*expect).to_string()),
                    )?;
                }
            }
        }
        let versions = tx.commit()?;
        let mut files: Vec<PatchFileReceipt> = Vec::with_capacity(plans.len());
        for (plan, version) in plans.into_iter().zip(versions) {
            match plan {
                Plan::Add { index, bytes, .. } => files.push(PatchFileReceipt {
                    path: displays[index].clone(),
                    action: "add",
                    version,
                    bytes: bytes.len(),
                    replaced: 0,
                }),
                Plan::Update {
                    index,
                    bytes,
                    replaced,
                    ..
                } => files.push(PatchFileReceipt {
                    path: displays[index].clone(),
                    action: "update",
                    version,
                    bytes: bytes.len(),
                    replaced,
                }),
            }
        }
        Ok(PatchOutcome::Written(PatchReceipt {
            command: "patch",
            files,
        }))
    })
}
