//! 目的：启动相命令的执行——把一次调用（命令名 + 操作数）翻成系统维护单元的一次调用，并打回执、给退出码。
//! 管：写操作的就地确认、回执排版（人读或 --json）、退出码。
//! 不管：命令有哪些（在 各单元的 commands.yaml）、操作数怎么解析（旗语与位置参数由命令声明派生，见 `tools::domain::op`）、
//!   业务规则与确认门槛的判据（在 system 能力）、装配（在 entry::assembly）。
//! 联动：命令行由 main 调 `run`（没人可问，缺 --yes 只预览）；转录中心由 presentation::cli 调 `run_asked` 并接管确认；两端一致性由 src/tests/commands.rs 锁死。

use serde_json::{Value, json};

use crate::units::business::maintenance::storage::api::{CleanOutcome, GcReport};
use crate::units::business::system::api::JobState;
use crate::units::business::system::api::{
    BuildRequest, EnsureRequest, Fault, GcRequest, ResetRequest, SetupMode, System, UpdateRequest,
};
use crate::units::business::tools::api::{ArgFault, Op, arg_fault_text, parse_op};

/// 目的：写操作要人点头时，由谁来问——命令行上没人可问，转录中心里就地一问。
/// 约束：返回 false 表示没有明确点头（空输入、No、读不到输入都算没点头）。
pub(crate) trait Ask {
    /// 目的：这次调用背后有没有可问的人。
    /// 约束：没有时**不能问、也不能改写退出码**——命令行上「缺 --yes 只预览（退出码 2）」是既有契约。
    fn anyone(&self) -> bool;
    /// 参数：`question` 是一句包含后果与写法的问话（结尾的 [y/N] 由实现自己排版）。
    fn confirm(&mut self, question: &str) -> bool;
}

/// 目的：命令行入口的确认——没有交互对象，一律不点头（缺 --yes 就照旧只预览，退出码 2）。
pub(crate) struct NeverAsk;

impl Ask for NeverAsk {
    fn anyone(&self) -> bool {
        false
    }

    fn confirm(&mut self, _question: &str) -> bool {
        false
    }
}

/// 目的：一次启动相命令的入口——回执已经打完，只差退出码。
/// 参数：`op` 是命令表里那一条（决定收哪些旗语、怎么校验）；`json` 为真时回执改成一行 JSON。
/// 约束：命令行上没人可问，写操作缺 `--yes` 就只给预览（行为与只有命令行入口时一致）。
pub(crate) fn run(op: &Op, operands: &[String], system: &dyn System, json: bool) -> i32 {
    run_asked(op, operands, system, json, &mut NeverAsk, true)
}

/// 目的：一次启动相命令的完整入口——解析、确认、执行、回执。
/// 参数：`ask` 用来就地确认写操作；`writes` 为假表示此刻不该写（有会话在跑），只给预览。
/// 返回：0 成功；1 执行失败；2 用法或确认门槛不对。
pub(crate) fn run_asked(
    op: &Op,
    operands: &[String],
    system: &dyn System,
    json: bool,
    ask: &mut dyn Ask,
    writes: bool,
) -> i32 {
    let words: Vec<&str> = operands.iter().map(String::as_str).collect();
    let mut args = match parse_op(op, &words) {
        Ok(v) => v,
        Err(fault) => {
            errln!("[用法] {}", fault_text(op, &fault));
            return 2;
        }
    };
    if needs_confirm(op, &args) {
        if !writes {
            // 有会话在跑：写操作会让它的工作目录跟着变，只给预览。
            errln!("[提示] 有会话正在跑：{} 这次只给预览，等它跑完再来", op.id);
            set_yes(&mut args, false);
            return run_once(op, system, &args, json, ask);
        }
        if !yes(&args) {
            if !ask.anyone() {
                // 命令行：没人可问，照旧跑一遍不带确认的版本（只预览 / 只报门槛）。
                return run_once(op, system, &args, json, ask);
            }
            // 先跑一遍不带确认的版本：预览 / dry-run / 门槛提示就是这一遍的输出。
            let _ = run_once(op, system, &args, json, &mut *ask);
            if !ask.confirm(&question(op, &args)) {
                errln!("[提示] 已取消，没有执行（命令行里用 --yes 直接确认）");
                return 0;
            }
            set_yes(&mut args, true);
        }
    }
    run_once(op, system, &args, json, ask)
}

/// 目的：一个参数的值（字符串形）：没给、或声明里没这个参数，都算没有。
fn text(args: &Value, name: &str) -> Option<String> {
    args.get(name).and_then(Value::as_str).map(str::to_string)
}

/// 目的：布尔参数（含确认门槛的 `yes`）：没给就是假。
fn yes(args: &Value) -> bool {
    args.get("yes").and_then(Value::as_bool).unwrap_or(false)
}

/// 目的：改写确认门槛（有会话在跑时强制降级为预览）。
fn set_yes(args: &mut Value, on: bool) {
    if let Some(map) = args.as_object_mut() {
        map.insert("yes".to_string(), Value::Bool(on));
    }
}

/// 目的：参数错误的人话（与动作面同一套措辞，见 `tools::domain::systool`）。
fn fault_text(op: &Op, fault: &ArgFault) -> String {
    arg_fault_text(&op.id, &op.schema, fault)
}

/// 目的：这条命令这次会不会写（写了才要确认）——判据在命令自己身上，不在参数解析里。
fn needs_confirm(op: &Op, args: &Value) -> bool {
    match op.id.as_str() {
        "provision" => text(args, "reset").is_some() || text(args, "ensure").is_some(),
        "update" => true,
        "gc" => true,
        _ => false,
    }
}

/// 目的：确认问话——说清要动什么，不重复回执里已经打过的细节。
fn question(op: &Op, args: &Value) -> String {
    match op.id.as_str() {
        "gc" => match text(args, "category") {
            Some(c) => format!("确认清理存储类别 {}？[y/N]", c),
            None => "确认按策略回收存储？[y/N]".to_string(),
        },
        "update" => "确认下载并应用可用更新？[y/N]".to_string(),
        // 会要求确认的写命令只有 gc / provision，而 provision 的写只来自 --reset 或 --ensure。
        _ => match text(args, "reset") {
            Some(guest) => format!("确认还原虚拟根 {}？会删掉它里面的状态并重建 [y/N]", guest),
            None => "确认从网络下载并补齐依赖？[y/N]".to_string(),
        },
    }
}

/// 目的：按命令名分派到各命令的执行（已解析好操作数，确认与否已定）。
/// 参数：`ask` 只有 `setup` 用——写用户 shell rc 前的一问（其余确认门槛在 `run_asked` 里已经处理完）。
fn run_once(op: &Op, system: &dyn System, args: &Value, json: bool, ask: &mut dyn Ask) -> i32 {
    match op.id.as_str() {
        "doctor" => {
            outln!("{}", pretty(&system.doctor()));
            0
        }
        "storage" => match system.storage() {
            Ok(v) => {
                outln!("{}", pretty(&v));
                0
            }
            Err(f) => fail("[存储]", f, json),
        },
        "provision" => provision(system, args, json),
        "update" => update(system, args, json),
        "gc" => gc(system, args, json),
        "build" => build(system, args, json),
        "setup" => setup(system, args, json, ask),
        other => {
            errln!("这个启动命令还没有执行入口：{}", other);
            1
        }
    }
}

/// 目的：`--provision`：带 --reset 就还原虚拟根，带 --ensure 就补齐，都没有就报状态。
fn provision(system: &dyn System, args: &Value, json: bool) -> i32 {
    if let Some(guest) = text(args, "reset") {
        let req = ResetRequest {
            guest: guest.clone(),
            confirm: yes(args),
        };
        let mut lines: Vec<String> = Vec::new();
        let mut on_line = |line: &str| {
            lines.push(line.to_string());
            if !json {
                errln!("[依赖补齐] {}", line);
            }
        };
        return match system.reset(req, &mut on_line) {
            Ok(report) => {
                if json {
                    outln!("{}", pretty(&json!({ "guest": guest, "report": report })));
                } else {
                    print_gc(&report);
                }
                0
            }
            Err(f) => fail("[依赖补齐]", f, json),
        };
    }
    if let Some(spec) = text(args, "ensure") {
        let req = EnsureRequest {
            spec: if spec.is_empty() { None } else { Some(spec) },
            confirm: yes(args),
        };
        let mut lines: Vec<String> = Vec::new();
        let mut on_line = |line: &str| {
            lines.push(line.to_string());
            if !json {
                outln!("[依赖补齐] {}", line);
            }
        };
        return match system.ensure(req, &mut on_line) {
            Ok(()) => {
                if json {
                    outln!("{}", pretty(&json!({ "ensured": true, "lines": lines })));
                } else {
                    outln!("[依赖补齐] 完成");
                }
                0
            }
            Err(f) => fail("[依赖补齐]", f, json),
        };
    }
    match system.provision() {
        Ok(v) => {
            outln!("{}", pretty(&v));
            0
        }
        Err(f) => fail("[依赖检查]", f, json),
    }
}

/// 目的：`system update`：默认只报可更新部件；`--yes` 才确认安装 guest-tools / solomni-mini。
fn update(system: &dyn System, args: &Value, json: bool) -> i32 {
    let req = UpdateRequest {
        component: text(args, "component"),
        confirm: yes(args),
    };
    let mut lines: Vec<String> = Vec::new();
    let mut on_line = |line: &str| {
        lines.push(line.to_string());
        if !json {
            outln!("[更新] {}", line);
        }
    };
    match system.update(req, &mut on_line) {
        Ok(mut v) => {
            if json {
                v["lines"] = json!(lines);
                outln!("{}", pretty(&v));
            } else {
                print_update(&v);
            }
            0
        }
        Err(f) => fail("[更新]", f, json),
    }
}

/// 目的：`system update` 的人读回执：候选、哪些能由本命令安装、本次实际装了什么。
fn print_update(v: &Value) {
    let rows = v["available"].as_array();
    if rows.is_none_or(|r| r.is_empty()) {
        outln!("[更新] 全部已是最新。");
        return;
    }
    outln!("[更新] 可用更新：");
    for row in rows.into_iter().flatten() {
        let id = row["component"].as_str().unwrap_or("?");
        let label = match id {
            "guest" => "基础虚拟根",
            "guest-tools" => "guest-tools",
            "solomni-mini" => "solomni-mini",
            other => other,
        };
        let from = row["current"].as_str().unwrap_or("?");
        let to = row["candidate"].as_str().unwrap_or("?");
        let size = row["size"].as_u64().unwrap_or(0) / (1024 * 1024);
        if row["actionable"].as_bool() == Some(false) {
            outln!(
                "  {label} {from} → {to}（{}）",
                row["note"].as_str().unwrap_or("")
            );
        } else {
            outln!("  {label} {from} → {to}（{size} MiB）");
        }
    }
    let applied = v["applied"].as_array();
    if applied.is_some_and(|a| !a.is_empty()) {
        let ids: Vec<&str> = applied
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        outln!("[更新] 已安装：{}", ids.join("、"));
    } else if v["preview"].as_bool() == Some(true) {
        outln!("[更新] 这是检查，没有改动；加 --yes 确认后才会下载并安装可更新的部件。");
    }
}

/// 目的：`--gc`：给了类别就清那一类，否则按策略回收；缺 --yes 时只预览（退出码 2）。
fn gc(system: &dyn System, args: &Value, json: bool) -> i32 {
    if let Some(cat) = text(args, "category").filter(|_| !yes(args)) {
        return gc_preview(system, &cat, json);
    }
    let req = GcRequest {
        kind: text(args, "category"),
        guest: text(args, "guest"),
        module: text(args, "module"),
        confirm: yes(args),
    };
    match system.gc(req) {
        Ok(CleanOutcome::Report(report)) => {
            if json {
                outln!(
                    "{}",
                    pretty(&serde_json::to_value(&report).unwrap_or_default())
                );
            } else {
                print_gc(&report);
            }
            0
        }
        Ok(CleanOutcome::Started(state)) => wait_job(system, state, json),
        Err(f) => fail("[存储]", f, json),
    }
}

/// 目的：带类别但不带 --yes 时的预览——只报这一类现在有多少，缺省退出码 2 表示「还差一次确认」。
fn gc_preview(system: &dyn System, category: &str, json: bool) -> i32 {
    let report = match system.storage() {
        Ok(v) => v,
        Err(f) => return fail("[存储]", f, json),
    };
    let hit = report
        .get("categories")
        .and_then(|c| c.as_array())
        .and_then(|list| {
            list.iter()
                .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(category))
        });
    if json {
        let body = json!({
            "preview": true,
            "category": category,
            "report": hit.cloned().unwrap_or(serde_json::Value::Null),
        });
        outln!("{}", pretty(&body));
        return 2;
    }
    outln!("[存储] 预览模式：确认后加 --yes 才会清理 {}", category);
    if let Some(c) = hit {
        outln!(
            "[存储] {}：{} 字节 / {} 项",
            c.get("label").and_then(|v| v.as_str()).unwrap_or(category),
            c.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0),
            c.get("items")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0)
        );
    }
    2
}

/// 目的：后台作业起来后等它跑完（CLI 没有旁路事件通道，只能轮询状态快照）。
fn wait_job(system: &dyn System, mut state: JobState, json: bool) -> i32 {
    let mut shown = 0usize;
    loop {
        if !json {
            for line in state.lines.iter().skip(shown) {
                outln!("[存储] {}", line);
            }
        }
        shown = shown.max(state.lines.len());
        if !state.running {
            break;
        }
        if state.error.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        state = system.job();
    }
    if json {
        outln!(
            "{}",
            pretty(
                &json!({ "job": { "running": state.running, "lines": state.lines, "error": state.error } })
            )
        );
    }
    match state.error {
        Some(e) => {
            errln!("[存储] {}", e);
            1
        }
        None => 0,
    }
}

/// 目的：`setup`：便携维护（PATH shim、用户 shell rc 与围栏机器级预授）——省略模式就只报状态。
/// 约束：状态是只读回执，人读与 `--json` 打同一份 JSON；写入类模式的进度行带 `[便携]` 前缀；
///   `fence` / `all` 预授成功后把 `sandbox.machine.windows.write_acl` 记进设置。
/// 参数：写用户 shell rc 前经 `confirm` 问答——`SOLOMNI_SETUP_YES=1/0` 显式定档（同 `SOLOMNI_FENCE_WRITE` 口径），
///   否则由转录中心的就地一问说了算（命令行直跑没人可问，按没确认走回执指引）；Windows 后端不消费它。
fn setup(system: &dyn System, args: &Value, json: bool, ask: &mut dyn Ask) -> i32 {
    let raw = text(args, "mode").unwrap_or_default();
    let Some(mode) = SetupMode::parse(&raw) else {
        return fail(
            "[便携]",
            Fault::usage(format!(
                "未知的 setup 模式「{}」；可用：{}",
                raw,
                SetupMode::list()
            )),
            json,
        );
    };
    let mut on_line = |line: &str| {
        if !json {
            outln!("[便携] {}", line);
        }
    };
    let mut confirm = |question: &str| -> bool {
        // 呈现层可读宿主环境（同一环境的 `TERM` 判定也在这里），不为一个开关绕道 kernel 入站面。
        match std::env::var("SOLOMNI_SETUP_YES").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => ask.confirm(question),
        }
    };
    match system.setup(mode, &mut on_line, &mut confirm) {
        Ok(v) => {
            if json {
                outln!("{}", pretty(&v));
            } else if mode == SetupMode::Status {
                print_setup(&v);
            }
            0
        }
        Err(f) => fail("[便携]", f, json),
    }
}

/// 目的：`setup status` 的人读排版——平台与根、PATH 入口、围栏预授缺项，只从回执里取。
fn print_setup(v: &Value) {
    for line in setup_lines(v) {
        outln!("{}", line);
    }
}

/// 目的：`setup status` 的人读行（人读）：只从回执里取，缺字段按「没有」显示；unix 的 shell rc 目标逐条追加。
pub(crate) fn setup_lines(v: &Value) -> Vec<String> {
    let text = |a: &str, b: &str| -> String {
        v.get(a)
            .and_then(|x| x.get(b))
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let flag = |a: &str, b: &str| -> bool {
        v.get(a)
            .and_then(|x| x.get(b))
            .and_then(|x| x.as_bool())
            .unwrap_or(false)
    };
    let ord = |yes: bool, yes_text: &str, no_text: &str| -> String {
        if yes {
            yes_text.to_string()
        } else {
            no_text.to_string()
        }
    };
    let missing = v
        .get("fence")
        .and_then(|f| f.get("missing"))
        .and_then(|m| m.as_array())
        .map_or(0, |a| a.len());
    let mut lines = vec![
        format!(
            "[便携] 平台：{}  根：{}",
            v.get("platform")
                .and_then(|x| x.as_str())
                .unwrap_or_default(),
            v.get("root").and_then(|x| x.as_str()).unwrap_or_default()
        ),
        format!(
            "[便携] PATH 入口：{}（目录在：{}；shim：{}；shim 最新：{}）",
            text("path", "bin"),
            ord(flag("path", "has_bin"), "是", "否"),
            ord(flag("path", "shim_present"), "在", "没写"),
            ord(flag("path", "shim_current"), "是", "否")
        ),
        format!(
            "[便携] 围栏预授：{}（缺 {} 处）",
            ord(flag("fence", "ready"), "已就绪", "未就绪"),
            missing
        ),
    ];
    if let Some(targets) = v
        .get("path")
        .and_then(|p| p.get("targets"))
        .and_then(Value::as_array)
    {
        for t in targets {
            let field = |k: &str| {
                t.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            if let Some(e) = t.get("error").and_then(Value::as_str) {
                lines.push(format!("[便携] shell rc：探测失败：{e}"));
                continue;
            }
            lines.push(format!(
                "[便携] shell rc：{}（{} 方言；块：{}；最新：{}）",
                field("file"),
                field("dialect"),
                ord(
                    t.get("hasBlock").and_then(Value::as_bool).unwrap_or(false),
                    "在",
                    "没写"
                ),
                ord(
                    t.get("current").and_then(Value::as_bool).unwrap_or(false),
                    "是",
                    "否"
                )
            ));
        }
    }
    lines
}

/// 目的：`--build`：在宿主或某个虚拟根里跑模块声明的构建。
fn build(system: &dyn System, args: &Value, json: bool) -> i32 {
    // 模块 id 在声明里是必填，parse 已经挡住缺参；这里只是取值。
    let module = text(args, "module").unwrap_or_default();
    let guest = text(args, "guest");
    if guest.as_deref().is_some_and(|g| g.trim().is_empty()) {
        errln!("[构建] --guest 要给虚拟根名（`.vm/guest/<名>`）");
        return 2;
    }
    let req = BuildRequest {
        module: module.clone(),
        guest,
    };
    match system.build(req) {
        Ok(b) if json => {
            outln!(
                "{}",
                pretty(&json!({
                    "module": b.module,
                    "target": b.target,
                    "skipped": b.skipped,
                    "output": b.output,
                }))
            );
            0
        }
        Ok(b) if b.skipped => {
            outln!("[构建] {} 在目标 {} 上已是最新，跳过", module, b.target);
            0
        }
        Ok(b) => {
            out!("{}", b.output);
            outln!("[构建] {} 构建完成（目标 {}）", module, b.target);
            0
        }
        Err(f) => fail("[构建]", f, json),
    }
}

/// 目的：一次失败的收尾——打一行带域前缀的话，按失败自己的码退出；`--json` 时改成一行 JSON。
fn fail(prefix: &str, fault: Fault, json: bool) -> i32 {
    if json {
        errln!(
            "{}",
            pretty(&json!({ "error": fault.message, "code": fault.code, "domain": prefix }))
        );
        return fault.code;
    }
    errln!("{} {}", prefix, fault.message);
    fault.code
}

/// 目的：机器可读回执的排版（缩进 JSON，便于人读也便于管道取字段）。
fn pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// 目的：打印一次回收报告（人类可读；不打印机器路径）。
pub(crate) fn print_gc(r: &GcReport) {
    if r.actions.is_empty() {
        outln!(
            "[存储] {}；当前 {} 字节",
            if r.applied {
                "没有可回收项"
            } else {
                "没有候选"
            },
            r.before_bytes
        );
        return;
    }
    for a in &r.actions {
        outln!(
            "[存储] {} {}：{}（{}）{}",
            if a.applied { "回收" } else { "可回收" },
            a.category,
            a.label,
            a.bytes,
            a.error.clone().unwrap_or_else(|| a.reason.clone())
        );
    }
    outln!("[存储] 释放 {} 字节；仍超限={}", r.freed_bytes, r.over_cap);
}
