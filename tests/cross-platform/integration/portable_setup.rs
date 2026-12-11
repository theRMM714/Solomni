//! 目的：便携维护的 POSIX 面（真进程）：隔离 HOME 下 `--setup` 写 shim 与 shell rc，真 shell 里 PATH 生效，unset / undo 可还原，非交互不误报。
//! 管：真二进制 + 假 HOME 的 path / unset / undo / status 往返、shim 执行位与自指拒绝、bash（必查）与 zsh / fish（缺则 env-skip）的真实读取。
//! 不管：注册表与广播（Windows 面）、TTY 问答交互（呈现层人工冒烟）、块文本规则（单测对着替身端口判）。
//! 联动：被测入口是产品二进制的 `--setup`；口径见 `docs/testing/execution-ci.md` 与 `docs/testing/levels.md`。

use crate::probe::{bin, scratch};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// 目的：一次便携维护的现场：产品根 + 假 HOME（真实用户目录绝不进来）。
struct Stage {
    root: std::path::PathBuf,
    home: std::path::PathBuf,
}

impl Stage {
    fn new(name: &str) -> Stage {
        let root = scratch(name);
        let home = root.join("fakehome");
        let modules = root.join("modules");
        std::fs::create_dir_all(&home).expect("建假 HOME");
        std::fs::create_dir_all(&modules).expect("建模块目录");
        Stage { root, home }
    }

    /// 目的：跑一次 `--setup <词…>`；`assent` 决定 `SOLOMNI_SETUP_YES`（None = 清掉继承值）。
    /// 返回：退出码 + stdout（诊断走 stderr，不进这里）。
    fn setup(&self, words: &str, shell: &str, assent: Option<&str>) -> (i32, String) {
        let mut cmd = Command::new(bin());
        cmd.arg("--root")
            .arg(&self.root)
            .arg("--setup")
            .args(words.split_whitespace())
            .env("HOME", &self.home)
            .env("SHELL", shell)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match assent {
            Some(v) => cmd.env("SOLOMNI_SETUP_YES", v),
            None => cmd.env_remove("SOLOMNI_SETUP_YES"),
        };
        let out = cmd.output().expect("起产品二进制");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).to_string(),
        )
    }
}

/// 目的：`path → 真 bash 命中 shim → 幂等 → unset / undo 逐字节还原` 的完整旅程（假 HOME 有既有内容）。
#[test]
fn posix_path_undoes_to_the_original_and_the_real_shell_sees_the_shim() {
    let stage = Stage::new("portable-path-roundtrip");
    let rc = stage.home.join(".bashrc");
    let user_text = "# 用户自己的话\nalias ll='ls -l'\n";
    std::fs::write(&rc, user_text).expect("建 rc");

    let (code, out) = stage.setup("path --json", "/bin/bash", Some("1"));
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("已把 PATH 块写进"), "{out}");

    // shim：在、带执行位、内容钉住 --root。
    let shim = stage.root.join("bin").join("solomni");
    let meta = std::fs::metadata(&shim).expect("shim 落盘");
    assert_ne!(meta.permissions().mode() & 0o111, 0, "shim 要带执行位");
    let shim_text = std::fs::read_to_string(&shim).expect("读 shim");
    assert!(
        shim_text.starts_with("#!/bin/sh") && shim_text.contains("--root"),
        "{shim_text}"
    );

    // rc 只多我们的块，用户原话在前。
    let after = std::fs::read_to_string(&rc).expect("rc");
    assert!(after.starts_with(user_text), "{after}");
    assert!(after.contains("# >>> solomni >>>"), "{after}");

    // 真 bash 读 rc：PATH 里的 solomni 就是那份 shim。
    let found = Command::new("/bin/bash")
        .arg("-lc")
        .arg(". ~/.bashrc && command -v solomni")
        .env("HOME", &stage.home)
        .env_remove("SHELL")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("跑 bash");
    let hit = String::from_utf8_lossy(&found.stdout).trim().to_string();
    assert_eq!(
        hit,
        shim.display().to_string(),
        "bash 里 PATH 要命中 shim（stderr={}）",
        String::from_utf8_lossy(&found.stderr)
    );

    // 经 shim 拉起真身：--root 钉在安装根，cwd 无关。
    let via_shim = Command::new(&shim)
        .arg("--version")
        .current_dir("/")
        .env("HOME", &stage.home)
        .output()
        .expect("经 shim 跑版本");
    assert_eq!(via_shim.status.code(), Some(0), "shim 必须能拉起真身");

    // 幂等：再 path 不增长。
    let (code, out) = stage.setup("path --json", "/bin/bash", Some("1"));
    assert_eq!(code, 0);
    assert!(out.contains("无需改动"), "{out}");
    assert_eq!(std::fs::read_to_string(&rc).expect("rc"), after);

    // unset：块摘净，用户原话逐字节回来。
    let (code, out) = stage.setup("unset", "/bin/bash", None);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("摘掉"), "{out}");
    assert_eq!(std::fs::read_to_string(&rc).expect("rc"), user_text);

    // 写上再 undo：逐字节还原，还原后备份删账。
    stage.setup("path", "/bin/bash", Some("1"));
    let (code, out) = stage.setup("undo", "/bin/bash", None);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("还原"), "{out}");
    assert_eq!(std::fs::read_to_string(&rc).expect("rc"), user_text);
    let backups: Vec<std::path::PathBuf> = ["data/.home", ".home"]
        .iter()
        .map(|d| stage.root.join(d).join("setup-path.json"))
        .filter(|p| p.exists())
        .collect();
    assert!(backups.is_empty(), "还原后备份删除：{backups:?}");
}

/// 目的：非交互且没确认：退 0、假 HOME 一个字节不动（不新建 rc），回执点名"未写"并给可复制的手动写法。
#[test]
fn posix_without_assent_writes_nothing_outside_the_product_root() {
    let stage = Stage::new("portable-no-assent");
    let (code, out) = stage.setup("path", "/bin/bash", None);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("未写 rc"), "{out}");
    assert!(
        out.contains("export PATH="),
        "要给出可复制的手动写法：{out}"
    );
    assert_eq!(
        std::fs::read_dir(&stage.home).expect("假 HOME").count(),
        0,
        "没确认不能碰用户目录"
    );
    assert!(
        stage.root.join("bin").join("solomni").exists(),
        "项目内 shim 照写"
    );
}

/// 目的：`status` 说事实：path 之后 `supported=true`、目标带块且最新；冷 HOME 里 `hasBlock=false`。
#[test]
fn posix_status_reports_the_rc_facts() {
    let stage = Stage::new("portable-status");
    let (code, out) = stage.setup("path --json", "/bin/bash", Some("1"));
    assert_eq!(code, 0, "{out}");
    let (code, out) = stage.setup("status --json", "/bin/bash", None);
    assert_eq!(code, 0, "{out}");
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("状态 JSON");
    assert_eq!(v["path"]["supported"], serde_json::json!(true));
    assert_eq!(v["path"]["has_bin"], serde_json::json!(true));
    assert_eq!(v["path"]["shim_current"], serde_json::json!(true));
    let targets = v["path"]["targets"].as_array().expect("targets 数组");
    assert_eq!(targets.len(), 1, "{v}");
    assert_eq!(
        targets[0]["file"],
        stage.home.join(".bashrc").display().to_string()
    );
    assert_eq!(targets[0]["hasBlock"], serde_json::json!(true));
    assert_eq!(targets[0]["current"], serde_json::json!(true));

    let cold = Stage::new("portable-status-cold");
    let (code, out) = cold.setup("status --json", "/bin/bash", None);
    assert_eq!(code, 0, "{out}");
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("状态 JSON");
    assert_eq!(v["path"]["has_bin"], serde_json::json!(false));
    assert_eq!(
        v["path"]["targets"][0]["hasBlock"],
        serde_json::json!(false)
    );
}

/// 目的：真身与 shim 同址必须拒写并点名同址（exec 自己会无限循环），失败不碰用户文件。
#[test]
fn posix_shim_refuses_to_point_at_itself() {
    let stage = Stage::new("portable-self-ref");
    let shim = stage.root.join("bin").join("solomni");
    std::fs::create_dir_all(shim.parent().expect("bin 目录")).expect("建 bin");
    std::fs::copy(bin(), &shim).expect("把真身摆到 shim 位");
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("给执行位");

    let out = Command::new(&shim)
        .arg("--root")
        .arg(&stage.root)
        .arg("--setup")
        .arg("path")
        .env("HOME", &stage.home)
        .env("SHELL", "/bin/bash")
        .env("SOLOMNI_SETUP_YES", "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .expect("起自指二进制");
    assert_ne!(out.status.code(), Some(0), "自指必须失败退出");
    let text =
        String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("同址"), "要说清真身与 shim 同址：{text}");
    assert!(!stage.home.join(".bashrc").exists(), "失败不碰用户文件");
}

/// 目的：zsh / fish 的真实读取：path 后对应 rc 由对应 shell 消费出 PATH；shell 不在场记 env-skip，不算通过也不算失败。
#[test]
fn posix_rc_blocks_work_in_detected_shells_when_present() {
    // (二进制, $SHELL, rc 名, 验证命令) —— 各按自己读配置的方式起一次。
    let cases: Vec<(&Path, &str, &str, Vec<&str>)> = vec![
        (
            Path::new("/bin/zsh"),
            "/bin/zsh",
            ".zshrc",
            vec!["-i", "-c", "command -v solomni"],
        ),
        (
            Path::new("/usr/bin/fish"),
            "/usr/bin/fish",
            ".config/fish/config.fish",
            vec!["-i", "-c", "command -v solomni"],
        ),
    ];
    let mut skipped = 0usize;
    for (exe, shell, rc_name, flags) in cases {
        if !exe.exists() {
            eprintln!(
                "[探针] env-skip：{} 不在场（{shell} 档不判）",
                exe.display()
            );
            skipped += 1;
            continue;
        }
        let stage = Stage::new(&format!(
            "portable-{}",
            Path::new(shell).file_name().unwrap().to_string_lossy()
        ));
        let (code, out) = stage.setup("path", shell, Some("1"));
        assert_eq!(code, 0, "{out}");
        let rc = stage.home.join(rc_name);
        assert!(rc.exists(), "{shell} 的 rc 应写到 {rc:?}");
        let found = Command::new(exe)
            .args(&flags)
            .env("HOME", &stage.home)
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::null())
            .output()
            .expect("跑目标 shell");
        let hit = String::from_utf8_lossy(&found.stdout).trim().to_string();
        assert_eq!(
            hit,
            stage.root.join("bin").join("solomni").display().to_string(),
            "{shell} 读配置后 PATH 要命中 shim（stderr={}）",
            String::from_utf8_lossy(&found.stderr)
        );
    }
    if skipped > 0 {
        eprintln!("[探针] env-skip 计数：{skipped} 个可选 shell 未判（bash 档已在上一用例全判）");
    }
}
