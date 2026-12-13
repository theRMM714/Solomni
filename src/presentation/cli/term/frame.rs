//! 目的：全屏输入框的帧渲染（Frame）与提示行 / 菜单窗口公式——输入框那一块只在这里画。
//! 管：Frame 的组装（输入框、菜单开窗、提示行、状态行）与字节级渲染（show / erase，测试用）。
//! 不管：终端状态与转录滚动（父模块 `term.rs`）、命令含义与菜单来源（`cli.rs` / `catalog.rs`）。
//! 联动：`term.rs` 的 `tty_ask` 用 `Frame::view` 同步帧；滚动状态由父模块的 `scroll_status` 提供。

use super::*;
#[cfg(test)]
use crossterm::cursor::{MoveDown, MoveToColumn, MoveUp};
pub(crate) struct Frame<'a> {
    pub(super) paint: &'a Paint,
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) label: &'a str,
    pub(super) status: &'a str,
    /// 目的：这条提示符上 Ctrl+C 的含义，决定提示行怎么说、要不要提示「再按一次」。
    pub(super) kind: Quit,
    /// 目的：会话里已经按过一下、正在等第二下：提示行换成确认语。
    pub(super) pressing: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) ascii: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) drawn: bool,
}

impl<'a> Frame<'a> {
    pub(crate) fn new(
        paint: &'a Paint,
        cols: usize,
        rows: usize,
        label: &'a str,
        status: &'a str,
        kind: Quit,
    ) -> Frame<'a> {
        Frame {
            paint,
            cols,
            rows,
            label,
            status,
            kind,
            pressing: false,
            ascii: ascii(),
            drawn: false,
        }
    }

    /// 目的：菜单能占几行：终端行数减去固定五行，再留一行给「还有 N 条」。
    pub(crate) fn menu_room(&self) -> usize {
        self.rows.saturating_sub(FIXED_ROWS + 1)
    }

    /// 目的：输入框这一块要画的全部行（已上色、已补齐到同一宽度）；全屏渲染与测试共用同一份内容。
    /// 返回：行内容、输入行在其中的下标、光标在输入行里的列。
    pub(crate) fn view(
        &self,
        editor: &Editor,
        menu: &[MenuRow],
        sel: usize,
    ) -> (Vec<String>, usize, usize) {
        let paint = self.paint;
        let total = self.cols.saturating_sub(1).max(24);
        let inner = total.saturating_sub(2);
        let label = width::cut(self.label, inner.saturating_sub(4));
        let dash = total.saturating_sub(5 + width::cols(&label));
        let top = format!(
            "{} {}{}",
            paint.paint(Ink::Line, "╭─"),
            paint.paint(Ink::Ice2, &label),
            paint.paint(Ink::Line, &format!(" {}╮", "─".repeat(dash)))
        );
        let area = total.saturating_sub(6);
        let text = width::cut(&editor.line(), area);
        let padn = area.saturating_sub(width::cols(&text));
        let input = format!(
            "{} {}{}{}{}",
            paint.paint(Ink::Line, "│"),
            paint.paint(Ink::Ice, "› "),
            paint.paint(Ink::Fg, &text),
            " ".repeat(padn),
            paint.paint(Ink::Line, " │")
        );
        let bottom = format!(
            "{}{}",
            paint.paint(Ink::Line, "╰"),
            paint.paint(
                Ink::Line,
                &format!("{}╯", "─".repeat(total.saturating_sub(2)))
            )
        );
        let mut rows = vec![top, input, bottom];
        // 菜单就在输入框下沿：选中行冰青加粗，其余暗色；超过一屏就围绕选中项开窗并报剩余条数。
        let (start, end, hidden) = menu_window(menu.len(), sel, self.menu_room());
        let picked = sel.min(menu.len().saturating_sub(1));
        for (i, row) in menu.iter().enumerate().skip(start).take(end - start) {
            let mark = if i == picked { "›" } else { " " };
            let name = width::cut(&row.name, 18);
            let gap = " ".repeat(19usize.saturating_sub(width::cols(&name)));
            let body = format!("{} {}{}{}", mark, name, gap, row.brief);
            let line = format!("  {}", width::cut(&body, total.saturating_sub(3)));
            if i == picked {
                rows.push(paint.bold(Ink::Ice, &line));
            } else {
                rows.push(paint.paint(Ink::Dim, &line));
            }
        }
        // 帧高不能超过窗口：留不出这一行时宁可不报「还有多少条」，也不把输入行顶出屏幕。
        let height = FIXED_ROWS + (end - start);
        if hidden > 0 && height < self.rows {
            let note = format!("  … 还有 {} 条，继续输入缩小范围", hidden);
            rows.push(paint.paint(Ink::Dim, &width::cut(&note, total)));
        }
        let hint = hint_line(self.kind, !menu.is_empty(), self.pressing);
        rows.push(paint.paint(Ink::Dim, &width::cut(&hint, total)));
        // 回看时状态行优先显示滚动位置（含「有新输出」）；回到底部恢复常规状态。
        let status = scroll_status().unwrap_or_else(|| self.status.to_string());
        rows.push(paint.paint(Ink::Dim, &width::cut(&status, total)));
        let head = width::cols(&editor.head()).min(area);
        (rows, 1, (4 + head).min(self.cols.saturating_sub(1)))
    }

    /// 目的：仅测试与旧内联路径：按行写进缓冲（每行先回列首），并定位光标。
    #[cfg(test)]
    pub(crate) fn show(
        &mut self,
        out: &mut impl Write,
        editor: &Editor,
        menu: &[MenuRow],
        sel: usize,
    ) {
        self.erase(out);
        let (rows, _input_row, col) = self.view(editor, menu, sel);
        let last = rows.len().saturating_sub(1);
        for (i, row) in rows.iter().enumerate() {
            let row = if self.ascii { fold(row) } else { row.clone() };
            if i == last {
                let _ = write!(out, "\r{}", row);
            } else {
                let _ = write!(out, "\r{}\n", row);
            }
        }
        let _ = out.flush();
        self.drawn = true;
        let up = last.min(self.rows.saturating_sub(1));
        let _ = execute!(
            out,
            MoveUp(up as u16),
            MoveToColumn(0),
            MoveToColumn(col as u16),
            MoveDown(1)
        );
        let _ = out.flush();
    }

    #[cfg(test)]
    pub(crate) fn erase(&mut self, out: &mut impl Write) {
        if !self.drawn {
            return;
        }
        let _ = execute!(
            out,
            MoveUp(1),
            MoveToColumn(0),
            Clear(ClearType::FromCursorDown)
        );
        self.drawn = false;
    }
}
/// 目的：提示行的完整文案：打字快捷键 + 这条提示符上 Ctrl+C 的含义。
/// 约束：`pressing` 为真时只留确认语——此时用户已经按过一下，最该看见的是「再按一次会怎样」。
pub(crate) fn hint_line(kind: Quit, menu: bool, pressing: bool) -> String {
    if pressing {
        return match kind {
            Quit::Session => "再按一次 Ctrl+C 离开会话（其它键继续）".to_string(),
            _ => "再按一次 Ctrl+C 退出".to_string(),
        };
    }
    let keys = if menu { HINT_MENU } else { HINT };
    let quit = match kind {
        Quit::Ask => "Ctrl+C 取消",
        Quit::Repl => "Ctrl+C 退出",
        Quit::Session => "Ctrl+C 两次离开会话",
    };
    format!("{} · {}", keys, quit)
}

/// 目的：这一次 Ctrl+C 算不算真的离开。
/// 返回：`Session` 要连按两下才认；`armed` 由调用方在别的键上复位（打字就是「我还在」）。
pub(crate) fn press_once(kind: Quit, armed: &mut bool) -> bool {
    if kind != Quit::Session {
        return true;
    }
    if *armed {
        return true;
    }
    *armed = true;
    false
}

/// 目的：菜单的可见窗口：一屏放得下就全画，放不下就以选中项为末行往上取一屏。
/// 参数：`room` 是终端留给菜单的行数（0 表示一行也放不下）。
/// 返回：可见区间与窗口之外的条数。
pub(crate) fn menu_window(len: usize, sel: usize, room: usize) -> (usize, usize, usize) {
    let visible = MENU_ROWS.min(room);
    if len <= visible {
        return (0, len, 0);
    }
    if visible == 0 {
        return (0, 0, len);
    }
    let sel = sel.min(len - 1);
    let start = (sel + 1).saturating_sub(visible);
    (start, start + visible, len - visible)
}
