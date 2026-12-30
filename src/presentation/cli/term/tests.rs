//! 目的：终端呈现的用例：帧的换行落点、帧高与窗口、菜单开窗、resize 记账、按键翻译与降级。
//! 管：用 `Frame::show` 的字节输出断言帧契约，用 `capture` / `feed` 覆盖启动页、状态行与各场景收场。
//! 不管：生产渲染实现、命令解析与会话流程。
//! 联动：`cli/term.rs`、`cli/input.rs`、`cli/theme.rs`、`docs/presentation/cli/unit-map.md`

use super::*;

/// 目的：碰全屏全局状态的用例串行跑，免得互相清屏。
fn screen_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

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
    assert!(
        hint_line(Quit::Repl, false, false).contains("回看"),
        "回看键要可发现"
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
    let _guard = screen_guard();
    screen_install(40, 12, Paint::new(Level::None), false);
    restore_panic();
    assert!(!screen_active(), "panic 收尾必须让出备用屏");
}

/// 目的：panic 收尾不依赖拿到屏幕锁——别的线程正绘制（拿着 `SCREEN`）时也必须让出备用屏。
/// 约束：复现并发用例持锁的现场；修复前 `restore_panic` 的 `try_lock` 会跳过清标记，本用例会失败。
#[test]
fn panic_hook_clears_active_even_while_another_thread_holds_the_screen_lock() {
    let _guard = screen_guard();
    screen_install(40, 12, Paint::new(Level::None), false);
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let _ = held_tx.send(());
        let _ = release_rx.recv();
    });
    held_rx.recv().expect("另一个线程应先拿到屏幕锁");
    restore_panic();
    let _ = release_tx.send(());
    holder.join().expect("释放屏幕锁的线程");
    assert!(
        !screen_active(),
        "别的线程拿着屏幕锁时，panic 收尾也必须让出备用屏"
    );
    restore();
}

/// 全屏状态生命周期：安装、追加、滚动、resize、让出（Web）、resume 重占——状态与转录都不丢。
#[test]
fn screen_lifecycle_keeps_state_across_leave_and_resume() {
    let _guard = screen_guard();
    screen_install(40, 12, Paint::new(Level::None), false);
    screen_push("第一行");
    screen_scroll(100);
    screen_scroll(-100);
    screen_resize(20, 8);
    screen_frame(vec!["框".to_string()], 0, 1);
    {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let screen = guard.as_ref().expect("已安装");
        assert!(screen_active(), "安装后占屏");
        assert!(screen.lines.iter().any(|l| l == "第一行"), "转录记下来了");
    }
    restore();
    {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let screen = guard.as_ref().expect("让出屏幕时保留状态");
        assert!(!screen_active(), "让出后标记为不占屏");
        assert!(
            screen.lines.iter().any(|l| l == "第一行"),
            "转录不随让出而丢"
        );
    }
    assert!(resume(), "让出后 resume 重新占屏");
    {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        assert!(guard.as_ref().is_some(), "状态还在");
        assert!(screen_active(), "resume 重新占屏");
    }
    assert!(!resume(), "已经占屏时 resume 不重复进入");
    restore();
}

/// 目的：滚动语义——PgUp/PgDn 按可视区翻页、Ctrl+Home/End 回顶/回底；回看期间新输出不抢位置并提示。
#[test]
fn scrolling_pages_by_view_and_keeps_position_when_new_output_arrives() {
    let _guard = screen_guard();
    screen_install(40, 12, Paint::new(Level::None), false);
    for i in 0..30 {
        screen_push(&format!("行{i}"));
    }
    screen_scroll_top();
    let (top, len) = {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let screen = guard.as_ref().expect("已安装");
        (screen.scroll, screen.physical.len())
    };
    assert_eq!(
        top,
        len - screen_body_rows(),
        "回顶停在第一屏，而不是滚成空白"
    );

    screen_scroll_bottom();
    {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let screen = guard.as_ref().expect("已安装");
        assert_eq!(screen.scroll, 0, "Ctrl+End 回到底部");
        assert!(!screen.fresh);
    }

    screen_page(1);
    let page = screen_body_rows();
    {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let screen = guard.as_ref().expect("已安装");
        assert_eq!(screen.scroll, page, "PgUp 翻一屏可视区");
    }
    let before = {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        guard.as_ref().expect("已安装").scroll
    };
    screen_push("回看期间的新输出");
    {
        let guard = SCREEN.lock().unwrap_or_else(|p| p.into_inner());
        let screen = guard.as_ref().expect("已安装");
        assert_eq!(
            screen.scroll,
            before + 1,
            "回看期间新输出把偏移补上，视口不跳"
        );
        assert!(screen.fresh, "状态行要知道有新输出");
    }
    let status = scroll_status().expect("回看时状态行换滚动信息");
    assert!(status.contains("回看"), "{status}");
    assert!(status.contains("有新输出"), "{status}");

    screen_scroll_bottom();
    assert!(scroll_status().is_none(), "回到底部恢复常规状态");
    restore();
}
