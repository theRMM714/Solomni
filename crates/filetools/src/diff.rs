//! 目的：只读两文件差异与写前预览的共享回执——`diff` 与 `edit` / `patch --dry-run` 都用 `solomni-diff` 的同一份统一差异。
//! 管：`read_text_side`（整文件读、SHA-256 版本、严格 UTF-8）、`Side`、`DiffReceipt`（text / JSON 形状）、`diff_files` 与预览渲染辅助。
//! 不管：命令行参数与取值范围（在产品 `filetools` 单元的统一命令 schema）；写盘与锁（在 `ops.rs` 与 `solomni-fs`）；差异算法本体（在 `solomni-diff`）。
//! 联动：`api::diff` 调用 `diff_files`；`ops.rs` 的 dry-run 调用 `preview_change` / `preview_new_file`。

use crate::error::Fault;
use crate::paths;
use serde::Serialize;
use solomni_diff::{DEFAULT_CONTEXT, count_changes, diff_text_with_context, render_hunks_between};
use solomni_fs::hash::content_hash;
use std::path::Path;

/// 缺省上下文行数：跟随 `solomni-diff` 的 3 行。
pub(crate) const DEFAULT_DIFF_CONTEXT: usize = DEFAULT_CONTEXT;

/// 目的：一份参与 diff 的文本侧：整份正文、字节数与整文件原始字节版本。
pub(crate) struct Side {
    pub(crate) text: String,
    pub(crate) bytes: usize,
    pub(crate) version: String,
}

/// 目的：整文件读一份文本作为 diff 的一侧；严格 UTF-8，普通文件才收。
pub(crate) fn read_text_side(path: &Path) -> Result<Side, Fault> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Fault::missing(path),
        _ => Fault::io(path, e),
    })?;
    if meta.is_dir() {
        return Err(Fault::not_file(path, "是目录", "diff 只比较普通文本文件。"));
    }
    if !meta.is_file() {
        return Err(Fault::not_file(
            path,
            "不是普通文件",
            "diff 只比较普通文本文件。",
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| Fault::io(path, e))?;
    let len = bytes.len();
    let version = content_hash(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| Fault::invalid_utf8(path))?;
    Ok(Side {
        text,
        bytes: len,
        version,
    })
}

/// 目的：一次 `diff <old> <new>` 的只读回执：两文件版本与字节、差异统计、可选上下文和统一差异正文。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DiffReceipt {
    pub command: &'static str,
    pub old: String,
    pub new: String,
    pub old_version: String,
    pub new_version: String,
    pub old_bytes: usize,
    pub new_bytes: usize,
    pub old_lines: usize,
    pub new_lines: usize,
    pub identical: bool,
    pub removed: usize,
    pub added: usize,
    pub context: usize,
    pub diff: String,
}

impl DiffReceipt {
    /// 目的：给人看的回执：两文件头、统计，以及有差异时的统一差异正文。
    pub(crate) fn to_text(&self) -> String {
        let mut out = format!(
            "old: {}\nold_version: {}\nnew: {}\nnew_version: {}\nold_bytes: {}\nnew_bytes: {}\nold_lines: {}\nnew_lines: {}\nidentical: {}\nremoved: {}\nadded: {}\ncontext: {}\n",
            self.old,
            self.old_version,
            self.new,
            self.new_version,
            self.old_bytes,
            self.new_bytes,
            self.old_lines,
            self.new_lines,
            self.identical,
            self.removed,
            self.added,
            self.context
        );
        if !self.diff.is_empty() {
            out.push_str("---\n");
            out.push_str(&self.diff);
            out.push('\n');
        }
        out
    }
}

/// 目的：只读比较两个文本文件；不校验版本前置条件、不写盘；有差异也成功（退出 0）。
/// 参数：`context` = hunk 前后各带几行；缺省由 CLI 给 `DEFAULT_DIFF_CONTEXT`。
pub(crate) fn diff_files(old: &Path, new: &Path, context: usize) -> Result<DiffReceipt, Fault> {
    let left = read_text_side(old)?;
    let right = read_text_side(new)?;
    let hunks = diff_text_with_context(&left.text, &right.text, context);
    let (removed, added) = count_changes(&hunks);
    let identical = left.text == right.text;
    let diff = if identical {
        String::new()
    } else {
        render_hunks_between(
            &format!("a/{}", paths::display(old)),
            &format!("b/{}", paths::display(new)),
            &hunks,
        )
    };
    Ok(DiffReceipt {
        command: "diff",
        old: paths::display(old),
        new: paths::display(new),
        old_version: left.version,
        new_version: right.version,
        old_bytes: left.bytes,
        new_bytes: right.bytes,
        old_lines: left.text.lines().count(),
        new_lines: right.text.lines().count(),
        identical,
        removed,
        added,
        context,
        diff,
    })
}

/// 目的：同一路径两侧的统一差异预览（edit / patch Update 的 dry-run）；无变化给空串。
pub(crate) fn preview_change(path: &Path, old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    let hunks = diff_text_with_context(old, new, DEFAULT_DIFF_CONTEXT);
    render_hunks_between(
        &format!("a/{}", paths::display(path)),
        &format!("b/{}", paths::display(path)),
        &hunks,
    )
}

/// 目的：新建文件的统一差异预览（patch Add 的 dry-run）：旧侧是 /dev/null，新侧是 b/<path>。
pub(crate) fn preview_new_file(path: &Path, new: &str) -> String {
    if new.is_empty() {
        return String::new();
    }
    let hunks = diff_text_with_context("", new, DEFAULT_DIFF_CONTEXT);
    render_hunks_between("/dev/null", &format!("b/{}", paths::display(path)), &hunks)
}
