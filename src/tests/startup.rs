//! 目的：启动期的围栏事实与首次授权——环境检查通过后才能进入 CLI / Web。
//! 管：y/n 默认项、授权写回、本机能力报告与首次授权问答。
//! 不管：真实权限写入与工具进程（在 kernel）；CLI / Web 的渲染与网络。
//! 联动：启动报告与 `src/main.rs` 的 `FenceReport`；语义见 `docs/kernel/README.md`。

use super::prelude::*;
use crate::kernel::detail::confine::Capability;
use crate::units::business::catalog::registry::ports::SettingsStore;
use std::collections::BTreeMap;
use std::io::Cursor;

fn cap(fs: bool, net: bool, tree: bool) -> Capability {
    Capability {
        fs,
        net,
        tree,
        note: "测试".to_string(),
    }
}

fn core() -> Core {
    core_with(vec![module_of("a")], gw(BTreeMap::new(), Vec::new()))
}

fn ask(input: &str, default_yes: bool) -> (bool, String) {
    let mut reader = Cursor::new(input.as_bytes().to_vec());
    let mut writer = Vec::new();
    let answer = crate::ask_yes_no(&mut reader, &mut writer, "问题", default_yes);
    (answer, String::from_utf8(writer).expect("UTF-8"))
}

#[test]
fn fence_write_env_overrides_settings() {
    assert!(crate::authorize(Some("1"), false), "env=1 必须覆盖设置");
    assert!(!crate::authorize(Some("0"), true), "env=0 必须覆盖设置");
    assert!(crate::authorize(None, true), "没有 env 时按设置");
    assert!(!crate::authorize(None, false));
    assert!(crate::authorize(Some("true"), true), "非 1/0 不覆盖设置");
}

#[test]
fn ask_yes_no_uses_safe_defaults_and_parses_answers() {
    assert!(ask("\n", true).0, "空行 = 默认项");
    assert!(!ask("\n", false).0, "空行 = 默认项");
    assert!(ask("y\n", false).0);
    assert!(ask("YES\n", false).0);
    assert!(!ask("n\n", true).0);
    assert!(!ask("no\n", true).0);
    assert!(
        ask("随便\n", true).0,
        "无法识别的回答按默认项，不能把不安全路径当答案"
    );
    assert!(ask("", true).1.contains("[Y/n]"), "提示要写明默认项");
}

/// 目的：授权只写机器级的那一格；启动期不再有全局强制等级/只读根/硬黑名单可写。
#[test]
fn write_acl_setting_persists_only_the_machine_authorization() {
    let mut core = core();
    crate::write_acl_setting(core.registry_mut(), true).expect("写授权");
    let app = core.registry().app_settings();
    assert!(app.sandbox.machine.windows.write_acl, "授权要进设置");
    crate::write_acl_setting(core.registry_mut(), false).expect("撤授权");
    assert!(
        !core
            .registry()
            .app_settings()
            .sandbox
            .machine
            .windows
            .write_acl,
        "撤授权同样落盘"
    );
}

#[cfg(windows)]
#[test]
fn first_run_authorization_writes_once_without_restart() {
    let mut core = core();
    let mut reader = Cursor::new(b"y\n".to_vec());
    let mut writer = Vec::new();
    let wrote = crate::maybe_onboard_windows(
        false,
        true,
        None,
        &cap(true, true, true),
        core.registry_mut(),
        &mut reader,
        &mut writer,
    )
    .expect("写授权");
    assert!(wrote, "首次选授权必须写盘");
    assert!(
        core.registry()
            .app_settings()
            .sandbox
            .machine
            .windows
            .write_acl,
        "授权要落进设置"
    );
}

#[cfg(windows)]
#[test]
fn first_run_decline_leaves_settings_untouched() {
    let mut core = core();
    let mut reader = Cursor::new(b"n\n".to_vec());
    let mut writer = Vec::new();
    let wrote = crate::maybe_onboard_windows(
        false,
        true,
        None,
        &cap(true, true, true),
        core.registry_mut(),
        &mut reader,
        &mut writer,
    )
    .expect("不写盘不是错误");
    assert!(!wrote, "首次选不启用不能自动写授权");
    assert!(
        !core
            .registry()
            .app_settings()
            .sandbox
            .machine
            .windows
            .write_acl,
        "选不启用不能偷偷写盘"
    );
}

/// 目的：已有 settings.yaml 时不再打扰；没有 TTY 或环境变量覆盖时也不问。
#[cfg(windows)]
#[test]
fn onboarding_stays_quiet_when_it_cannot_ask() {
    let mut core = core();
    let mut reader = Cursor::new(Vec::new());
    let mut writer = Vec::new();
    for (settings_exists, tty, env) in [
        (true, true, None),
        (false, false, None),
        (false, true, Some("1")),
    ] {
        let wrote = crate::maybe_onboard_windows(
            settings_exists,
            tty,
            env,
            &cap(true, true, true),
            core.registry_mut(),
            &mut reader,
            &mut writer,
        )
        .expect("不问不是错误");
        assert!(!wrote, "条件不满足时不能写盘");
    }
}

/// 目的：视图盘开关没生效（非 Windows / `SOLOMNI_VIEW_DRIVE=0`）时，定字母这一步不出声、不挡启动。
#[test]
fn view_letter_resolution_is_quiet_without_a_view_drive() {
    let dir = crate::tests::scratch("view-letter-noop");
    let mut reader = Cursor::new(Vec::new());
    let mut writer = Vec::new();
    let outcome =
        crate::entry::startup::resolve_view_letter(&dir, false, None, &mut reader, &mut writer);
    assert_eq!(
        outcome,
        crate::entry::startup::ViewLetterOutcome::Continue,
        "没有视图盘就没有字母要定"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：字母用不了又没有终端可问（Web / 管道）时，说明冲突与出路后按真实路径启动。
#[cfg(windows)]
#[test]
fn view_letter_conflict_without_a_terminal_falls_back_to_real_paths() {
    let dir = crate::tests::scratch("view-letter-no-tty");
    let mut reader = Cursor::new(Vec::new());
    let mut writer = Vec::new();
    let outcome = crate::entry::startup::resolve_view_letter(
        &dir,
        false,
        Some("A:"),
        &mut reader,
        &mut writer,
    );
    assert_eq!(
        outcome,
        crate::entry::startup::ViewLetterOutcome::SkipPaths,
        "问不了人就按下真实路径启动"
    );
    let text = String::from_utf8(writer).expect("UTF-8");
    assert!(text.contains("A:"), "要说清哪个字母用不了：{text}");
    assert!(
        text.contains("SOLOMNI_VIEW_LETTER"),
        "没有终端时必须给出非交互的出路：{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：有终端时问一句；空回答 = 不换字母，同样按真实路径启动。
#[cfg(windows)]
#[test]
fn view_letter_prompt_treats_an_empty_answer_as_giving_up() {
    let dir = crate::tests::scratch("view-letter-prompt");
    let mut reader = Cursor::new(b"\n".to_vec());
    let mut writer = Vec::new();
    let outcome = crate::entry::startup::resolve_view_letter(
        &dir,
        true,
        Some("B:"),
        &mut reader,
        &mut writer,
    );
    assert_eq!(outcome, crate::entry::startup::ViewLetterOutcome::SkipPaths);
    let text = String::from_utf8(writer).expect("UTF-8");
    assert!(text.contains("盘符"), "要问用户输入盘符：{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：旧版全局围栏键已经删除；再出现要如实拒绝，指向文件与出路。
#[test]
fn legacy_global_sandbox_keys_are_rejected() {
    let dir = crate::tests::scratch("settings-legacy-sandbox");
    let store = crate::entry::assembly::settings_store(&dir);
    std::fs::create_dir_all(crate::units::pure::layout::api::home(&dir)).expect("建 .home");
    std::fs::write(
        crate::units::pure::layout::api::home(&dir).join("settings.yaml"),
        "sandbox:\n  policy:\n    enforce:\n      filesystem: require\n",
    )
    .expect("写 settings.yaml");
    let err = store.load().expect_err("旧全局围栏键要被拒绝");
    assert!(err.contains("settings.yaml 配置非法"), "{err}");
    assert!(err.contains("删掉多出来的键"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：settings.yaml 里有不认识的键时，报错要点名文件位置与出路（不能只丢 serde 行号）。
#[test]
fn unknown_settings_key_names_the_file_and_the_way_out() {
    let dir = crate::tests::scratch("settings-unknown-key");
    let store = crate::entry::assembly::settings_store(&dir);
    std::fs::create_dir_all(crate::units::pure::layout::api::home(&dir)).expect("建 .home");
    std::fs::write(
        crate::units::pure::layout::api::home(&dir).join("settings.yaml"),
        "tier: host\n",
    )
    .expect("写 settings.yaml");
    let err = store.load().expect_err("未知键要被拒绝");
    assert!(err.contains("tier"), "{err}");
    assert!(err.contains("data/.home/settings.yaml"), "{err}");
    assert!(err.contains("删掉多出来的键"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：`--setup fence` 的落盘面：不装登记处也能记授权——首启没有 settings.yaml 时按默认写，已有文件只改这一项。
#[test]
fn grant_write_acl_records_the_authorization_on_disk() {
    let dir = crate::tests::scratch("grant-write-acl");
    let store = crate::entry::assembly::settings_store(&dir);
    let receipt = crate::entry::assembly::write_acl_policy(&dir)
        .record_authorization()
        .expect("首启默认设置也要能记授权");
    assert!(receipt.contains("write_acl"), "{receipt}");
    let loaded = store.load().expect("写回后要读得到");
    assert!(loaded.app.sandbox.machine.windows.write_acl);

    // 已有文件里是未授权：只改授权一项，其余键原样保留。
    std::fs::write(
        crate::units::pure::layout::api::home(&dir).join("settings.yaml"),
        "sandbox:\n  machine:\n    windows:\n      write_acl: false\n",
    )
    .expect("写 settings.yaml");
    let before = store.load().expect("机器级授权不依赖平台");
    assert!(!before.app.sandbox.machine.windows.write_acl);
    crate::entry::assembly::write_acl_policy(&dir)
        .record_authorization()
        .expect("记授权");
    let after = store.load().expect("写回后要读得到");
    assert!(after.app.sandbox.machine.windows.write_acl);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_settings_file_still_loads_defaults_for_first_run() {
    let dir = crate::tests::scratch("settings-first-run");
    let store = crate::entry::assembly::settings_store(&dir);
    let loaded = store.load().expect("首启没有 settings.yaml 不能拒绝");
    assert!(!loaded.app.sandbox.machine.windows.write_acl);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：已有 settings.yaml 没写 `open_commands` 时也按“全部关闭”解析，不能落回旧来源路径。
#[test]
fn settings_without_open_commands_defaults_to_nothing_open() {
    let dir = crate::tests::scratch("settings-open-commands-default");
    let store = crate::entry::assembly::settings_store(&dir);
    let home = crate::units::pure::layout::api::home(&dir);
    std::fs::create_dir_all(&home).expect("建 .home");
    std::fs::write(home.join("settings.yaml"), "show_reasoning: true\n").expect("写 settings.yaml");
    let loaded = store.load().expect("缺少 open_commands 的配置要能读");
    assert!(
        loaded.app.open_commands.is_empty(),
        "缺省必须全部关闭：{:?}",
        loaded.app.open_commands
    );

    // 显式配置仍原样读回（精确 id / 前缀模式 / 全量 *）。
    std::fs::write(
        home.join("settings.yaml"),
        "open_commands:\n  - read\n  - work_*\n  - '*'\n",
    )
    .expect("写显式开放配置");
    let loaded = store.load().expect("显式开放配置要能读");
    assert_eq!(
        loaded.app.open_commands,
        vec!["read".to_string(), "work_*".to_string(), "*".to_string()]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：启动报告里的 `fs/net` 是「本机能力 + 本次授权」的结果，不是全局要求。
#[test]
fn fence_report_folds_authorization_into_the_path_capability() {
    let cap = cap(true, true, true);
    let report = crate::FenceReport::new(cap.clone(), false);
    #[cfg(windows)]
    assert!(
        !report.fs && !report.net,
        "Windows 未授权时不写 ACL，容器围栏不生效"
    );
    #[cfg(not(windows))]
    assert_eq!(
        (report.fs, report.net),
        (cap.fs, cap.net),
        "Unix 的围栏在守门进程里自足，授权与否都不影响"
    );
}

/// 目的：没有外层 ACL 授权的平台，启动报告把授权标为「不适用」，并说明围栏在守门进程里自足。
#[cfg(not(windows))]
#[test]
fn fence_auth_labels_are_not_applicable_off_windows() {
    assert_eq!(
        crate::entry::startup::fence_auth_label(false),
        "不适用",
        "不能把 Unix 显示成未授权"
    );
    assert!(
        crate::entry::startup::fence_auth_note(false).contains("本平台"),
        "说明要指向本平台的机制"
    );
}
