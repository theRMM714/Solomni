//! 目的：真实 PTY 下的 CLI 多行粘贴验收：括号粘贴随 raw mode 同开同关，多行不提前提交。
//! 管：真二进制（隔离根）在 PTY 上的输入输出与终端协议序列。
//! 不管：粘贴折叠的纯逻辑（terminal 单元用例）、crossterm 的平台实现。
//! 联动：`src/presentation/cli/term.rs`、`tests/gaps.yaml` 的 `cli.paste-multiline`。

use crate::probe::{bin, scratch};
use solomni_kernel::kernel::api::process::{ProcessBook, Pty, PtySize, open_pty};
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const ENABLE_PASTE: &[u8] = b"\x1b[?2004h";
const DISABLE_PASTE: &[u8] = b"\x1b[?2004l";

fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("建隔离目录");
    for entry in fs::read_dir(src).expect("读产品目录") {
        let entry = entry.expect("目录项");
        let to = dst.join(entry.file_name());
        if entry.file_type().expect("文件类型").is_dir() {
            copy_tree(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), &to).expect("复制产品文件");
        }
    }
}

/// 目的：隔离根——真二进制以 --root 启动需要的产品定义与一份空的设置（有设置就不再问首次授权）。
fn fixture(name: &str) -> PathBuf {
    let root = scratch(name);
    for dir in ["systools", "prompts", "locales", "modules"] {
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(dir),
            &root.join(dir),
        );
    }
    let home = root.join("data").join(".home");
    fs::create_dir_all(&home).expect("建 .home");
    fs::write(home.join("settings.yaml"), "{}\n").expect("写最小设置");
    root
}

fn snapshot(out: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
    out.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn has(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn tail(data: &[u8]) -> String {
    let start = data.len().saturating_sub(3000);
    String::from_utf8_lossy(&data[start..]).to_string()
}

/// 目的：等输出出现指定字节；顺带回答 ConPTY 的光标位置询问（真终端会自动答）。
fn wait_for(
    out: &Arc<Mutex<Vec<u8>>>,
    pty: &mut Pty,
    answered_cpr: &mut bool,
    needle: &[u8],
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let data = snapshot(out);
        if !*answered_cpr && has(&data, b"\x1b[6n") && pty.write(b"\x1b[1;1R").is_ok() {
            *answered_cpr = true;
        }
        if has(&data, needle) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_exited(pty: &mut Pty, timeout: Duration) -> Option<bool> {
    let deadline = Instant::now() + timeout;
    loop {
        match pty.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => return None,
            Err(e) => panic!("探活 PTY 子进程失败：{e}"),
        }
    }
}

fn wait_child(child: &mut Child, timeout: Duration) -> Option<bool> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                return None;
            }
            Err(_) => return None,
        }
    }
}

#[test]
fn bracketed_paste_multiline_does_not_submit_and_leaves_no_mode_behind() {
    let root = fixture("cli-paste-pty");
    let book = ProcessBook::open(&root);
    let args = vec![
        OsString::from("--root"),
        root.as_os_str().to_os_string(),
        OsString::from("--no-workspace"),
        OsString::from("--no-sandbox"),
    ];
    let mut pty = open_pty(
        &bin(),
        &args,
        &root,
        PtySize {
            rows: 30,
            cols: 120,
        },
        book,
        "cli-paste-test",
    )
    .expect("开 PTY 起 CLI");
    let mut reader = pty.take_reader().expect("取 PTY 读端");
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&out);
    let reader_thread: JoinHandle<()> = std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => sink
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(&chunk[..n]),
            }
        }
    });

    let mut answered_cpr = false;
    assert!(
        wait_for(
            &out,
            &mut pty,
            &mut answered_cpr,
            ENABLE_PASTE,
            Duration::from_secs(90)
        ),
        "交互输入应在 raw mode 内打开括号粘贴：{}",
        tail(&snapshot(&out))
    );
    let mut pasted = b"\x1b[200~".to_vec();
    pasted.extend_from_slice("第一行\r\n第二行".as_bytes());
    pasted.extend_from_slice(b"\x1b[201~");
    pty.write(&pasted).expect("写括号粘贴序列");
    assert!(
        wait_for(
            &out,
            &mut pty,
            &mut answered_cpr,
            "第一行 第二行".as_bytes(),
            Duration::from_secs(20),
        ),
        "多行粘贴应完整折进输入框：{}",
        tail(&snapshot(&out))
    );
    assert!(
        !has(&snapshot(&out), "代理会话没有可用模型通道".as_bytes()),
        "首个换行不应触发提交"
    );
    assert!(
        pty.try_wait().expect("探活").is_none(),
        "粘贴后应仍停在输入框，进程还活着"
    );
    pty.write(b"\x03").expect("写 Ctrl+C");
    assert!(
        wait_for(
            &out,
            &mut pty,
            &mut answered_cpr,
            DISABLE_PASTE,
            Duration::from_secs(20)
        ),
        "离开输入框应关闭括号粘贴：{}",
        tail(&snapshot(&out))
    );
    assert_eq!(
        wait_exited(&mut pty, Duration::from_secs(20)),
        Some(true),
        "Ctrl+C 后应正常退出"
    );
    let _ = pty.kill();
    drop(pty);
    let _ = reader_thread.join();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn non_tty_input_keeps_plain_line_flow_without_paste_protocol() {
    let root = fixture("cli-paste-nontty");
    let mut child = Command::new(bin())
        .arg("--root")
        .arg(&root)
        .args(["--no-workspace", "--no-sandbox"])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("起非 TTY CLI");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(b"/exit\n").expect("写 /exit");
    drop(stdin);
    let mut stdout = child.stdout.take().expect("stdout");
    let mut stderr = child.stderr.take().expect("stderr");
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    assert_eq!(
        wait_child(&mut child, Duration::from_secs(60)),
        Some(true),
        "非 TTY 应按键入行退出"
    );
    let stdout = out_thread.join().expect("收 stdout 线程");
    let stderr = err_thread.join().expect("收 stderr 线程");
    assert!(
        !has(&stdout, b"\x1b[?2004") && !has(&stderr, b"\x1b[?2004"),
        "非 TTY 不得写括号粘贴协议"
    );
    let _ = fs::remove_dir_all(&root);
}
