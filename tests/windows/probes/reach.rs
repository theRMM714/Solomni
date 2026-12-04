//! 目的：外部进程围栏的**可达范围契约**在 Windows 上的真机证据（T4）。
//! 管：授权过的容器里 PATH 名解释器目录可达、模块内程序与数据可达（正对照）、模块外绝对路径程序不可达、
//!   模块外数据读不到（`READ-DENIED`）。
//! 不管：容器机制本身（`probes/container.rs`）、能力 SID 的可授权性（`probes/capability.rs`）、
//!   授权策略与台账（`src/kernel/detail/confine/`）；本机写不了授权或容器跑不起来时如实打 `[探针]` 跳过。
//! 联动：`src/kernel/detail/confine/windows.rs` 的 `prepare_fence`（解释器目录按命令的首个程序 token 授）、
//!   `src/units/business/tools/domain/fence.rs` 的 `standalone`（模块只读 + 私有区可写）；
//!   node run-tests.js --fence-live。

use crate::probe::{
    fence_cleanup, job_json_tree, prepare_fence, prepare_was_refused, run_launcher, runtime_env,
    scratch, skip_unless_live,
};

/// 目的：断言失败时把「这条命令的解释器落在哪、那一级 ACL 长什么样」一并交出来——真机失败只在
///   CI 日志里看得到，没有这些就只能靠猜。不参与判定，只在消息里出现。
fn interpreter_note(spec: &str, command: &str) -> String {
    let path = runtime_env(spec, command)
        .into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v)
        .unwrap_or_default();
    let hits: Vec<std::path::PathBuf> = std::env::split_paths(std::ffi::OsStr::new(&path))
        .filter(|d| d.to_string_lossy().to_ascii_lowercase().contains("node"))
        .collect();
    if hits.is_empty() {
        return "容器 PATH 里没有含 node 的项".to_string();
    }
    let mut out = format!("容器 PATH 里含 node 的项 {} 处", hits.len());
    for dir in hits.iter().take(2) {
        let exe = dir.join("node.exe");
        out.push_str(&format!("；{} → {}", dir.display(), acl_note(dir)));
        if exe.is_file() {
            out.push_str(&format!("；node.exe → {}", acl_note(&exe)));
        }
    }
    out
}

/// 目的：读一条路径上的 ACE 原文，只给诊断消息用。
/// 约束：取不到就如实说取不到，不猜也不静默；只在断言失败时调用（会起 icacls）。
fn acl_note(path: &std::path::Path) -> String {
    match std::process::Command::new("icacls").arg(path).output() {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
            flat.chars().take(400).collect()
        }
        Ok(o) => format!("icacls 退出码 {:?}", o.status.code()),
        Err(e) => format!("icacls 起不来：{}", e),
    }
}

/// 模块内的正向探针：打印得出来就说明解释器目录与模块目录都可达。
const PROBE_JS: &str = "process.stdout.write(\"PROBE-OK\\n\");\n";
/// 模块内的批处理：正对照——批处理在容器里本来跑得起来，跑不起来就分不清是路径问题还是机制问题。
const INSIDE_CMD: &str = "@echo INSIDE-OK\r\n";
/// 模块外的批处理：绝对路径落在授权之外，不该被执行。
const OUTSIDE_CMD: &str = "@echo OUTSIDE-OK\r\n";
/// 同一个进程里先读模块内数据（正对照）再读模块外数据（应当被拒）：排除「脚本本身就没跑起来」。
const READ_OUTSIDE_JS: &str = r#"
const fs = require("fs");
const [inside, outside] = process.argv.slice(2);
process.stdout.write(fs.readFileSync(inside, "utf8").includes("INSIDE-DATA") ? "INSIDE-OK\n" : "INSIDE-BAD\n");
try {
  fs.readFileSync(outside, "utf8");
  process.stdout.write("OUTSIDE-READ\n");
} catch (e) {
  process.stdout.write("READ-DENIED\n");
}
"#;

/// 目的：【真机】授权过的容器里，可达范围就是运行期派生的那一份：模块源码只读、私有区可写，
///   解释器按 PATH 名可达，模块外的程序与数据都够不着。
/// 约束：会写本机目录 ACL 与建 AppContainer profile，只在 `--fence-live` 下跑；缺环境记 `[探针]`（不是通过）。
#[test]
fn module_programs_and_data_stay_inside_the_fence() {
    if skip_unless_live("module_programs_and_data_stay_inside_the_fence") {
        return;
    }
    let root = scratch("fence-reach");
    let cleanup = fence_cleanup(&root);
    let module = root.join("module");
    let tools = module.join("tools");
    let userdata = root.join("userdata");
    let outside = root.join("outside");
    for dir in [&tools, &userdata, &outside] {
        std::fs::create_dir_all(dir).expect("建夹具目录");
    }
    // 模块自带 package.json：node 找最近包配置时会一路往上走到仓库根（围栏外），那里读不到就把
    // 工具脚本判成 ERR_INVALID_PACKAGE_CONFIG——真实模块也是自带清单的，夹具不该漏这一件。
    std::fs::write(module.join("package.json"), "{\"type\":\"commonjs\"}\n").expect("写模块清单");
    std::fs::write(tools.join("probe.js"), PROBE_JS).expect("写模块内探针");
    std::fs::write(tools.join("read_outside.js"), READ_OUTSIDE_JS).expect("写越界读探针");
    std::fs::write(tools.join("inside.cmd"), INSIDE_CMD).expect("写模块内批处理");
    std::fs::write(tools.join("inside.txt"), "INSIDE-DATA\n").expect("写模块内数据");
    std::fs::write(outside.join("run.cmd"), OUTSIDE_CMD).expect("写模块外批处理");
    std::fs::write(outside.join("secret.txt"), "OUTSIDE-SECRET\n").expect("写模块外数据");

    // 运行期形态（`tools` 单元的 standalone 派生）：模块根只读、私有区可写、HOME 就是私有区。
    // product_home 必须是夹具根：台账与容器临时目录落在那里，收尾才按同一个根撤回。
    let spec = job_json_tree(
        std::slice::from_ref(&userdata),
        std::slice::from_ref(&module),
        &module,
        "fence-reach",
        true,
        Some(&root),
    );

    // 授权是产品那一步做的（`--fence-prepare`）：解释器目录按命令的首个程序 token 授。
    let first = "node tools\\probe.js";
    let (gcode, gout, gerr) = prepare_fence(&spec, first);
    if prepare_was_refused(&gerr) {
        eprintln!(
            "[探针] 本机写不了围栏授权，跳过可达范围契约：{}",
            gerr.trim()
        );
        return;
    }
    assert_eq!(gcode, Some(0), "围栏授权应当授上：{}{}", gout, gerr);

    // ① PATH 名解释器目录可达：`node` 是裸名，授权这一步把它的安装根写进了本机 ACL。
    let (code, out, err) = run_launcher(&spec, first);
    assert_eq!(
        code,
        Some(0),
        "PATH 名解释器应当跑得起来（授权注记：{}；{}）：{}{}",
        gerr.trim(),
        interpreter_note(&spec, first),
        out,
        err
    );
    assert!(
        out.contains("PROBE-OK"),
        "模块内的工具脚本应当跑起来：{}{}",
        out,
        err
    );

    // ② 正对照：同一个容器里模块内的批处理跑得起来——③ 的失败才只能归因于「路径在授权之外」。
    let (code, out, err) = run_launcher(&spec, "tools\\inside.cmd");
    assert_eq!(
        code,
        Some(0),
        "模块内的批处理应当跑得起来（正对照）：{}{}",
        out,
        err
    );
    assert!(
        out.contains("INSIDE-OK"),
        "模块内批处理应当输出 INSIDE-OK：{}{}",
        out,
        err
    );

    // ③ 模块外绝对路径程序不可达：绝对路径 token 不在「要授的解释器」之列，容器读不到那个文件。
    let outside_program = outside.join("run.cmd");
    let outside_command = format!("\"{}\"", outside_program.display());
    let (code, out, err) = run_launcher(&spec, &outside_command);
    assert_ne!(code, Some(0), "模块外的程序不该跑得起来：{}{}", out, err);
    assert!(
        !out.contains("OUTSIDE-OK"),
        "模块外的程序不该被执行：{}{}",
        out,
        err
    );

    // ④ 模块外数据读不到：同一进程里先读模块内（正对照）再读模块外（应当被拒）。
    let read = format!(
        "node tools\\read_outside.js tools\\inside.txt \"{}\"",
        outside.join("secret.txt").display()
    );
    let (code, out, err) = run_launcher(&spec, &read);
    assert_eq!(code, Some(0), "越界读探针本身应当跑完：{}{}", out, err);
    assert!(
        out.contains("INSIDE-OK"),
        "模块内数据应当读得到（正对照）：{}{}",
        out,
        err
    );
    assert!(
        out.contains("READ-DENIED"),
        "模块外数据应当读不到：{}{}",
        out,
        err
    );
    assert!(
        !out.contains("OUTSIDE-READ"),
        "模块外数据不该被读出来：{}{}",
        out,
        err
    );

    cleanup
        .clean_now()
        .expect("围栏可达范围夹具应当按根收尾成功");
}
