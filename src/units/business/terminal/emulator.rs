//! 目的：服务端 VT 屏幕模型——alacritty_terminal 的 Term/Grid 无头集成，喂 PTY 字节得栅格快照。
//! 管：vte 解析喂字节、resize、按行列取文本快照与光标；供 TUI 窗格 / 桌面 / 回放（Web 用 xterm.js 自模拟）。
//! 不管：PTY 读写（内核）、会话生命周期（service）、绘制（呈现层）。
//! 联动：service 读线程把输出喂它；TerminalOps.screen 取快照。

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::Config;

/// 目的：栅格尺寸（行列），实现 alacritty 的 Dimensions。
struct Size {
    lines: usize,
    columns: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

/// 目的：无头事件代理——托管终端不需要窗口事件，吞掉（标题/ bell 等暂不上抛）。
#[derive(Clone)]
struct Proxy;

impl EventListener for Proxy {
    fn send_event(&self, _event: Event) {}
}

/// 目的：一帧屏幕快照（文本行 + 光标 + 尺寸）。
#[derive(Debug, Clone)]
pub struct Screen {
    pub lines: Vec<String>,
    pub cursor: (u16, u16),
    pub cols: u16,
    pub rows: u16,
}

/// 目的：一个终端的 VT 屏幕模型。
pub struct Emulator {
    term: Term<Proxy>,
    parser: alacritty_terminal::vte::ansi::Processor,
    lines: usize,
    columns: usize,
}

impl Emulator {
    /// 目的：按初始行列造一个空屏幕模型。
    pub fn new(rows: u16, cols: u16) -> Self {
        let size = Size {
            lines: rows as usize,
            columns: cols as usize,
        };
        let config = Config {
            scrolling_history: 1000,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size, Proxy),
            parser: alacritty_terminal::vte::ansi::Processor::new(),
            lines: rows as usize,
            columns: cols as usize,
        }
    }
    /// 目的：喂一段 PTY 输出字节（vte 解析进栅格）。
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }
    /// 目的：按新行列 resize。
    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.lines = rows as usize;
        self.columns = cols as usize;
        self.term.resize(Size {
            lines: self.lines,
            columns: self.columns,
        });
    }
    /// 目的：取当前可见屏的文本快照与光标。
    pub fn snapshot(&self) -> Screen {
        let grid = self.term.grid();
        let mut rows = vec![vec![' '; self.columns]; self.lines];
        for cell in grid.display_iter() {
            let line = cell.point.line.0;
            let col = cell.point.column.0;
            if line >= 0 && (line as usize) < self.lines && col < self.columns {
                rows[line as usize][col] = cell.c;
            }
        }
        let cur = grid.cursor.point;
        Screen {
            lines: rows
                .iter()
                .map(|r| r.iter().collect::<String>().trim_end().to_string())
                .collect(),
            cursor: (cur.column.0 as u16, cur.line.0 as u16),
            cols: self.columns as u16,
            rows: self.lines as u16,
        }
    }
}
