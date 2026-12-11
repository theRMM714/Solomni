//! 目的：终端 I/O：能力判定、启动页、固定输入框与行读取。
//! 管：TTY 判定、raw mode 开关、帧绘制与擦除、事件到按键的翻译、非交互回退。
//! 不管：配色取值（`theme`）、编辑语义（`input`）、命令含义（`cli.rs`）。
//! 联动：`cli.rs` 取用；`cli/view.rs` 提供启动页文案；`docs/presentation/cli/README.md`

use super::MenuRow;
use super::input::{Editor, Key, Step};
use super::theme::{self, Ink, Level, Paint};
use super::width;
use crossterm::cursor::{MoveDown, MoveToColumn, MoveUp, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::style::ResetColor;
use crossterm::terminal::{self, Clear, ClearType, disable_raw_mode, enable_raw_mode};
use std::cell::RefCell;
use std::io::{self, IsTerminal, Write};

const WORDMARK: [&str; 7] = [
    " ███   ███  █      ███  █   █ █   █ █████",
    "█   █ █   █ █     █   █ ██ ██ ██  █   █  ",
    "█     █   █ █     █   █ █ █ █ █ █ █   █  ",
    " ███  █   █ █     █   █ █   █ █  ██   █  ",
    "    █ █   █ █     █   █ █   █ █   █   █  ",
    "█   █ █   █ █     █   █ █   █ █   █   █  ",
    " ███   ███  █████  ███  █   █ █   █ █████",
];

/// 输入框下方提示行的打字部分；Ctrl+C 的含义随提示符不同，由 `hint_line` 接在后面。
const HINT: &str = "Enter 发送 · Tab 补全 · Esc 清空 · Ctrl+U 清行 · ↑↓ 历史";

/// 命令菜单打开时，↑↓ 与 Esc 的含义变了，提示行跟着换。
const HINT_MENU: &str = "Enter 发送 · Tab 补全选中 · ↑↓ 选择 · Esc 收菜单";

/// 菜单最多画几行；再多就按选中项开窗，并提示还剩多少条。
const MENU_ROWS: usize = 8;

/// 帧里除菜单之外固定占的五行：上边框、输入行、下边框、提示行、状态行。
const FIXED_ROWS: usize = 5;

/// 目的：一次读行的结果：读到一行、输入到尽头（EOF），或用户按了 Ctrl+C。
/// 约束：`Interrupt` 与 `Eof` 必须分开——前者是「这一问我不答了」，后者可能是「没人再答了」（两边的收场完全不同）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Line(String),
    Eof,
    Interrupt,
}

/// 目的：这条提示符上 Ctrl+C 的含义：一问一答按一下放弃、转录中心按一下退产品、会话里要连按两下才离开。
/// 约束：只管提示行文案与按几下才认；认了之后做什么由各调用方决定（会话里「离开」≠「停止」）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quit {
    Ask,
    Repl,
    Session,
}

type Completer = fn(&str) -> Vec<String>;
type MenuSource = fn(&str) -> Vec<MenuRow>;

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static COMPLETER: RefCell<Option<Completer>> = const { RefCell::new(None) };
    static MENU_SOURCE: RefCell<Option<MenuSource>> = const { RefCell::new(None) };
    #[cfg(test)]
    static CAPTURE: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    #[cfg(test)]
    static FEED: RefCell<Option<Vec<Answer>>> = const { RefCell::new(None) };
}

struct Ui {
    paint: Paint,
    tty: bool,
    cols: usize,
    rows: usize,
    status: String,
    ascii: bool,
    anim: bool,
}

/// 目的：初始化终端会话；返回是否交互（否 = 老式逐行输入，输出保持机器可解析）。
/// 参数：`plain` 强制纯文本；`anim` 为假时生成态只画静态帧。
pub(super) fn init(plain: bool, anim: bool) -> bool {
    let tty = !plain && io::stdout().is_terminal() && io::stdin().is_terminal();
    let paint = Paint::new(Level::detect(plain || !tty));
    let ascii = std::env::var("TERM").map(|t| t == "dumb").unwrap_or(false);
    let (cols, rows) = term_size();
    UI.with(|cell| {
        *cell.borrow_mut() = Some(Ui {
            paint,
            tty,
            cols,
            rows,
            status: String::new(),
            ascii,
            anim,
        });
    });
    if tty {
        install_panic_restore();
    }
    tty
}

/// 目的：终端几何（列 × 行）；读不到的按 80×24，读到病态值按最小可用尺寸抬起。
fn term_size() -> (usize, usize) {
    let (cols, rows) = terminal::size().unwrap_or((80, 24));
    fit(cols as usize, rows as usize)
}

/// 目的：把终端尺寸夹到最小可用：帧的固定五行放得下，宽度至少够画一条边框。
fn fit(cols: usize, rows: usize) -> (usize, usize) {
    (cols.max(24), rows.max(FIXED_ROWS))
}

/// 目的：画提示符之前对一次真实尺寸：上一轮工作期间的 resize 不该让第一帧按旧宽度画出来再折行。
fn refresh_geometry() {
    if let Ok((cols, rows)) = terminal::size() {
        resize(cols as usize, rows as usize);
    }
}

/// 目的：尺寸变了就地记账：进行中的帧、下一次提示符与对话框都按新几何排版。
fn resize(cols: usize, rows: usize) {
    let (cols, rows) = fit(cols, rows);
    UI.with(|cell| {
        if let Some(ui) = cell.borrow_mut().as_mut() {
            ui.cols = cols;
            ui.rows = rows;
        }
    });
}

fn current() -> (Paint, bool, usize, usize) {
    UI.with(|cell| match cell.borrow().as_ref() {
        Some(ui) => (ui.paint, ui.tty, ui.cols, ui.rows),
        None => (Paint::new(Level::None), false, 80, 24),
    })
}

/// 目的：换状态行文字（启动事实在进入主循环前定下来，之后每次重绘都带同一份）。
pub(super) fn status(text: &str) {
    UI.with(|cell| {
        if let Some(ui) = cell.borrow_mut().as_mut() {
            ui.status = text.to_string();
        }
    });
}

fn status_text() -> String {
    UI.with(|cell| match cell.borrow().as_ref() {
        Some(ui) => ui.status.clone(),
        None => String::new(),
    })
}

/// 目的：给一段文字上色（供启动页事实与状态行拼接）。
pub(super) fn ink(ink: Ink, text: &str) -> String {
    current().0.paint(ink, text)
}

/// 目的：加粗上色（标题与关键字段）。
pub(super) fn bold(ink: Ink, text: &str) -> String {
    current().0.bold(ink, text)
}

/// 目的：往转录区打一行（不留在固定帧里，随输出滚上去）。
pub(super) fn line(text: &str) {
    emit(text);
}

/// 目的：登记 Tab 补全的候选来源：命令表由 `cli.rs` 注入，终端层不认识任何命令。
pub(super) fn set_completer(f: Completer) {
    COMPLETER.with(|cell| *cell.borrow_mut() = Some(f));
}

/// 目的：登记命令菜单的来源（同样是 `cli.rs` 注入）：终端层只按前缀要行，不解释命令。
pub(super) fn set_menu(f: MenuSource) {
    MENU_SOURCE.with(|cell| *cell.borrow_mut() = Some(f));
}

/// 目的：是否交互终端：只有交互模式才用富渲染与活状态行，非 TTY 保持逐行原样。
pub(super) fn tty() -> bool {
    current().1
}

/// 目的：现在能不能就地提问：交互终端，或测试已经喂了脚本（喂入先于 stdin）。
/// 约束：真实管道 / 脚本不弹提示，免得把下一行输入吃掉；测试靠喂脚本覆盖同一条交互分支。
pub(super) fn can_prompt() -> bool {
    tty() || scripted()
}

#[cfg(test)]
fn scripted() -> bool {
    FEED.with(|cell| cell.borrow().is_some())
}

#[cfg(not(test))]
fn scripted() -> bool {
    false
}

/// 目的：当前终端列数（对话框与折行按它排版）；读不到时按 80 列。
pub(super) fn cols() -> usize {
    current().2
}

/// 目的：终端是不是 `TERM=dumb`：是则所有画框字形退回 ASCII。
fn ascii() -> bool {
    UI.with(|cell| cell.borrow().as_ref().map(|ui| ui.ascii).unwrap_or(false))
}

/// 目的：生成态是否允许动画（`--no-anim` 与降级时为假，spinner 停在静态帧）。
pub(super) fn anim() -> bool {
    UI.with(|cell| cell.borrow().as_ref().map(|ui| ui.anim).unwrap_or(false))
}

/// 目的：把画框与状态字形退回纯 ASCII：`TERM=dumb` 下整屏仍然可读。
fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘' => '+',
            '─' | '━' => '-',
            '│' | '┃' => '|',
            '●' | '◆' | '◈' => '*',
            '✓' => 'v',
            '✗' | '✘' => 'x',
            '›' => '>',
            '↑' => '^',
            '↓' => 'v',
            '→' => '>',
            '←' => '<',
            '⏺' => 'o',
            '·' => '-',
            '█' => '#',
            '⠋' | '⠙' | '⠹' | '⠸' | '⠼' | '⠴' | '⠦' | '⠧' | '⠇' | '⠏' | '⠿' => {
                '|'
            }
            _ => c,
        })
        .collect()
}

/// 目的：按当前终端能力写出一行：`TERM=dumb` 时先折成 ASCII。
fn emit(text: &str) {
    if ascii() {
        say(&fold(text));
    } else {
        say(text);
    }
}

/// 目的：往转录区写一行；生产路径与 `println!` 等价，测试里由 `capture` 收进内存。
pub(super) fn say(text: &str) {
    #[cfg(test)]
    if CAPTURE.with(|cell| cell.borrow().is_some()) {
        CAPTURE.with(|cell| {
            if let Some(lines) = cell.borrow_mut().as_mut() {
                lines.push(text.to_string());
            }
        });
        return;
    }
    println!("{}", text);
}

/// 目的：仅测试：把 `say` 的输出收起来，返回闭包结果与逐行文本。
#[cfg(test)]
pub(super) fn capture<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    CAPTURE.with(|cell| *cell.borrow_mut() = Some(Vec::new()));
    let value = f();
    let lines = CAPTURE.with(|cell| cell.borrow_mut().take().unwrap_or_default());
    (value, lines)
}

/// 目的：仅测试：按脚本喂输入行，ask 按顺序取走（取完之后回退到真实 stdin 的 EOF）。
#[cfg(test)]
pub(super) fn feed(lines: &[&str]) {
    feed_answers(
        lines
            .iter()
            .map(|s| Answer::Line(s.to_string()))
            .collect::<Vec<_>>(),
    );
}

/// 目的：仅测试：按脚本喂「答案」（含 Ctrl+C 与 EOF），用来钉住按键之外的收场分支。
#[cfg(test)]
pub(super) fn feed_answers(answers: Vec<Answer>) {
    FEED.with(|cell| {
        *cell.borrow_mut() = Some(answers);
    });
}

#[cfg(test)]
fn feed_next() -> Option<Answer> {
    FEED.with(|cell| {
        let mut queue = cell.borrow_mut();
        let queue = queue.as_mut()?;
        if queue.is_empty() {
            return None;
        }
        Some(queue.remove(0))
    })
}

/// 目的：仅测试：装一套确定的终端能力，免得断言随运行环境漂移。
#[cfg(test)]
pub(super) fn test_ui(tty: bool, cols: usize, rows: usize, ascii: bool, anim: bool, level: Level) {
    UI.with(|cell| {
        *cell.borrow_mut() = Some(Ui {
            paint: Paint::new(level),
            tty,
            cols,
            rows,
            status: String::new(),
            ascii,
            anim,
        });
    });
}

/// 目的：仅测试：卸掉终端能力，回到未初始化状态。
#[cfg(test)]
pub(super) fn reset_ui() {
    UI.with(|cell| *cell.borrow_mut() = None);
}

/// 目的：仅测试：读回状态行文字，验证 `status` 写进了同一份帧状态。
#[cfg(test)]
pub(super) fn status_snapshot() -> String {
    status_text()
}

/// 目的：一行原地位刷新的活状态（生成中的 spinner 与耗时）：不占转录区，事件落地前由调用方清掉。
pub(super) fn live(text: &str) {
    let (paint, tty, cols, _) = current();
    if !tty {
        return;
    }
    let text = if ascii() {
        fold(text)
    } else {
        text.to_string()
    };
    let body = paint.paint(Ink::Dim, &width::cut(&text, cols.saturating_sub(1)));
    let mut out = io::stdout();
    let _ = write!(out, "\r\x1b[2K{}", body);
    let _ = out.flush();
}

/// 目的：清掉活状态行（事件要落到转录区之前调用；没有活状态行时无害）。
pub(super) fn live_clear() {
    let (_, tty, _, _) = current();
    if !tty {
        return;
    }
    let mut out = io::stdout();
    let _ = write!(out, "\r\x1b[2K");
    let _ = out.flush();
}

fn install_panic_restore() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), Show, ResetColor);
            prev(info);
        }));
    });
}

/// 目的：启动页：冰青字标 + 副行 + 事实行，一次性打进转录区（之后不再重绘）。
pub(super) fn banner(tagline: &str, facts: &[String]) {
    let (paint, tty, cols, _) = current();
    let dumb = ascii();
    say("");
    if tty && dumb {
        emit(&paint.bold(Ink::Ice, "SOLOMNI"));
    } else if tty && cols >= 46 {
        for (row, art) in WORDMARK.iter().enumerate() {
            emit(&paint.rgb(theme::wordmark_rgb(row), art));
        }
    } else if tty {
        emit(&paint.bold(Ink::Ice, "SOLOMNI"));
    }
    emit(&paint.paint(Ink::Dim, tagline));
    if !facts.is_empty() {
        let sep = paint.paint(Ink::Line, "  ·  ");
        emit(&facts.join(&sep));
    }
    if tty {
        let note = if dumb {
            Some("配色：ASCII 档（TERM=dumb：无颜色、无画框字符）")
        } else {
            match paint.level() {
                Level::True => None,
                Level::Ansi256 => Some("配色：256 色档（真彩终端会显示冰青渐变）"),
                Level::Ansi16 => Some("配色：16 色档（真彩终端会显示冰青渐变）"),
                Level::None => Some("配色：无色档（NO_COLOR 或 --plain 时如此）"),
            }
        };
        if let Some(note) = note {
            emit(&paint.paint(Ink::Dim, note));
        }
    }
    say("");
}

/// 目的：读一行输入；交互模式下用固定输入框，非交互模式保持逐行回退（机器可解析）。
/// 参数：`kind` 决定 Ctrl+C 在这条提示符上**按几下**才算数（一问一答一下、会话里两下）。
/// 约束：用例可以用 feed 脚本化喂输入（先于 stdin），主循环的分发因此能被真跑一遍。
pub(super) fn ask(label: &str) -> Answer {
    read_line(label, Quit::Ask)
}

/// 目的：转录中心主提示的读行：`/` 起头时在输入框下列出匹配命令（其它提示不弹菜单）。
pub(super) fn ask_command(label: &str) -> Answer {
    read_line(label, Quit::Repl)
}

/// 目的：会话提示符的读行：Ctrl+C 要连按两下才认（会话还在后台跑，手滑不该把输入框关掉）。
pub(super) fn ask_session(label: &str) -> Answer {
    read_line(label, Quit::Session)
}

fn read_line(label: &str, kind: Quit) -> Answer {
    // 输入框一开就丢掉工作期留下的那一下：那不是冲着这条提示符来的。
    crate::presentation::signal::clear();
    #[cfg(test)]
    if let Some(answer) = feed_next() {
        return answer;
    }
    let (paint, tty, _, _) = current();
    if !tty {
        return plain_ask(label);
    }
    refresh_geometry();
    let (_, _, cols, rows) = current();
    tty_ask(&paint, cols, rows, label, &status_text(), kind)
}

fn plain_ask(label: &str) -> Answer {
    print!("{} ", label);
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => Answer::Eof,
        Ok(_) => Answer::Line(line.trim().to_string()),
    }
}

fn tty_ask(
    paint: &Paint,
    cols: usize,
    rows: usize,
    label: &str,
    status: &str,
    kind: Quit,
) -> Answer {
    if enable_raw_mode().is_err() {
        return plain_ask(label);
    }
    let with_menu = kind == Quit::Repl;
    let mut out = io::stdout();
    let _ = execute!(out, Show);
    let mut frame = Frame::new(paint, cols, rows, label, status, kind);
    let mut editor = Editor::new();
    let mut menu: Vec<MenuRow> = Vec::new();
    let mut sel = 0usize;
    // Ctrl+C 的第一下：会话里只记着、不认（别的键会把它复位）。
    let mut armed = false;
    // 上一帧菜单是按哪一行文字算出来的：只有文字变了才重算，否则 ↑↓ 的选择会被打回第一行。
    let mut asked = String::new();
    frame.show(&mut out, &editor, &menu, sel);
    let answer = loop {
        let ev = match event::read() {
            Ok(e) => e,
            Err(_) => break Answer::Eof,
        };
        let step = match ev {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let Some(key) = translate(key) else {
                    continue;
                };
                if key == Key::Interrupt {
                    if press_once(kind, &mut armed) {
                        break Answer::Interrupt;
                    }
                    // 第一下：只把提示行换成「再按一次」，输入框照旧能用。
                    frame.pressing = true;
                    frame.show(&mut out, &editor, &menu, sel);
                    continue;
                }
                if armed {
                    armed = false;
                    frame.pressing = false;
                }
                if menu.is_empty() {
                    match key {
                        Key::Tab => {
                            complete(&mut editor);
                            Step::Edit
                        }
                        other => editor.key(other),
                    }
                } else {
                    // 菜单打开时 ↑↓ 选行、Tab 接受高亮项、Esc 先收菜单；其它键照常编进输入框。
                    match key {
                        Key::Up => {
                            sel = sel.saturating_sub(1);
                            Step::Edit
                        }
                        Key::Down => {
                            sel = (sel + 1).min(menu.len() - 1);
                            Step::Edit
                        }
                        Key::Escape => {
                            menu.clear();
                            sel = 0;
                            Step::Edit
                        }
                        Key::Tab => {
                            let pick = menu[sel].name.clone();
                            editor.complete(&[pick]);
                            Step::Edit
                        }
                        other => editor.key(other),
                    }
                }
            }
            Event::Paste(text) => editor.key(Key::Paste(text)),
            Event::Resize(w, h) => {
                resize(w as usize, h as usize);
                let (_, _, cols, rows) = current();
                frame.cols = cols;
                frame.rows = rows;
                Step::Edit
            }
            _ => continue,
        };
        match step {
            Step::Edit => {
                if with_menu {
                    let line = editor.line();
                    if line != asked {
                        menu = command_menu(&line);
                        sel = 0;
                        asked = line;
                    }
                    if sel >= menu.len() {
                        sel = 0;
                    }
                }
                frame.show(&mut out, &editor, &menu, sel);
            }
            Step::Cancel => {
                editor.clear();
                menu.clear();
                sel = 0;
                asked.clear();
                frame.show(&mut out, &editor, &menu, sel);
            }
            Step::Submit => break Answer::Line(editor.commit()),
            Step::Interrupt => break Answer::Interrupt,
        }
    };
    frame.erase(&mut out);
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), Show, ResetColor);
    if let Answer::Line(text) = &answer {
        let echo = format!(
            "{} {}",
            paint.paint(Ink::Ice, "›"),
            paint.paint(Ink::Fg, text)
        );
        emit(&echo);
    }
    answer
}

fn complete(editor: &mut Editor) {
    let line = editor.line();
    if line.contains(' ') {
        return;
    }
    let cands = COMPLETER.with(|cell| match &*cell.borrow() {
        Some(f) => f(&line),
        None => Vec::new(),
    });
    editor.complete(&cands);
}

/// 目的：按当前整行问菜单来源；没有来源时为空（非主提示，或还没注入命令表）。
fn command_menu(line: &str) -> Vec<MenuRow> {
    MENU_SOURCE.with(|cell| match &*cell.borrow() {
        Some(f) => f(line),
        None => Vec::new(),
    })
}

fn translate(key: KeyEvent) -> Option<Key> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('c') if ctrl => Some(Key::Interrupt),
        KeyCode::Char('u') if ctrl => Some(Key::KillLine),
        KeyCode::Char('a') if ctrl => Some(Key::Home),
        KeyCode::Char('e') if ctrl => Some(Key::End),
        KeyCode::Char(c) => Some(Key::Char(c)),
        KeyCode::Backspace => Some(Key::Backspace),
        KeyCode::Delete => Some(Key::Delete),
        KeyCode::Left => Some(Key::Left),
        KeyCode::Right => Some(Key::Right),
        KeyCode::Home => Some(Key::Home),
        KeyCode::End => Some(Key::End),
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Tab => Some(Key::Tab),
        KeyCode::Esc => Some(Key::Escape),
        _ => None,
    }
}

struct Frame<'a> {
    paint: &'a Paint,
    cols: usize,
    rows: usize,
    label: &'a str,
    status: &'a str,
    /// 这条提示符上 Ctrl+C 的含义：决定提示行怎么说、要不要提示「再按一次」。
    kind: Quit,
    /// 会话里已经按过一下、正在等第二下：提示行换成确认语。
    pressing: bool,
    ascii: bool,
    drawn: bool,
}

impl<'a> Frame<'a> {
    fn new(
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
    fn menu_room(&self) -> usize {
        self.rows.saturating_sub(FIXED_ROWS + 1)
    }

    fn write_line(&self, out: &mut impl Write, line: String) {
        let line = if self.ascii { fold(&line) } else { line };
        // 每行先回列首：raw mode 下 Unix 的 LF 不回车（cfmakeraw 关 OPOST），Windows 控制台才会补 CRLF。
        let _ = write!(out, "\r{}\n", line);
    }

    fn erase(&mut self, out: &mut impl Write) {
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

    fn show(&mut self, out: &mut impl Write, editor: &Editor, menu: &[MenuRow], sel: usize) {
        self.erase(out);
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
        self.write_line(out, top);
        self.write_line(
            out,
            format!(
                "{} {}{}{}{}",
                paint.paint(Ink::Line, "│"),
                paint.paint(Ink::Ice, "› "),
                paint.paint(Ink::Fg, &text),
                " ".repeat(padn),
                paint.paint(Ink::Line, " │")
            ),
        );
        self.write_line(
            out,
            format!(
                "{}{}",
                paint.paint(Ink::Line, "╰"),
                paint.paint(
                    Ink::Line,
                    &format!("{}╯", "─".repeat(total.saturating_sub(2)))
                )
            ),
        );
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
                self.write_line(out, paint.bold(Ink::Ice, &line));
            } else {
                self.write_line(out, paint.paint(Ink::Dim, &line));
            }
        }
        // 帧高不能超过窗口：留不出这一行时宁可不报「还有多少条」，也不把输入行顶出屏幕。
        let mut height = FIXED_ROWS + (end - start);
        if hidden > 0 && height < self.rows {
            let note = format!("  … 还有 {} 条，继续输入缩小范围", hidden);
            self.write_line(out, paint.paint(Ink::Dim, &width::cut(&note, total)));
            height += 1;
        }
        let hint = hint_line(self.kind, !menu.is_empty(), self.pressing);
        self.write_line(out, paint.paint(Ink::Dim, &width::cut(&hint, total)));
        let status = paint.paint(Ink::Dim, &width::cut(self.status, total));
        let status = if self.ascii { fold(&status) } else { status };
        let _ = write!(out, "\r{}", status);
        let _ = out.flush();
        self.drawn = true;
        let head = width::cols(&editor.head()).min(area);
        let up = height.saturating_sub(1).min(self.rows.saturating_sub(1));
        let col = (4 + head).min(self.cols.saturating_sub(1));
        let _ = execute!(
            out,
            MoveUp(up as u16),
            MoveToColumn(0),
            MoveToColumn(col as u16),
            MoveDown(1)
        );
        let _ = out.flush();
    }
}

/// 目的：提示行的完整文案：打字快捷键 + 这条提示符上 Ctrl+C 的含义。
/// 约束：`pressing` 为真时只留确认语——此时用户已经按过一下，最该看见的是「再按一次会怎样」。
fn hint_line(kind: Quit, menu: bool, pressing: bool) -> String {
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
fn press_once(kind: Quit, armed: &mut bool) -> bool {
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
fn menu_window(len: usize, sel: usize, room: usize) -> (usize, usize, usize) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：把帧的输出按行切开并去掉行首回车——每行都先回列首是本模块的硬约束，缺一个就断言失败。
    fn frame_lines(text: &str) -> Vec<String> {
        text.split('\n')
            .map(|seg| {
                seg.strip_prefix('\r')
                    .unwrap_or_else(|| panic!("帧的每一行都必须先回列首：{seg:?}"))
                    .to_string()
            })
            .collect()
    }

    /// 帧的每一行都先回列首再写正文：POSIX 终端的 LF 只下移，靠它会让每行右移一格（Windows 控制台补 CRLF 掩盖了这件事）。
    #[test]
    fn every_frame_line_returns_to_column_zero() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame::new(&paint, 60, 24, "转录中心", "● 就绪", Quit::Ask);
        let editor = Editor::new();
        let menu = vec![MenuRow {
            name: "/web".to_string(),
            brief: "转入 Web 转录中心".to_string(),
        }];
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &menu, 0);
        let text = String::from_utf8(buf).expect("utf8");
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines.len(), 6, "六行帧（含菜单）加不换行的状态行");
        for (i, line) in lines.iter().enumerate() {
            assert!(line.starts_with('\r'), "第 {i} 行没有先回列首：{line:?}");
        }
    }

    /// 帧不能高过窗口：放不下时先砍菜单，输入行必须留在屏上（否则用户看不见自己在打什么）。
    #[test]
    fn frame_never_grows_taller_than_the_window() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame::new(&paint, 80, 10, "转录中心", "● 就绪", Quit::Ask);
        let editor = Editor::new();
        let menu: Vec<MenuRow> = (0..12)
            .map(|i| MenuRow {
                name: format!("/c{}", i),
                brief: "说明".to_string(),
            })
            .collect();
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &menu, 0);
        let text = String::from_utf8(buf).expect("utf8");
        let lines = frame_lines(&text);
        assert!(
            lines.len() <= 10,
            "十行窗口里帧不能超过十行：{}",
            lines.len()
        );
        assert!(lines[0].contains("转录中心"), "上边框仍在第一行");
        assert!(lines[1].contains("› "), "输入行还在上边框下面");
        assert!(lines.iter().any(|l| l.contains("Enter 发送")), "提示行仍在");
    }

    /// 终端越矮，菜单开窗越少：一行都留不出时连菜单带提示都让位给输入框。
    #[test]
    fn menu_window_shrinks_with_the_room_left() {
        assert_eq!(menu_window(0, 0, 8), (0, 0, 0));
        assert_eq!(menu_window(3, 0, 8), (0, 3, 0), "放得下就全画");
        assert_eq!(
            menu_window(12, 11, 3),
            (9, 12, 9),
            "只剩三行就画选中项往上三行"
        );
        assert_eq!(menu_window(12, 11, 0), (0, 0, 12), "一行不留就全收起来");
    }

    /// 尺寸变了就地记账：下一次提示符与对话框都按新几何排版，不再用启动时的宽度。
    #[test]
    fn resize_records_the_new_terminal_geometry() {
        test_ui(true, 100, 30, false, true, Level::True);
        resize(60, 20);
        assert_eq!(current().2, 60, "列数跟着 resize 走");
        assert_eq!(current().3, 20, "行数跟着 resize 走");
        resize(10, 2);
        assert_eq!(current().2, 24, "宽度有下限");
        assert_eq!(current().3, FIXED_ROWS, "行数有下限");
        reset_ui();
    }

    #[test]
    fn frame_keeps_one_width_for_every_line() {
        let paint = Paint::new(Level::None);
        let status = "● 就绪 · 模型 deepseek-flash · 档位 host";
        let mut frame = Frame::new(&paint, 80, 24, "转录中心", status, Quit::Ask);
        let mut editor = Editor::new();
        for c in "把 CLI 前端重做一下".chars() {
            editor.key(Key::Char(c));
        }
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &[], 0);
        let text = String::from_utf8(buf).expect("utf8");
        let lines = frame_lines(&text);
        assert_eq!(lines.len(), 5);
        let total = 80usize.saturating_sub(1);
        assert_eq!(width::cols(&lines[0]), total, "上边框与正文同宽");
        assert_eq!(width::cols(&lines[2]), total, "下边框与正文同宽");
        assert!(
            lines[1].contains("把 CLI 前端重做一下"),
            "输入框里是正在编辑的这一行"
        );
        assert!(width::cols(&lines[1]) >= total - 6, "输入行按宽度补齐");
        assert!(lines[3].contains("Enter 发送"), "快捷键提示行");
        assert!(width::cols(&lines[3]) <= total);
        assert!(lines[4].contains("就绪"), "状态行跟着输入框走");
    }

    #[test]
    fn ascii_fold_replaces_box_and_status_glyphs() {
        let folded = fold("╭─╮│✓✗●·›⏺");
        assert_eq!(folded, "+-+|vx*->o");
        assert!(folded.is_ascii());
    }

    #[test]
    fn ascii_frame_stays_ascii() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame {
            paint: &paint,
            cols: 40,
            rows: 24,
            label: "转录中心",
            status: "● 就绪 · 模型 deepseek-flash",
            kind: Quit::Ask,
            pressing: false,
            ascii: true,
            drawn: false,
        };
        let editor = Editor::new();
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &[], 0);
        let text = String::from_utf8(buf).expect("utf8");
        for glyph in ["╭", "─", "│", "›", "●", "·", "↑", "↓"] {
            assert!(!text.contains(glyph), "TERM=dumb 下不出现画框字形：{glyph}");
        }
        let lines = frame_lines(&text);
        assert_eq!(lines.len(), 5);
        assert!(lines[0].starts_with("+-"), "上边框退回 +-");
        assert!(lines[1].contains("> "), "输入提示退回 >");
    }

    #[test]
    fn long_label_is_cut_not_wrapped() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame::new(
            &paint,
            40,
            24,
            "选哪一项（序号 / 选项 id；回车 = 先不答）",
            "",
            Quit::Ask,
        );
        let editor = Editor::new();
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &[], 0);
        let text = String::from_utf8(buf).expect("utf8");
        let lines = frame_lines(&text);
        assert_eq!(width::cols(&lines[0]), 39, "窄终端里标签被截断，框不换行");
    }

    /// 菜单画在输入框下沿：每行写法 + 说明，选中行带 `›`；帧高随菜单行数长，光标仍然回到输入行。
    #[test]
    fn frame_draws_the_command_menu_under_the_box() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame::new(&paint, 80, 24, "转录中心", "● 就绪", Quit::Ask);
        let editor = Editor::new();
        let menu = vec![
            MenuRow {
                name: "/web".to_string(),
                brief: "转入 Web 转录中心".to_string(),
            },
            MenuRow {
                name: "/help".to_string(),
                brief: "命令手册与旗语规范".to_string(),
            },
        ];
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &menu, 1);
        let text = String::from_utf8(buf).expect("utf8");
        let lines = frame_lines(&text);
        assert!(lines[3].contains("/web"), "菜单紧跟下边框");
        assert!(lines[3].contains("转入 Web"), "行内带一句说明");
        assert!(lines[4].contains("› /help"), "选中行带游标");
        assert!(lines[5].contains("Esc 收菜单"), "菜单打开时提示行换说法");
        assert!(text.contains("\x1b[6A"), "七行帧从状态行上移六行回到顶边");
    }

    /// 一屏放不下时围绕选中项开窗，并报出窗口外还剩几条。
    #[test]
    fn menu_window_keeps_the_selected_row_visible() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame::new(&paint, 80, 24, "转录中心", "", Quit::Ask);
        let editor = Editor::new();
        let menu: Vec<MenuRow> = (0..12)
            .map(|i| MenuRow {
                name: format!("/c{}", i),
                brief: "说明".to_string(),
            })
            .collect();
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &menu, 11);
        let text = String::from_utf8(buf).expect("utf8");
        assert!(text.contains("› /c11"), "选中项留在窗口里");
        assert!(text.contains("/c4"), "窗口从选中项往上取满一屏");
        assert!(!text.contains("/c3"), "更早的行不画");
        assert!(text.contains("还有 4 条"), "窗口外还有四条时提示");
        assert!(
            text.contains("\x1b[13A"),
            "八行菜单加一行提示，从状态行上移十三行"
        );
    }

    #[test]
    fn say_prints_without_capture() {
        say("直接打印的一行");
        assert!(capture(|| ()).1.is_empty(), "capture 关闭后不收集旧行");
    }

    #[test]
    fn status_ink_and_line_use_current_ui() {
        test_ui(true, 80, 24, false, true, Level::True);
        status("● 就绪 · 模型 m");
        assert!(status_snapshot().contains("就绪"));
        assert!(ink(Ink::Ice, "冰青").contains("冰青"));
        assert!(bold(Ink::Fg2, "加粗").contains("加粗"));
        assert!(tty());
        assert_eq!(cols(), 80);
        assert!(anim());
        let (_, lines) = capture(|| line("转录一行"));
        assert_eq!(lines, vec!["转录一行".to_string()]);
        reset_ui();
        assert!(!tty());
        assert_eq!(cols(), 80);
        assert!(!anim());
        assert!(status_snapshot().is_empty());
    }

    #[test]
    fn init_falls_back_to_plain_outside_a_terminal() {
        assert!(!init(true, false));
        assert!(!tty());
        assert!(!init(false, true));
        assert!(!tty(), "测试进程的 stdout 不是终端，没有交互模式");
        assert!(anim());
    }

    #[test]
    fn banner_draws_wordmark_only_on_wide_color_terminals() {
        let facts = vec!["工具链 cargo".to_string(), "模型 m".to_string()];
        test_ui(true, 80, 24, false, true, Level::True);
        let (_, lines) = capture(|| banner("转录中心 v0.1.0", &facts));
        assert_eq!(
            lines.iter().filter(|l| l.contains('█')).count(),
            7,
            "七行像素字标"
        );
        assert!(lines.iter().any(|l| l.contains("转录中心")));
        assert!(lines.iter().any(|l| l.contains("工具链 cargo")));
        assert!(
            !lines.iter().any(|l| l.contains("配色：")),
            "真彩档不提示降级"
        );

        test_ui(true, 80, 24, true, false, Level::None);
        let (_, lines) = capture(|| banner("副行", &[]));
        assert!(lines.iter().any(|l| l.contains("SOLOMNI")));
        assert!(lines.iter().any(|l| l.contains("配色：ASCII 档")));
        assert!(
            !lines.iter().any(|l| l.contains("  ·  ")),
            "事实为空时不写分隔"
        );

        test_ui(true, 40, 24, false, true, Level::Ansi256);
        let (_, lines) = capture(|| banner("副行", &[]));
        assert!(lines.iter().any(|l| l.contains("SOLOMNI")));
        assert!(lines.iter().any(|l| l.contains("配色：256 色档")));

        test_ui(true, 40, 24, false, true, Level::Ansi16);
        let (_, lines) = capture(|| banner("副行", &[]));
        assert!(lines.iter().any(|l| l.contains("配色：16 色档")));

        test_ui(true, 40, 24, false, true, Level::None);
        let (_, lines) = capture(|| banner("副行", &[]));
        assert!(lines.iter().any(|l| l.contains("配色：无色档")));

        test_ui(false, 80, 24, false, true, Level::None);
        let (_, lines) = capture(|| banner("副行", &[]));
        assert!(!lines.iter().any(|l| l.contains('█')), "非 TTY 不画字标");
        assert!(!lines.iter().any(|l| l.contains("配色：")));
        reset_ui();
    }

    #[test]
    fn live_lines_are_skipped_off_terminal_and_folded_on_ascii() {
        live("没有终端时什么也不写");
        live_clear();
        test_ui(true, 24, 24, true, false, Level::None);
        live("生成中 · 12s");
        live_clear();
        test_ui(true, 24, 24, false, true, Level::True);
        live("生成中 · 12s");
        live_clear();
        assert_eq!(fold("⠹ ●"), "| *", "ASCII 档下 spinner 与状态点也能读");
        reset_ui();
    }

    #[test]
    fn translate_covers_every_key() {
        let ctrl = KeyModifiers::CONTROL;
        let cases = [
            (KeyCode::Char('c'), ctrl, Some(Key::Interrupt)),
            (KeyCode::Char('u'), ctrl, Some(Key::KillLine)),
            (KeyCode::Char('a'), ctrl, Some(Key::Home)),
            (KeyCode::Char('e'), ctrl, Some(Key::End)),
            (KeyCode::Char('x'), KeyModifiers::NONE, Some(Key::Char('x'))),
            (KeyCode::Backspace, KeyModifiers::NONE, Some(Key::Backspace)),
            (KeyCode::Delete, KeyModifiers::NONE, Some(Key::Delete)),
            (KeyCode::Left, KeyModifiers::NONE, Some(Key::Left)),
            (KeyCode::Right, KeyModifiers::NONE, Some(Key::Right)),
            (KeyCode::Home, KeyModifiers::NONE, Some(Key::Home)),
            (KeyCode::End, KeyModifiers::NONE, Some(Key::End)),
            (KeyCode::Up, KeyModifiers::NONE, Some(Key::Up)),
            (KeyCode::Down, KeyModifiers::NONE, Some(Key::Down)),
            (KeyCode::Enter, KeyModifiers::NONE, Some(Key::Enter)),
            (KeyCode::Tab, KeyModifiers::NONE, Some(Key::Tab)),
            (KeyCode::Esc, KeyModifiers::NONE, Some(Key::Escape)),
            (KeyCode::F(1), KeyModifiers::NONE, None),
        ];
        for (code, mods, want) in cases {
            assert_eq!(translate(KeyEvent::new(code, mods)), want, "{code:?}");
        }
    }

    #[test]
    fn tab_completion_only_when_a_word_is_being_typed() {
        let mut editor = Editor::new();
        for c in "he".chars() {
            editor.key(Key::Char(c));
        }
        COMPLETER.with(|cell| {
            *cell.borrow_mut() = Some(|line: &str| {
                ["help", "hello"]
                    .iter()
                    .filter(|c| c.starts_with(line))
                    .map(|c| c.to_string())
                    .collect()
            })
        });
        complete(&mut editor);
        assert_eq!(editor.line(), "hel", "公共前缀补到只剩一个分叉点");

        let mut spaced = Editor::new();
        for c in "help me".chars() {
            spaced.key(Key::Char(c));
        }
        complete(&mut spaced);
        assert_eq!(spaced.line(), "help me");

        COMPLETER.with(|cell| *cell.borrow_mut() = None);
        let mut blank = Editor::new();
        complete(&mut blank);
        assert!(blank.line().is_empty());
    }

    #[test]
    fn repeated_show_erases_the_previous_frame() {
        let paint = Paint::new(Level::None);
        let mut frame = Frame::new(&paint, 60, 24, "转录中心", "● 就绪", Quit::Ask);
        let editor = Editor::new();
        let mut buf: Vec<u8> = Vec::new();
        frame.show(&mut buf, &editor, &[], 0);
        let first = buf.len();
        frame.show(&mut buf, &editor, &[], 0);
        let text = String::from_utf8(buf).expect("utf8");
        assert!(text[first..].contains("\u{1b}[1A"), "第二次先上移擦掉旧帧");
        assert_eq!(
            text.matches("Enter 发送").count(),
            2,
            "两帧都完整写过（旧帧先被擦掉再重画）"
        );
    }

    #[test]
    fn a_single_press_leaves_a_one_shot_prompt() {
        let mut armed = false;
        assert!(press_once(Quit::Ask, &mut armed), "一问一答按一下就算数");
        assert!(!armed, "一问一答不留记忆");
        let mut armed = false;
        assert!(press_once(Quit::Repl, &mut armed), "转录中心按一下退产品");
    }

    #[test]
    fn a_session_needs_two_presses() {
        let mut armed = false;
        assert!(!press_once(Quit::Session, &mut armed), "会话里第一下只记着");
        assert!(armed);
        assert!(press_once(Quit::Session, &mut armed), "第二下才离开");
    }

    #[test]
    fn other_keys_disarm_the_pending_press() {
        let mut armed = false;
        assert!(!press_once(Quit::Session, &mut armed));
        // 调用方在「别的键」上复位；复位后再按又回到第一下。
        armed = false;
        assert!(
            !press_once(Quit::Session, &mut armed),
            "复位后重新从第一下算"
        );
    }

    #[test]
    fn hint_names_what_ctrl_c_does_at_this_prompt() {
        assert!(hint_line(Quit::Ask, false, false).contains("Ctrl+C 取消"));
        assert!(hint_line(Quit::Repl, false, false).contains("Ctrl+C 退出"));
        assert!(hint_line(Quit::Session, false, false).contains("Ctrl+C 两次离开会话"));
        assert!(
            hint_line(Quit::Ask, false, false).contains("Enter 发送"),
            "打字提示仍在"
        );
        assert!(
            hint_line(Quit::Repl, true, false).contains("Esc 收菜单"),
            "菜单开着换一套"
        );
    }

    #[test]
    fn a_pending_press_only_asks_for_confirmation() {
        let hint = hint_line(Quit::Session, false, true);
        assert!(hint.contains("再按一次"), "第一下之后提示确认：{hint}");
        assert!(!hint.contains("Enter 发送"), "这会儿最该看见的是确认语");
    }

    #[test]
    fn panic_hook_restores_the_terminal() {
        let previous = std::panic::take_hook();
        let result = std::panic::catch_unwind(|| {
            install_panic_restore();
            panic!("测试用：触发恢复钩子");
        });
        std::panic::set_hook(previous);
        assert!(result.is_err());
    }
}
