//! 目的：产品无关的文本行级差异——Myers 最短编辑脚本、hunk 归并与统一差异渲染（不涉版本、不涉 IO）。
//! 管：`DiffSign` / `DiffLine` / `Hunk`、`diff_text` / `diff_text_with_context`、`render_hunks` / `render_hunks_between` 与 `count_changes`。
//! 不管：取哪两份内容、版本令牌与写盘（在调用方）；不依赖任何产品单元、文件系统或业务词汇。
//! 联动：`solomni-filetools` 的 diff / 预览、`solomni-work` 的工作区差异与产品约定文档摘要共用这一份算法。

/// 目的：一行差异的记号：上下文 / 删除 / 新增。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffSign {
    /// 两边都有这一行。
    Context,
    /// 只在起始侧。
    Remove,
    /// 只在目标侧。
    Add,
}

/// 目的：一行差异：记号 + 行正文（不含行尾换行）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub sign: DiffSign,
    pub text: String,
    /// 目的：这一行在原文里是否以 `\n` 结尾；false 时统一渲染会补 `\ No newline at end of file`。
    pub newline: bool,
}

/// 目的：一段 hunk：两侧起始行与行数（1 起数，0 行表示纯新增 / 纯删除的落点）+ 行内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u64,
    pub old_len: u64,
    pub new_start: u64,
    pub new_len: u64,
    pub lines: Vec<DiffLine>,
}

/// 缺省的 hunk 上下文行数（与 git 默认一致）。
pub const DEFAULT_CONTEXT: usize = 3;

/// 目的：行级差异（文本 → hunk 列表），使用缺省上下文（3 行）。
pub fn diff_text(old: &str, new: &str) -> Vec<Hunk> {
    diff_text_with_context(old, new, DEFAULT_CONTEXT)
}

/// 目的：行级差异（文本 → hunk 列表），可指定 hunk 前后各带几行上下文。
/// 约束：行尾有没有 `\n` 是差异的一部分；空文件是零行。
pub fn diff_text_with_context(old: &str, new: &str, context: usize) -> Vec<Hunk> {
    let a = split_lines(old);
    let b = split_lines(new);
    hunks(&diff_ops(&a, &b), &a, &b, context)
}

/// 目的：一行被比较的文本与它是否以 `\n` 结尾。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line<'a> {
    text: &'a str,
    newline: bool,
}

/// 目的：拆行并保留每行有没有换行；空文件 = 零行。
fn split_lines(s: &str) -> Vec<Line<'_>> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    for (at, byte) in s.bytes().enumerate() {
        if byte == b'\n' {
            out.push(Line {
                text: &s[start..at],
                newline: true,
            });
            start = at + 1;
        }
    }
    if start < s.len() {
        out.push(Line {
            text: &s[start..],
            newline: false,
        });
    }
    out
}

#[derive(Debug, Clone, Copy)]
enum Op {
    Eq(usize),
    Del(usize),
    Ins(usize),
}

/// 目的：Myers 最短编辑脚本（按行比较）；返回按先后顺序的等 / 删 / 增操作。
fn diff_ops(a: &[Line<'_>], b: &[Line<'_>]) -> Vec<Op> {
    if a.is_empty() {
        return (0..b.len()).map(Op::Ins).collect();
    }
    if b.is_empty() {
        return (0..a.len()).map(Op::Del).collect();
    }
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = n + m;
    let offset = max;
    let mut v = vec![0isize; (2 * max + 1) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=max {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let idx = (k + offset) as usize;
            let mut x = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                return backtrack(&trace, d, offset, n, m);
            }
            k += 2;
        }
    }
    // 上面的循环在 d = n + m 时必然命中终点。
    Vec::new()
}

/// 目的：沿 trace 从终点倒推编辑脚本，再反过来给出正序。
fn backtrack(trace: &[Vec<isize>], d_end: isize, offset: isize, n: isize, m: isize) -> Vec<Op> {
    let (mut x, mut y) = (n, m);
    let mut ops = Vec::new();
    for d in (0..=d_end).rev() {
        let v = &trace[d as usize];
        let k = x - y;
        let (prev_x, prev_y) = if d == 0 {
            (0, 0)
        } else if k == -d || (k != d && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize])
        {
            let pk = k + 1;
            let px = v[(pk + offset) as usize];
            (px, px - pk)
        } else {
            let pk = k - 1;
            let px = v[(pk + offset) as usize];
            (px, px - pk)
        };
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(Op::Eq(x as usize));
        }
        if d > 0 {
            if x == prev_x {
                ops.push(Op::Ins((y - 1) as usize));
                y -= 1;
            } else {
                ops.push(Op::Del((x - 1) as usize));
                x -= 1;
            }
        }
    }
    ops.reverse();
    ops
}

/// 目的：把编辑脚本切成 hunk（前后各带 `context` 行；相隔不超过两倍上下文的改动并进同一段）。
fn hunks(ops: &[Op], a: &[Line<'_>], b: &[Line<'_>], context: usize) -> Vec<Hunk> {
    let mut changed = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if !matches!(op, Op::Eq(_)) {
            changed.push(i);
        }
    }
    if changed.is_empty() {
        return Vec::new();
    }
    let mut groups: Vec<(usize, usize)> = Vec::new();
    // 相邻的删 / 增始终归在同一段；上下文为 0 时也如此。
    let reach = (2 * context).max(1);
    for i in changed {
        match groups.last_mut() {
            Some((_, end)) if i <= *end + reach => *end = i,
            _ => groups.push((i, i)),
        }
    }
    let mut out = Vec::new();
    for (first, last) in groups {
        let start = first.saturating_sub(context);
        let end = (last + context).min(ops.len() - 1);
        let mut lines = Vec::new();
        for op in &ops[start..=end] {
            lines.push(match *op {
                Op::Eq(i) => DiffLine {
                    sign: DiffSign::Context,
                    text: a[i].text.to_string(),
                    newline: a[i].newline,
                },
                Op::Del(i) => DiffLine {
                    sign: DiffSign::Remove,
                    text: a[i].text.to_string(),
                    newline: a[i].newline,
                },
                Op::Ins(i) => DiffLine {
                    sign: DiffSign::Add,
                    text: b[i].text.to_string(),
                    newline: b[i].newline,
                },
            });
        }
        let old_before = ops[..start]
            .iter()
            .filter(|o| matches!(o, Op::Eq(_) | Op::Del(_)))
            .count();
        let new_before = ops[..start]
            .iter()
            .filter(|o| matches!(o, Op::Eq(_) | Op::Ins(_)))
            .count();
        let old_len = lines.iter().filter(|l| l.sign != DiffSign::Add).count();
        let new_len = lines.iter().filter(|l| l.sign != DiffSign::Remove).count();
        out.push(Hunk {
            old_start: if old_len == 0 {
                old_before as u64
            } else {
                old_before as u64 + 1
            },
            old_len: old_len as u64,
            new_start: if new_len == 0 {
                new_before as u64
            } else {
                new_before as u64 + 1
            },
            new_len: new_len as u64,
            lines,
        });
    }
    out
}

/// 目的：统计差异里删除与新增的行数（上下文行不算）；返回 `(removed, added)`。
pub fn count_changes(hunks: &[Hunk]) -> (usize, usize) {
    let mut removed = 0usize;
    let mut added = 0usize;
    for hunk in hunks {
        for line in &hunk.lines {
            match line.sign {
                DiffSign::Remove => removed += 1,
                DiffSign::Add => added += 1,
                DiffSign::Context => {}
            }
        }
    }
    (removed, added)
}

/// 目的：把若干 hunk 渲染成给定两侧标签的统一差异；没有 hunk 给空串。
/// 约束：无末尾换行的行补 `\ No newline at end of file`；标签由调用方决定（可直接给 `a/path`）。
pub fn render_hunks_between(old_label: &str, new_label: &str, hunks: &[Hunk]) -> String {
    if hunks.is_empty() {
        return String::new();
    }
    let mut out = format!("--- {old_label}\n+++ {new_label}");
    for h in hunks {
        out.push_str(&format!(
            "\n@@ -{},{} +{},{} @@",
            h.old_start, h.old_len, h.new_start, h.new_len
        ));
        for line in &h.lines {
            out.push('\n');
            out.push(match line.sign {
                DiffSign::Context => ' ',
                DiffSign::Remove => '-',
                DiffSign::Add => '+',
            });
            out.push_str(&line.text);
            if !line.newline {
                out.push_str("\n\\ No newline at end of file");
            }
        }
    }
    out
}

/// 目的：同一个路径两侧的统一差异（`--- a/path` / `+++ b/path`）；没有 hunk 给空串。
pub fn render_hunks(path: &str, hunks: &[Hunk]) -> String {
    render_hunks_between(&format!("a/{path}"), &format!("b/{path}"), hunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_text_reports_context_remove_and_add_with_stable_positions() {
        let hunks = diff_text("alpha\nbeta\ngamma\n", "alpha\nBETA\ngamma\n");
        assert_eq!(hunks.len(), 1);
        let hunk = &hunks[0];
        assert_eq!(
            (hunk.old_start, hunk.old_len, hunk.new_start, hunk.new_len),
            (1, 3, 1, 3)
        );
        let signs: Vec<DiffSign> = hunk.lines.iter().map(|line| line.sign).collect();
        assert_eq!(
            signs,
            vec![
                DiffSign::Context,
                DiffSign::Remove,
                DiffSign::Add,
                DiffSign::Context
            ]
        );
        assert_eq!(count_changes(&hunks), (1, 1));
        let rendered = render_hunks("a.txt", &hunks);
        assert!(rendered.starts_with("--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@"));
        assert!(rendered.contains("\n-beta\n+BETA\n"));
    }

    #[test]
    fn context_controls_only_context_lines() {
        let old = "a\nb\nc\nd\ne\n";
        let new = "a\nb\nC\nd\ne\n";
        let with = diff_text_with_context(old, new, 3);
        let without = diff_text_with_context(old, new, 0);
        assert_eq!(with.len(), 1);
        assert_eq!(without.len(), 1);
        assert_eq!(with[0].lines.len(), 6, "两行上下文 + 一删一增 + 两行上下文");
        assert_eq!(without[0].lines.len(), 2, "零上下文只有删增两行");
        assert!(
            without[0]
                .lines
                .iter()
                .all(|line| line.sign != DiffSign::Context)
        );
        assert_eq!(with[0].old_start, 1);
        assert_eq!(without[0].old_start, 3, "改动在旧文件第 3 行");
    }

    #[test]
    fn final_newline_is_a_real_difference_and_gets_the_standard_marker() {
        let hunks = diff_text("same\n", "same");
        assert_eq!(count_changes(&hunks), (1, 1));
        let rendered = render_hunks("a.txt", &hunks);
        assert!(rendered.contains("-same"), "{rendered}");
        assert!(rendered.contains("+same"), "{rendered}");
        assert!(rendered.contains("\n\\ No newline at end of file"));
        assert_eq!(diff_text("same", "same"), Vec::new());
        assert_eq!(diff_text_with_context("", "", 3), Vec::new());
    }

    #[test]
    fn empty_side_and_custom_labels_render_like_add_or_delete() {
        let add = diff_text("", "new\n");
        assert_eq!(
            (
                add[0].old_start,
                add[0].old_len,
                add[0].new_start,
                add[0].new_len
            ),
            (0, 0, 1, 1)
        );
        let rendered = render_hunks_between("/dev/null", "b/new.txt", &add);
        assert!(rendered.starts_with("--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,1 @@\n+new"));
        let delete = diff_text("old\n", "");
        assert_eq!(count_changes(&delete), (1, 0));
        assert!(render_hunks_between("a/old.txt", "/dev/null", &delete).contains("-old"));
    }
}
