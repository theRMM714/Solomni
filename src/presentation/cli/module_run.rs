//! 目的：模块直跑器——不启动产品，直接从一份 `module.yaml` 调一个模块工具。
//! 管：只读清单与向上发现、`list` / `<工具> --help` / `<工具> 参数…` 三个入口、参数 JSON 经 stdin 送入并原样转发 stdout/stderr/退出码。
//! 不管：产品根、设置、服务、LLM、信任、秘密 vault 与围栏；没有这些的明确降级是当前用户权限。
//! 联动：`standalone.rs` 把 `module-run` 登记到 `solomni-cli` 的独立入口注册表；参数校验与用法仍复用 `shell::tool_op` / `tool_args`；进程只经 `kernel::api::process::run_shell_to_end`。

use crate::presentation::cli::{catalog, shell};
use crate::units::business::catalog::modules::api::{Module, ModuleManifest, ToolDecl};
use crate::units::business::tools::api::usage_named;
use std::io::Write;
use std::path::{Path, PathBuf};

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// 目的：这块入口自己的帮助（顶层帮助与 `--help module-run` 都从这里拿）。
pub(crate) fn help(_words: &[&str]) -> String {
    [
        "solomni module-run — 模块直跑器（不启动产品）",
        "",
        "用法：",
        "  solomni module-run [--module <目录>] list",
        "  solomni module-run [--module <目录>] <工具> --help",
        "  solomni module-run [--module <目录>] <工具> [参数...]",
        "",
        "说明：",
        "  · 省略 --module 时从当前目录向上找最近的 module.yaml。",
        "  · 只读 module.yaml；不取产品根、不读设置、不起服务与 LLM。",
        "  · 工具以当前用户权限在模块根目录内运行：无围栏、无秘密 vault；stdin 是 JSON，stdout/stderr 原样透传。",
        "  · 参数按 module.yaml 的 params 声明派生并校验；退出码即工具退出码。",
        "",
    ]
    .join("\n")
}

/// 目的：带退出码的失败：用法错（2）与读清单/起进程失败（1）分开。
enum Fault {
    Usage(String),
    Failed(String),
}

impl Fault {
    fn report(self) -> i32 {
        match self {
            Fault::Usage(msg) => {
                eprintln!("[用法] {}", msg);
                2
            }
            Fault::Failed(msg) => {
                eprintln!("[错误] {}", msg);
                1
            }
        }
    }
}

/// 目的：`module-run` 的入口函数：`solomni-cli` 的 `StandaloneEntry::run` 接住它。
pub(crate) fn run(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(code) => code,
        Err(fault) => fault.report(),
    }
}

/// 目的：开头只听 runner 自己的两个选项：`--module <目录>` 与提前结束的 `--help`；第一个非旗语词起就是命令或工具。
fn front(args: &[String]) -> Result<(Option<PathBuf>, Vec<String>, bool), Fault> {
    let mut module: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let word = args[i].as_str();
        if word == "--module" {
            let Some(value) = args.get(i + 1) else {
                return Err(Fault::Usage("--module 后面要一个模块目录".to_string()));
            };
            module = Some(PathBuf::from(value));
            i += 2;
        } else if let Some(value) = word.strip_prefix("--module=") {
            module = Some(PathBuf::from(value));
            i += 1;
        } else if word == "--help" || word == "-h" {
            return Ok((module, Vec::new(), true));
        } else if word.starts_with('-') {
            return Err(Fault::Usage(format!(
                "module-run 开头不认这个旗语：{}（`--module <目录>` 写在最前面）",
                word
            )));
        } else {
            break;
        }
    }
    Ok((module, args[i..].to_vec(), false))
}

fn run_inner(args: &[String]) -> Result<i32, Fault> {
    let (module, rest, early_help) = front(args)?;
    if early_help || rest.is_empty() {
        print!("{}", help(&[]));
        return Ok(0);
    }
    let root = resolve_root(module.as_deref())?;
    let module = load_module(&root)?;
    let name = rest[0].as_str();
    let tail = &rest[1..];
    if name == "list" {
        if tail.iter().any(|w| w == "--help" || w == "-h") {
            print!("{}", help(&[]));
            return Ok(0);
        }
        if !tail.is_empty() {
            return Err(Fault::Usage(format!(
                "module-run list 不收参数：{}（试试 solomni module-run list）",
                tail.join(" ")
            )));
        }
        print!("{}", list_text(&module));
        return Ok(0);
    }
    let Some(decl) = module.manifest.tools.get(name) else {
        let mut names: Vec<&str> = module.manifest.tools.keys().map(String::as_str).collect();
        names.sort_unstable();
        return Err(Fault::Usage(format!(
            "模块 {} 没声明工具 {}；可用：{}",
            module.manifest.id,
            name,
            if names.is_empty() {
                "（没有）".to_string()
            } else {
                names.join("、")
            }
        )));
    };
    let op = shell::tool_op(&module, name, decl);
    let head = format!("module-run --module <目录> {}", name);
    if tail.iter().any(|w| w == "--help" || w == "-h") {
        print!("{}", tool_help(&module, name, decl, &op, &head));
        return Ok(0);
    }
    let words: Vec<&str> = tail.iter().map(String::as_str).collect();
    let args_json = match shell::tool_args(decl, &op, &head, &words) {
        Ok(value) => value,
        Err(text) => {
            eprintln!("{}", text);
            return Ok(2);
        }
    };
    let payload = serde_json::to_string(&args_json)
        .map_err(|e| Fault::Failed(format!("参数 JSON 序列化失败：{}", e)))?;
    let done = crate::kernel::api::process::run_shell_to_end(
        &decl.command,
        &module.root,
        Some(payload.as_bytes()),
        TIMEOUT,
        "solomni.module-run",
    )
    .map_err(|e| Fault::Failed(format!("模块工具起不来：{}", e)))?;
    let _ = std::io::stdout().write_all(&done.stdout);
    let _ = std::io::stderr().write_all(&done.stderr);
    if done.timed_out {
        eprintln!(
            "[错误] 模块工具超时（{} 秒），已连根终止",
            TIMEOUT.as_secs()
        );
        return Ok(1);
    }
    Ok(done.code.unwrap_or(1))
}

/// 目的：决定这次用哪个模块——`--module` 优先，否则从当前目录向上找最近的 `module.yaml`。
fn resolve_root(module: Option<&Path>) -> Result<PathBuf, Fault> {
    let root = match module {
        Some(path) => {
            if path.is_file() {
                path.parent()
                    .filter(|p| p.join("module.yaml").is_file())
                    .map(Path::to_path_buf)
                    .ok_or_else(|| {
                        Fault::Usage(format!("{} 不是含 module.yaml 的模块目录", path.display()))
                    })?
            } else if path.join("module.yaml").is_file() {
                path.to_path_buf()
            } else {
                return Err(Fault::Usage(format!(
                    "{} 里没有 module.yaml（--module 要指向模块目录）",
                    path.display()
                )));
            }
        }
        None => find_up()?,
    };
    std::fs::canonicalize(&root)
        .map_err(|e| Fault::Failed(format!("模块目录读不了（{}）：{}", root.display(), e)))
}

fn find_up() -> Result<PathBuf, Fault> {
    let mut dir =
        std::env::current_dir().map_err(|e| Fault::Failed(format!("当前目录读不了：{}", e)))?;
    loop {
        if dir.join("module.yaml").is_file() {
            return Ok(dir);
        }
        if !dir.pop() {
            return Err(Fault::Usage(
                "当前目录与祖先里都没有 module.yaml；用 --module <目录> 指定一个模块目录"
                    .to_string(),
            ));
        }
    }
}

fn load_module(root: &Path) -> Result<Module, Fault> {
    let text = std::fs::read_to_string(root.join("module.yaml"))
        .map_err(|e| Fault::Failed(format!("读不了 {}/module.yaml：{}", root.display(), e)))?;
    let manifest: ModuleManifest = yaml_serde::from_str(&text)
        .map_err(|e| Fault::Failed(format!("module.yaml 非法：{}", e)))?;
    if manifest.id.trim().is_empty() {
        return Err(Fault::Failed("module.yaml 的 id 是空的".to_string()));
    }
    Ok(Module {
        manifest,
        root: root.to_path_buf(),
        private: None,
        bundled: false,
    })
}

fn list_text(module: &Module) -> String {
    let m = &module.manifest;
    let mut out = format!("{} · {}\n", m.id, m.version);
    if !m.brief.trim().is_empty() {
        out.push_str(m.brief.trim());
        out.push('\n');
    }
    out.push_str("\n工具：\n");
    if m.tools.is_empty() {
        out.push_str("  （没有声明工具）\n");
    }
    for (name, decl) in &m.tools {
        let desc = decl.desc.lines().next().unwrap_or("").trim();
        if desc.is_empty() {
            out.push_str(&format!("  {}\n", name));
        } else {
            out.push_str(&format!("  {:<20} {}\n", name, desc));
        }
    }
    out.push_str("\n用法：solomni module-run --module <目录> <工具> --help\n");
    out
}

fn tool_help(
    module: &Module,
    name: &str,
    decl: &ToolDecl,
    op: &crate::units::business::tools::api::Op,
    head: &str,
) -> String {
    let m = &module.manifest;
    let mut out = format!("{} {} · {}\n", m.id, name, m.version);
    if !decl.desc.trim().is_empty() {
        out.push_str(decl.desc.trim());
        out.push('\n');
    }
    out.push_str(&format!("用法：solomni {}\n", usage_named(op, head)));
    match &decl.params {
        None => out.push_str("参数：整段 JSON（省略 = {}）\n"),
        Some(map) if map.is_empty() => out.push_str("参数：无\n"),
        Some(map) => {
            out.push_str("参数：\n");
            for (param, schema) in map {
                out.push_str(&format!("  {}", catalog::param_row(param, schema)));
            }
        }
    }
    out.push_str("\n独立直跑：当前用户权限、无围栏、无秘密 vault；工作目录 = 模块根。\n");
    out
}
