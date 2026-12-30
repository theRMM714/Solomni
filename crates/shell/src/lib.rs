//! 目的：产品无关的 shell 库——平台解释器选择、脚本包装、宿主描述与一次性执行。
//! 管：`posix_command`、`pick_powershell` / `pick_powershell_from_candidates` / `ExeFact` / `exe_fact` / `looks_like_app_exec_alias` / `pwsh_candidates`、Windows 临时脚本 `write_script`、`host_shell_description`、`run`。
//! 不管：产品围栏、进程守门、工具面、参数契约与回执文案；这些由调用方与 `solomni-kernel` 负责。
//! 联动：内核的平台 shell 后端调用本库；其它产品可直接使用本库的一次性执行或只取平台规则。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

/// 目的：POSIX 一次性 shell 命令——优先 bash，没有 bash 回退 sh；脚本经 stdin 传入，不拼进命令行。
pub const POSIX_COMMAND: &str = r#"if command -v bash >/dev/null 2>&1; then SHELL=$(command -v bash); export SHELL; npm_config_script_shell="$SHELL"; export npm_config_script_shell; exec bash -c "$(cat)"; else SHELL=/bin/sh; export SHELL; npm_config_script_shell=/bin/sh; export npm_config_script_shell; exec sh -c "$(cat)"; fi"#;

/// 目的：POSIX 平台一次性 shell 命令串。
pub fn posix_command() -> &'static str {
    POSIX_COMMAND
}

/// 目的：PATH 上的 pwsh 是什么——应用执行别名不能当作可用的 pwsh 7。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExeFact {
    /// 目的：PATH 里找不到。
    Missing,
    /// 目的：真实可执行文件。
    Real,
    /// 目的：应用执行别名（0 字节重解析点）。
    AppAlias,
}

/// 目的：应用执行别名的判据：带重解析点、不是符号链接、0 字节。
pub fn looks_like_app_exec_alias(attributes: u32, is_symlink: bool, len: u64) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && !is_symlink && len == 0
}

/// 目的：应用执行别名（AppExecLink）的重解析标签（IO_REPARSE_TAG_APPEXECLINK）。
pub const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;

/// 目的：这个重解析标签是不是应用执行别名。
pub fn is_app_exec_link_tag(tag: u32) -> bool {
    tag == IO_REPARSE_TAG_APPEXECLINK
}

/// 目的：把 PATH 上的候选路径分类为缺失 / 真身 / 应用执行别名。
pub fn exe_fact(path: Option<&Path>) -> ExeFact {
    let Some(path) = path else {
        return ExeFact::Missing;
    };
    let Ok(_meta) = std::fs::symlink_metadata(path) else {
        return ExeFact::Missing;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // 先按重解析标签精确判；读不到标签（打不开重解析点）才退回属性启发式。
        match platform::reparse_tag(path) {
            Some(tag) if is_app_exec_link_tag(tag) => return ExeFact::AppAlias,
            Some(_) => {}
            None => {
                if looks_like_app_exec_alias(
                    _meta.file_attributes(),
                    _meta.file_type().is_symlink(),
                    _meta.len(),
                ) {
                    return ExeFact::AppAlias;
                }
            }
        }
    }
    ExeFact::Real
}

/// 目的：PATH 上的一个 pwsh 候选——路径与事实分类（缺失不进入候选）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PwshCandidate {
    /// 目的：候选可执行文件路径（PATH 原样，不跟随别名）。
    pub path: PathBuf,
    /// 目的：真身还是应用执行别名。
    pub fact: ExeFact,
}

/// 目的：按 PATH 顺序列出 pwsh 候选（目录里 pwsh / pwsh.exe，存在即收，同一路径只收一次）。
pub fn pwsh_candidates() -> Vec<PwshCandidate> {
    std::env::var_os("PATH")
        .map(|path| pwsh_candidates_in(&path))
        .unwrap_or_default()
}

/// 目的：同 `pwsh_candidates`，PATH 由调用方给出（测试与容器 PATH 重排共用）。
pub fn pwsh_candidates_in(path_var: &std::ffi::OsStr) -> Vec<PwshCandidate> {
    let mut out: Vec<PwshCandidate> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(path_var) {
        for cand in [dir.join("pwsh"), dir.join("pwsh.exe")] {
            if !cand.is_file() || seen.contains(&cand) {
                continue;
            }
            seen.push(cand.clone());
            let fact = exe_fact(Some(&cand));
            out.push(PwshCandidate { path: cand, fact });
        }
    }
    out
}

/// 目的：从候选里选这次能用的 pwsh：无沙箱档取第一个候选（别名可起），围栏档只取第一个真身。
pub fn choose_pwsh(candidates: &[PwshCandidate], unfenced: bool) -> Option<&PwshCandidate> {
    candidates.iter().find(|c| match c.fact {
        ExeFact::Real => true,
        ExeFact::AppAlias => unfenced,
        ExeFact::Missing => false,
    })
}

/// 目的：按候选列表选 shell 解释器：显式覆盖优先；否则围栏档有真身（或任何档有别名）才选 pwsh。
pub fn pick_powershell_from_candidates(
    override_program: Option<&'static str>,
    candidates: &[PwshCandidate],
    unfenced: bool,
) -> &'static str {
    if let Some(program) = override_program {
        return program;
    }
    if choose_pwsh(candidates, unfenced).is_some() {
        "pwsh"
    } else {
        "powershell"
    }
}

/// 目的：选这次 shell 用哪个 PowerShell：显式覆盖优先；无沙箱档允许 pwsh 别名，围栏档只认真身。
pub fn pick_powershell(
    override_program: Option<&'static str>,
    pwsh: ExeFact,
    unfenced: bool,
) -> &'static str {
    if let Some(program) = override_program {
        return program;
    }
    match pwsh {
        ExeFact::Real => "pwsh",
        ExeFact::AppAlias if unfenced => "pwsh",
        ExeFact::Missing | ExeFact::AppAlias => "powershell",
    }
}

/// 目的：Windows 临时脚本的失败类型——文案由调用方按自己的回执体系渲染。
#[derive(Debug)]
pub enum ScriptError {
    /// 目的：没有可写的工作目录。
    NoDir,
    /// 目的：创建临时脚本失败。
    Create(std::io::Error),
    /// 目的：写入临时脚本失败（文件已删）。
    Write(std::io::Error),
    /// 目的：临时文件名名额用尽。
    Exhausted,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScriptError::NoDir => write!(f, "没有可写的 shell 工作目录"),
            ScriptError::Create(e) => write!(f, "创建 shell 临时脚本失败：{e}"),
            ScriptError::Write(e) => write!(f, "写入 shell 临时脚本失败：{e}"),
            ScriptError::Exhausted => write!(f, "shell 临时脚本文件名名额用尽"),
        }
    }
}

impl std::error::Error for ScriptError {}

const PS_PRELUDE_HEAD: &str = concat!(
    "try { Import-Module Microsoft.PowerShell.Management, Microsoft.PowerShell.Utility -ErrorAction SilentlyContinue } catch { }\n",
    "$ErrorActionPreference = 'Stop'\n",
    "try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false) } catch { }\n",
    "$OutputEncoding = New-Object System.Text.UTF8Encoding($false)\n",
    "try { Set-Location -LiteralPath $PSScriptRoot -ErrorAction Stop }\n",
    "catch {\n",
    "    if ((Get-Location).Path -ne $PSScriptRoot) {\n",
);

const PS_PRELUDE_TAIL: &str = concat!("    }\n", "}\n");
const PS_TAIL: &str = "\nif ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }\n";

/// 目的：把 PowerShell 脚本写进目录下的临时 `.ps1`（UTF-8 BOM + 错误即止/输出编码前导 + 退出码尾巴）。
/// 参数：`dir` = 脚本落点（通常是 shell 的 cwd）；`script` = 脚本正文；`locate_failed` = 定位失败时写进 stderr 的模板。
/// 返回：生成的文件名与全路径；调用方负责在跑完后删除。
pub fn write_script(
    dir: &Path,
    script: &str,
    locate_failed: &str,
) -> Result<(String, PathBuf), ScriptError> {
    if dir.as_os_str().is_empty() {
        return Err(ScriptError::NoDir);
    }
    let pid = std::process::id();
    for n in 0..100u32 {
        let name = format!(".solomni-shell-{pid}-{n}.ps1");
        let path = dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                let prelude = format!(
                    "{}        [Console]::Error.WriteLine((\"{}\" -f $PSScriptRoot, $_.Exception.Message))\n{}",
                    PS_PRELUDE_HEAD, locate_failed, PS_PRELUDE_TAIL
                );
                let body = format!(
                    "{}try {{\n{}\n}} catch {{\n    [Console]::Error.WriteLine(($_ | Out-String))\n    exit 1\n}}\n{}",
                    prelude, script, PS_TAIL
                );
                let mut bytes = vec![0xEF, 0xBB, 0xBF];
                bytes.extend_from_slice(body.as_bytes());
                if let Err(e) = f.write_all(&bytes) {
                    let _ = std::fs::remove_file(&path);
                    return Err(ScriptError::Write(e));
                }
                return Ok((name, path));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(ScriptError::Create(e)),
        }
    }
    Err(ScriptError::Exhausted)
}

/// 目的：PowerShell 调用命令——固定旗标、不加载 profile、按文件执行。
pub fn powershell_invocation(program: &str, name: &str) -> String {
    format!(
        "{} -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File {}",
        program, name
    )
}

#[cfg(not(windows))]
fn find_exe(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for cand in [dir.join(name), dir.join(format!("{name}.exe"))] {
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn probe_version(path: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(path)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let version = line
        .split_whitespace()
        .skip_while(|w| *w != "version")
        .nth(1)
        .unwrap_or(line)
        .trim_end_matches(',');
    Some(version.split('(').next().unwrap_or(version).to_string())
}

/// 目的：当前宿主实际会用的 shell 与版本（提示词环境块只写探到的事实）。
pub fn host_shell_description(unfenced: bool) -> String {
    #[cfg(windows)]
    {
        let candidates = pwsh_candidates();
        let chosen = choose_pwsh(&candidates, unfenced);
        let program = if chosen.is_some() {
            "pwsh"
        } else {
            "powershell"
        };
        let args: Vec<String> = if program == "pwsh" {
            vec!["--version".to_string()]
        } else {
            vec![
                "-NoLogo".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                "$PSVersionTable.PSVersion.ToString()".to_string(),
            ]
        };
        let exe: &std::ffi::OsStr = chosen
            .map(|c| c.path.as_os_str())
            .unwrap_or_else(|| std::ffi::OsStr::new("powershell"));
        let version = std::process::Command::new(exe)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| {
                let text = String::from_utf8_lossy(&o.stdout).to_string();
                let line = text
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())?
                    .to_string();
                if program == "pwsh" {
                    Some(
                        line.strip_prefix("PowerShell")
                            .unwrap_or(&line)
                            .trim()
                            .to_string(),
                    )
                } else {
                    Some(line)
                }
            });
        let base = match (program, version) {
            ("pwsh", Some(v)) => format!("PowerShell {v}（pwsh；支持 `&&` / `||`）"),
            ("pwsh", None) => "PowerShell 7（pwsh；版本未探明；支持 `&&` / `||`）".to_string(),
            (_, Some(v)) => format!(
                "Windows PowerShell {v}（powershell；不支持 `&&` / `||`，用 `;` 或 `if (...)`）"
            ),
            (_, None) => "Windows PowerShell（powershell；版本未探明；不支持 `&&` / `||`，用 `;` 或 `if (...)`）".to_string(),
        };
        // 围栏档只有别名时说明为什么回退：模型需要知道 5.1 不是机器没装 7，而是别名在容器里起不来。
        let alias_only =
            chosen.is_none() && !unfenced && candidates.iter().any(|c| c.fact == ExeFact::AppAlias);
        if alias_only {
            format!(
                "{base}；围栏档未选中 pwsh：PATH 上只有 MSIX 应用执行别名（容器内无法启动），补齐项目内 PowerShell 7 后可用 pwsh"
            )
        } else {
            base
        }
    }
    #[cfg(not(windows))]
    {
        let _ = unfenced;
        if let Some(path) = find_exe("bash") {
            return match probe_version(&path, &["--version"]) {
                Some(v) => format!("bash（{v}）"),
                None => "bash（版本未探明）".to_string(),
            };
        }
        let target = std::fs::canonicalize("/bin/sh")
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "sh".to_string());
        if target.contains("dash") {
            format!("dash（/bin/sh → {target}；版本未探明）")
        } else if target.contains("bash") {
            match probe_version(Path::new("/bin/sh"), &["--version"]) {
                Some(v) => format!("bash（{v}）"),
                None => "bash（/bin/sh；版本未探明）".to_string(),
            }
        } else {
            format!("sh（/bin/sh → {target}；版本未探明）")
        }
    }
}

/// 目的：一次性 shell 执行请求（直接起进程、不套产品围栏）。
pub struct ShellRequest<'a> {
    /// 目的：要执行的脚本。
    pub script: &'a str,
    /// 目的：工作目录。
    pub cwd: &'a Path,
    /// 目的：额外环境变量。
    pub env: &'a [(String, String)],
    /// 目的：超时。
    pub timeout: Duration,
    /// 目的：取消旗。
    pub cancel: Option<&'a AtomicBool>,
}

/// 目的：一次性 shell 执行结果。
pub struct ShellOutput {
    /// 目的：退出码为 0 且未超时 / 未取消。
    pub ok: bool,
    /// 目的：退出码。
    pub code: Option<i32>,
    /// 目的：到点被结束。
    pub timed_out: bool,
    /// 目的：被取消旗结束。
    pub cancelled: bool,
    /// 目的：标准输出。
    pub stdout: String,
    /// 目的：标准错误。
    pub stderr: String,
}

/// 目的：直接起一次 shell 进程（不套围栏、不截断）；需要围栏与截断的产品应使用自己的执行环境实现。
/// 约束：超时与取消只结束直接子进程（产品内需要连根杀树时走自己的执行环境）；stdout / stderr 在子进程结束后收齐。
pub fn run(req: &ShellRequest<'_>) -> Result<ShellOutput, String> {
    let started = Instant::now();
    #[cfg(windows)]
    let (mut child, cleanup) = spawn_windows(req)?;
    #[cfg(not(windows))]
    let (mut child, cleanup) = spawn_posix(req)?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(pipe) = stdout.as_mut() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let mut timed_out = false;
    let mut cancelled = false;
    let mut status = None;
    loop {
        if let Some(flag) = req.cancel
            && flag.load(Ordering::Relaxed)
        {
            cancelled = true;
            let _ = child.kill();
            break;
        }
        match child.try_wait() {
            Ok(Some(s)) => {
                status = Some(s);
                break;
            }
            Ok(None) if started.elapsed() >= req.timeout => {
                timed_out = true;
                let _ = child.kill();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("等待 shell 失败：{e}")),
        }
    }
    let status = match status {
        Some(s) => s,
        None => child.wait().map_err(|e| format!("等待 shell 失败：{e}"))?,
    };
    if let Some(path) = cleanup {
        let _ = std::fs::remove_file(path);
    }
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    let code = status.code();
    Ok(ShellOutput {
        ok: !timed_out && !cancelled && code == Some(0),
        code,
        timed_out,
        cancelled,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    })
}

#[cfg(windows)]
fn spawn_windows(
    req: &ShellRequest<'_>,
) -> Result<(std::process::Child, Option<std::path::PathBuf>), String> {
    let (name, path) = write_script(req.cwd, req.script, "无法切换到 shell 脚本目录")
        .map_err(|e| e.to_string())?;
    let candidates = pwsh_candidates();
    let program = if choose_pwsh(&candidates, true).is_some() {
        "pwsh"
    } else {
        "powershell"
    };
    let mut cmd = std::process::Command::new(program);
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&name)
    .current_dir(req.cwd)
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());
    for (k, v) in req.env {
        cmd.env(k, v);
    }
    let child = cmd.spawn().map_err(|e| format!("启动 shell 失败：{e}"))?;
    Ok((child, Some(path)))
}

#[cfg(not(windows))]
fn spawn_posix(
    req: &ShellRequest<'_>,
) -> Result<(std::process::Child, Option<std::path::PathBuf>), String> {
    use std::io::Write;
    let mut cmd = std::process::Command::new("sh");
    cmd.arg("-c")
        .arg(POSIX_COMMAND)
        .current_dir(req.cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in req.env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| format!("启动 shell 失败：{e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let script = req.script.as_bytes().to_vec();
        let _ = std::thread::spawn(move || {
            let _ = stdin.write_all(&script);
        });
    }
    Ok((child, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_powershell_by_fact_and_fence() {
        assert_eq!(pick_powershell(None, ExeFact::Real, false), "pwsh");
        assert_eq!(
            pick_powershell(None, ExeFact::AppAlias, false),
            "powershell"
        );
        assert_eq!(pick_powershell(None, ExeFact::Missing, false), "powershell");
        assert_eq!(pick_powershell(None, ExeFact::AppAlias, true), "pwsh");
        assert_eq!(
            pick_powershell(Some("powershell"), ExeFact::Real, false),
            "powershell"
        );
    }

    #[test]
    fn alias_needs_reparse_point_without_symlink_and_zero_length() {
        const REPARSE: u32 = 0x0000_0400;
        assert!(!looks_like_app_exec_alias(0x20, false, 300 * 1024));
        assert!(looks_like_app_exec_alias(REPARSE | 0x20, false, 0));
        assert!(!looks_like_app_exec_alias(REPARSE, true, 0));
    }

    #[test]
    fn app_exec_link_tag_is_recognized() {
        assert!(is_app_exec_link_tag(IO_REPARSE_TAG_APPEXECLINK));
        assert!(!is_app_exec_link_tag(0));
        assert!(
            !is_app_exec_link_tag(0xA000_000C),
            "符号链接不是应用执行别名"
        );
    }

    #[test]
    fn fenced_pick_takes_first_real_pwsh_and_unfenced_takes_first_candidate() {
        let alias = PwshCandidate {
            path: PathBuf::from("alias/pwsh.exe"),
            fact: ExeFact::AppAlias,
        };
        let real = PwshCandidate {
            path: PathBuf::from("real/pwsh.exe"),
            fact: ExeFact::Real,
        };
        let both = [alias.clone(), real.clone()];
        assert_eq!(
            pick_powershell_from_candidates(None, &both, false),
            "pwsh",
            "别名在前时围栏档仍要选到后面的真身"
        );
        assert_eq!(choose_pwsh(&both, false).map(|c| &c.path), Some(&real.path));
        assert_eq!(
            choose_pwsh(&both, true).map(|c| &c.path),
            Some(&alias.path),
            "无沙箱档按 PATH 顺序取第一个候选"
        );
        let only_alias = [alias];
        assert_eq!(
            pick_powershell_from_candidates(None, &only_alias, false),
            "powershell",
            "围栏档只有别名时回退 5.1"
        );
        assert_eq!(
            pick_powershell_from_candidates(None, &only_alias, true),
            "pwsh"
        );
        assert_eq!(
            pick_powershell_from_candidates(Some("powershell"), &both, false),
            "powershell"
        );
    }

    #[test]
    fn host_description_names_a_real_interpreter() {
        assert!(!host_shell_description(false).is_empty());
        assert!(!host_shell_description(true).is_empty());
    }

    #[test]
    fn runs_a_script_and_reports_output_and_exit_code() {
        #[cfg(windows)]
        let script = "Write-Output 'hi there'; exit 3";
        #[cfg(not(windows))]
        let script = "printf 'hi there'; exit 3";
        let dir = std::env::temp_dir();
        let out = run(&ShellRequest {
            script,
            cwd: &dir,
            env: &[],
            timeout: Duration::from_secs(10),
            cancel: None,
        })
        .expect("启动一次性 shell");
        assert!(!out.ok);
        assert_eq!(out.code, Some(3));
        assert!(out.stdout.contains("hi there"), "stdout={:?}", out.stdout);
    }
}
