//! 目的：外部进程围栏的**可达范围契约**在 Windows 上的真机证据（T4）。
//! 管：授权过的容器里 PATH 名解释器目录可达、模块内程序与数据可达（正对照）、模块外绝对路径程序不可达、plain 共享树可写、
//!   模块外数据读不到（`READ-DENIED`）；解释器用夹具自备的那一份（PATH 上共享的 node 目录会被同一批
//!   真机用例并发授权与还原，不能当成稳定输入）。
//! 不管：容器机制本身（`probes/container.rs`）、能力 SID 的可授权性（`probes/capability.rs`）、
//!   授权策略与台账（`crates/kernel/src/kernel/detail/confine/`）；本机写不了授权或容器跑不起来时如实打 `[探针]` 跳过。
//! 联动：`crates/kernel/src/kernel/detail/confine/windows.rs` 的 `prepare_fence`（解释器目录按命令的首个程序 token 授）、
//!   `src/units/business/tools/domain/fence.rs` 的 `standalone`（模块只读 + 私有区可写）；
//!   node run-tests.js --fence-live。

use crate::probe::{
    fence_cleanup, job_json_tree, prepare_fence_env, prepare_was_refused, run_launcher_env,
    scratch, skip_unless_live,
};

/// 目的：断言失败时把「这条命令的解释器落在哪、那一级 ACL 长什么样」一并交出来——真机失败只在
///   CI 日志里看得到，没有这些就只能靠猜。不参与判定，只在消息里出现。
fn interpreter_note(bindir: &std::path::Path, path_env: &str) -> String {
    let mut out = format!("夹具解释器目录 {} → {}", bindir.display(), acl_note(bindir));
    let exe = bindir.join("node.exe");
    if exe.is_file() {
        out.push_str(&format!("；node.exe → {}", acl_note(&exe)));
    }
    let hits = std::env::split_paths(std::ffi::OsStr::new(path_env))
        .filter(|d| d.to_string_lossy().to_ascii_lowercase().contains("node"))
        .count();
    out.push_str(&format!("；容器 PATH 里含 node 的项 {} 处", hits));
    out
}

/// 目的：夹具自备解释器——PATH 上的 node 在共享的机器级目录里，同一批真机用例会并发地给它
///   授权与还原；探针把 node 拷进自己的夹具、PATH 钉到夹具里的那一份，授权与运行看到的才是
///   同一份解释器（否则会授一个目录、容器里跑另一个，表现成 Access is denied）。
/// 约束：必须**复制**，不能硬链接——硬链接与原文件共享同一个安全描述符，别的用例对原文件写 ACE 会
///   连带影响夹具（真机踩过：夹具刚判「已覆盖」、别人一收尾就变成 Access is denied），而且夹具授权
///   还会反过来改写原文件的 DACL。
fn fixture_interpreter(bindir: &std::path::Path) -> Option<std::path::PathBuf> {
    let src = std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join("node.exe"))
        .find(|c| c.is_file())?;
    std::fs::create_dir_all(bindir).expect("建夹具解释器目录");
    let dst = bindir.join("node.exe");
    std::fs::copy(&src, &dst).expect("复制夹具解释器");
    Some(dst)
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

    // 解释器自备：PATH 上的 node 在共享的机器级目录里，别的真机用例会并发地授它、还原它；
    // 这一份拷进夹具、PATH 钉在自己的目录上，授权与运行看到同一份解释器，才不被别人影响。
    let bindir = root.join("tools-bin");
    if fixture_interpreter(&bindir).is_none() {
        eprintln!("[探针] 本机 PATH 上找不到 node.exe，跳过可达范围契约");
        return;
    }
    let path_env = format!(
        "{};{}",
        bindir.display(),
        std::env::var("PATH").unwrap_or_default()
    );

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
    let (gcode, gout, gerr) = prepare_fence_env(&spec, first, &[("PATH", &path_env)]);
    if prepare_was_refused(&gerr) {
        eprintln!(
            "[探针] 本机写不了围栏授权，跳过可达范围契约：{}",
            gerr.trim()
        );
        return;
    }
    assert_eq!(gcode, Some(0), "围栏授权应当授上：{}{}", gout, gerr);

    // ① PATH 名解释器目录可达：`node` 是裸名，授权这一步按 PATH 解析出夹具里那份解释器的安装根，
    //   把它写进本机 ACL；容器里同一份 PATH 解析到的也是它。
    let (code, out, err) = run_launcher_env(&spec, first, &[("PATH", &path_env)]);
    assert_eq!(
        code,
        Some(0),
        "PATH 名解释器应当跑得起来（授权注记：{}；{}）：{}{}",
        gerr.trim(),
        interpreter_note(&bindir, &path_env),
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
    let (code, out, err) = run_launcher_env(&spec, "tools\\inside.cmd", &[("PATH", &path_env)]);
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
    let (code, out, err) = run_launcher_env(&spec, &outside_command, &[("PATH", &path_env)]);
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
    let (code, out, err) = run_launcher_env(&spec, &read, &[("PATH", &path_env)]);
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

/// 目的：【真机】plain（单树直写）契约在 Windows 容器围栏下的写面证据：共享树就是可写工作树，
///   写得进、读得到，根外写不进。与 versioned「共享区只读、在 rw 之外」相反。
/// 约束：会写本机目录 ACL 与建 AppContainer profile，只在 `--fence-live` 下跑；缺环境记 `[探针]`（不是通过）。
///   夹具根是产品内部根（scratch 落在 target/ 下）：外部根的 host 围栏拒由能力层 fences_owned_targets 钉住，不在本探针。
#[test]
fn plain_shared_tree_is_writable_inside_the_fence() {
    use crate::probe::{job_json_home, run_launcher};
    if skip_unless_live("plain_shared_tree_is_writable_inside_the_fence") {
        return;
    }
    let root = scratch("fence-plain-shared");
    let cleanup = fence_cleanup(&root);
    let shared = root.join("shared");
    let outside = root.join("outside");
    std::fs::create_dir_all(&shared).expect("建共享树");
    std::fs::create_dir_all(&outside).expect("建根外目录");
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT\n").expect("写共享树数据");

    // plain 运行期形态：共享树就是可写根（home），product_home 钉在夹具根（内部根）。
    let spec = job_json_home(
        std::slice::from_ref(&shared),
        &shared,
        "fence-plain-shared",
        true,
        &root,
    );
    let first = format!("echo ok > \"{}\"", shared.join("out.txt").display());
    let (gcode, gout, gerr) = prepare_fence_env(&spec, &first, &[]);
    if prepare_was_refused(&gerr) {
        eprintln!(
            "[探针] 本机写不了围栏授权，跳过 plain 共享树写面契约：{}",
            gerr.trim()
        );
        return;
    }
    assert_eq!(gcode, Some(0), "围栏授权应当授上：{}{}", gout, gerr);

    // ① 共享树里写得进（versioned 下这一写会被挡）。
    let (code, out, err) = run_launcher(&spec, &first);
    assert_eq!(code, Some(0), "plain：共享树要写得进：{}{}", out, err);
    assert!(
        shared.join("out.txt").exists(),
        "plain：共享树要写得进：{}{}",
        out,
        err
    );

    // ② 共享树里读得到。
    let read = format!("type \"{}\"", planted.display());
    let (rc, ro, re) = run_launcher(&spec, &read);
    assert!(
        ro.contains("SHARED-CONTENT"),
        "plain：共享树要读得到：{}{}",
        ro,
        re
    );
    assert_eq!(rc, Some(0), "{}{}", ro, re);

    // ③ 根外写不进（对照：围栏仍在收窄，plain 不是把围栏拆了）。
    let target = outside.join("pwn.txt");
    let (_wc, _wo, _we) = run_launcher(&spec, &format!("echo x > \"{}\"", target.display()));
    assert!(!target.exists(), "plain：共享树之外不该写得进");

    cleanup
        .clean_now()
        .expect("plain 共享树夹具应当按根收尾成功");
}

/// 目的：【真机】长驻服务进程经守门进程按行收发、持续活着，且模块外数据读不到 / 写不进。
/// 约束：会写目录 ACL / 建 AppContainer profile，只在 `--fence-live` 下跑；缺环境如实记 `[探针]`。
#[test]
fn long_lived_service_process_stays_fenced() {
    if skip_unless_live("long_lived_service_process_stays_fenced") {
        return;
    }
    let path = std::env::var("PATH").unwrap_or_default();
    crate::fence_contract::long_lived_process_keeps_boundary(&[("PATH", path.as_str())]);
}
