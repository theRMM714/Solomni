//! 目的：字面锚点编辑的纯规则——不重叠地找全部命中、唯一的约束与逐段替换，外加给回执用的原文摘要。
//! 管：`find_all`、`line_of`、`apply_literal_edit`（字面精确匹配，默认唯一、可全部替换）与锚点失败文案。
//! 不管：锁、版本比较与写盘（在 `ops.rs`）；补丁的整行匹配（在 `patch.rs`）；换行风格转换（不做，文本原样拼接）。
//! 联动：`ops.rs` 的 edit 走这里；`api.rs` 把锚点失败渲染成回执。

use crate::error::{FS_ANCHOR_AMBIGUOUS, FS_ANCHOR_NOT_FOUND, Fault};
use std::path::Path;

/// 目的：字面锚点不成立的事实——找不到，或命中多处（附每处所在行号）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AnchorFault {
    /// 目的：一处也没找到。
    NotFound,
    /// 目的：命中多处，而这次要求唯一；行号从 1 数起。
    Ambiguous { lines: Vec<usize> },
}

/// 目的：字面匹配的全部命中位置（不重叠）：从左到右扫描，命中后跳过整个锚点。
pub(crate) fn find_all(hay: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let mut from = 0usize;
    while let Some(offset) = hay[from..].find(needle) {
        let at = from + offset;
        out.push(at);
        from = at + needle.len();
    }
    out
}

/// 目的：字节位置对应的行号（从 1 数起）。
pub(crate) fn line_of(text: &str, byte_at: usize) -> usize {
    text[..byte_at].matches('\n').count() + 1
}

/// 目的：按字面替换：默认要求恰好一处命中，`all = true` 时替换全部；返回新内容与替换处数。
/// 约束：不在替换文本里二次扫描；新旧文本按原样拼接（含换行与 `\r`），不做规范化。
pub(crate) fn apply_literal_edit(
    hay: &str,
    old: &str,
    new: &str,
    all: bool,
) -> Result<(String, usize), AnchorFault> {
    let hits = find_all(hay, old);
    if hits.is_empty() {
        return Err(AnchorFault::NotFound);
    }
    if hits.len() > 1 && !all {
        return Err(AnchorFault::Ambiguous {
            lines: hits.iter().map(|at| line_of(hay, *at)).collect(),
        });
    }
    let chosen: &[usize] = if all { &hits } else { &hits[..1] };
    let mut out = String::with_capacity(hay.len() + new.len());
    let mut last = 0usize;
    for at in chosen {
        out.push_str(&hay[last..*at]);
        out.push_str(new);
        last = at + old.len();
    }
    out.push_str(&hay[last..]);
    Ok((out, chosen.len()))
}

/// 目的：给报错用的原文摘要：最多 `max_chars` 个字符，超出加省略号。
pub(crate) fn preview(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let head: String = text.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

/// 目的：`--old` 在当前内容里找不到时的失败（`FS_ANCHOR_NOT_FOUND`）。
pub(crate) fn anchor_not_found(path: &Path, old: &str) -> Fault {
    Fault::new(
        FS_ANCHOR_NOT_FOUND,
        format!(
            "{} 里找不到 --old 指定的文本（按字面精确匹配，含空白与换行）：{}；请重新 read 核对原文后再改。",
            crate::paths::display(path),
            preview(old, 160)
        ),
    )
}

/// 目的：`--old` 命中多处、而本次要求唯一时的失败（`FS_ANCHOR_AMBIGUOUS`）。
pub(crate) fn anchor_ambiguous(path: &Path, lines: &[usize]) -> Fault {
    let shown: Vec<String> = lines.iter().map(usize::to_string).collect();
    Fault::new(
        FS_ANCHOR_AMBIGUOUS,
        format!(
            "{} 里 --old 命中 {} 处（第 {} 行），而这次要求唯一：补足上下文，或加 --replace-all 全部替换。",
            crate::paths::display(path),
            lines.len(),
            shown.join("、")
        ),
    )
}
