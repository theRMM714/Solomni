//! 目的：运行包管理的一次性 CLI handler（runtime list / install / remove）——只给人用。
//! 管：把 RuntimePackageOps 的 JSON 结果排成人读回执与预览退出码。
//! 不管：命令声明与注册（在 cli_commands.rs）、用例（service/packages.rs）、终端排版框架。
//! 联动：cli_commands.rs 的 register_command_handlers 绑定这三个名字。

use super::cli_commands::CliCommandHost;
use super::cli_commands::text;
use serde_json::Value;
/// 目的：运行包列表的人读排版（JSON 原样走 `--json`，这里只排人读行）。
fn runtime_list_lines(v: &Value) -> Vec<String> {
    fn strs(v: &Value, key: &str) -> Vec<String> {
        v.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
    fn size(n: u64) -> String {
        if n >= 1024 * 1024 {
            format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
        } else {
            format!("{} B", n)
        }
    }
    let mut lines = vec![format!(
        "依赖文件夹：{}",
        v.get("dir").and_then(Value::as_str).unwrap_or("")
    )];
    let packages = v
        .get("packages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if packages.is_empty() {
        lines.push("（还没有安装运行包）".to_string());
    }
    for p in &packages {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("");
        let version = p.get("version").and_then(Value::as_str).unwrap_or("");
        let bytes = p.get("bytes").and_then(Value::as_u64).unwrap_or(0);
        let files = p.get("files").and_then(Value::as_u64).unwrap_or(0);
        let manual = p.get("manual").and_then(Value::as_bool).unwrap_or(false);
        lines.push(format!(
            "{id} {version}  ·  {} · {} 个文件{}",
            size(bytes),
            files,
            if manual {
                "（手工投放，无安装记录）"
            } else {
                ""
            }
        ));
        let declarers = strs(p, "declarers");
        if !declarers.is_empty() {
            lines.push(format!("  声明模块：{}", declarers.join("、")));
        }
        let used = strs(p, "usedBy");
        if !used.is_empty() {
            lines.push(format!("  正在使用：{}", used.join("、")));
        }
        let pinned = strs(p, "pinnedBy");
        if !pinned.is_empty() {
            lines.push(format!("  定版会话：{}", pinned.join("、")));
        }
        if let Some(src) = p.get("source").and_then(Value::as_str) {
            lines.push(format!("  来源：{src}"));
        }
    }
    let rejected = strs(v, "rejected");
    if !rejected.is_empty() {
        lines.push("拒收的运行包目录：".to_string());
        for r in rejected {
            lines.push(format!("  · {r}"));
        }
    }
    lines
}

/// 目的：`runtime list`：列已装的运行包（事实来自同一份 Library + install.json）。
pub(super) fn runtime_list_cmd(ctx: &dyn CliCommandHost, json: bool) -> i32 {
    match ctx.runtime_package_ops().runtime_package_list() {
        Err(e) => {
            ctx.emit_line(&format!("[错误] {e}"));
            1
        }
        Ok(v) => {
            if json {
                ctx.emit_line(&serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                for line in runtime_list_lines(&v) {
                    ctx.emit_line(&line);
                }
            }
            0
        }
    }
}

fn value_strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// 目的：`runtime install`：yes 为假只给安装计划（退出码 2 表示还没确认）；yes 真才写盘。
pub(super) fn runtime_install_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool) -> i32 {
    let Some(source) = text(args, "source") else {
        ctx.emit_line("[用法] runtime install <来源> [--sha256 <hex>] [--yes]");
        return 2;
    };
    let sha = text(args, "sha256");
    let yes = args.get("yes").and_then(Value::as_bool).unwrap_or(false);
    match ctx
        .runtime_package_ops()
        .runtime_install(&source, sha.as_deref(), yes)
    {
        Err(e) => {
            ctx.emit_line(&format!("[错误] {e}"));
            1
        }
        Ok(v) => {
            let status = v.get("status").and_then(Value::as_str).unwrap_or("");
            let problems = value_strings(&v, "problems");
            if json {
                ctx.emit_line(&serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                let id = v.get("id").and_then(Value::as_str).unwrap_or("");
                let version = v.get("version").and_then(Value::as_str).unwrap_or("");
                match status {
                    "preview" => {
                        ctx.emit_line(&format!("安装计划：{id} {version}"));
                        if v.get("alreadyInstalled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            ctx.emit_line("  已装同版本且内容一致：重装幂等，不会改动");
                        }
                        for w in value_strings(&v, "warnings") {
                            ctx.emit_line(&format!("  提示：{w}"));
                        }
                        for p in &problems {
                            ctx.emit_line(&format!("  阻止：{p}"));
                        }
                        ctx.emit_line("加 --yes 才会写入");
                    }
                    "installed" => {
                        ctx.emit_line(&format!("已安装 {id} {version}"));
                        ctx.emit_line("新会话现在可以定版到它；已装配的会话重新启用后生效。");
                    }
                    "unchanged" => {
                        ctx.emit_line(&format!("已安装且内容一致，没有改动：{id} {version}"));
                    }
                    _ => ctx.emit_line(&format!("未知安装状态：{status}")),
                }
            }
            if status == "preview" {
                if problems.is_empty() { 2 } else { 1 }
            } else {
                0
            }
        }
    }
}

/// 目的：`runtime remove`：yes 为假只给预览；被占用时（yes 真）返回错误并点名。
pub(super) fn runtime_remove_cmd(ctx: &dyn CliCommandHost, args: &Value, json: bool) -> i32 {
    let Some(id) = text(args, "id") else {
        ctx.emit_line("[用法] runtime remove <id> <version> [--yes]");
        return 2;
    };
    let Some(version) = text(args, "version") else {
        ctx.emit_line("[用法] runtime remove <id> <version> [--yes]");
        return 2;
    };
    let yes = args.get("yes").and_then(Value::as_bool).unwrap_or(false);
    match ctx.runtime_package_ops().runtime_remove(&id, &version, yes) {
        Err(e) => {
            ctx.emit_line(&format!("[错误] {e}"));
            1
        }
        Ok(v) => {
            let status = v.get("status").and_then(Value::as_str).unwrap_or("");
            if json {
                ctx.emit_line(&serde_json::to_string_pretty(&v).unwrap_or_default());
            } else if status == "preview" {
                ctx.emit_line(&format!("卸载预览：{id} {version}"));
                for w in value_strings(&v, "warnings") {
                    ctx.emit_line(&format!("  提示：{w}"));
                }
                let blockers = value_strings(&v, "blockers");
                if blockers.is_empty() {
                    ctx.emit_line("可以卸载；加 --yes 才会删除");
                } else {
                    ctx.emit_line(&format!("现在不能卸载：{id} 正在使用"));
                    for b in &blockers {
                        ctx.emit_line(&format!("  - {b}"));
                    }
                }
            } else if status == "removed" {
                ctx.emit_line(&format!(
                    "已卸载 {id} {version}（释放 {} 字节）",
                    v.get("freedBytes").and_then(Value::as_u64).unwrap_or(0)
                ));
            }
            if status == "preview" { 2 } else { 0 }
        }
    }
}
