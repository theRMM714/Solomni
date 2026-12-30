//! 目的：AppContainer 探针：容器真起来、范围外读不到写不进、net 决定是否授 internetClient。
//! 管：容器起与 stdio 直通、根外读写拒、共享区不可达、net 开关、loopback 不开、真实路径 skip、verify 三态。
//! 不管：目录 ACL 授权（产品做）；默认不跑，需 --fence-live。
//! 联动：src/guard/、node run-tests.js --fence-live。

use crate::probe::{
    bin, env_blocks_container, fence_cleanup, job_json, job_json_home, job_json_local_fixture,
    job_json_net_fixture, ledger_profile_name, prepare_fence, prepare_was_refused, run_launcher,
    run_launcher_events, runtime_env, scratch, skip_unless_live,
};
use std::path::PathBuf;
use std::process::Command;

/// 探针用的围栏：rw 给一个落点；cwd 用系统目录（容器默认可读，避免把"CWD 能不能读"混进断言）。
fn spec_for(rw: &PathBuf) -> String {
    spec_for_net(rw, false)
}

/// 同上，但显式给 `net`：`true` 授 internetClient，`false` 不授（断网）。
fn spec_for_net(rw: &PathBuf, net: bool) -> String {
    // prepared = true：这些探针就是要验容器机制本身；ACL 授权由产品在真实会话里做。
    // 每个夹具根独占一个容器身份与台账：并行用例共用同一 profile 时，同名 profile 的并发创建
    // 会互相打断（一条 env-blocked、另一条启动失败后退回宿主执行），必须按夹具隔离。
    job_json_net_fixture(
        std::slice::from_ref(rw),
        &PathBuf::from("C:\\Windows\\System32"),
        true,
        net,
        rw,
    )
}

/// 回归：真机夹具必须按根独占容器身份与台账。
///   Windows 对同名 AppContainer profile 的并发创建没有跨进程锁；若多个并行用例共用固定
///   `probe` 身份，同名创建会互相打断（env-blocked / 启动失败后退回宿主执行）。这条不碰本机状态，
///   只钉作业 JSON 的形状：不同夹具根 → 不同 lease，同根不同网络档 → 同一 lease，且都带根内台账。
#[test]
fn container_probe_fixtures_use_isolated_identities() {
    let root_a = PathBuf::from("target/test-scratch/container-a");
    let root_b = PathBuf::from("target/test-scratch/container-b");
    let job =
        |spec: &str| serde_json::from_str::<serde_json::Value>(spec).expect("探针作业要是 JSON");
    let a = job(&spec_for(&root_a));
    let b = job(&spec_for(&root_b));
    let a_net = job(&spec_for_net(&root_a, true));
    assert!(
        a["lease"].as_str().is_some_and(|v| !v.is_empty()),
        "夹具必须带独占 lease：{}",
        a
    );
    assert_ne!(a["lease"], b["lease"], "不同夹具根不能共用容器身份");
    assert_eq!(
        a["lease"], a_net["lease"],
        "同一夹具根的不同网络档仍用同一身份"
    );
    assert_eq!(
        a["ledger_dir"], "target/test-scratch/container-a/data/state",
        "台账必须落在夹具根内，收尾才能删掉自己的 profile：{}",
        a
    );
    let root_relay = PathBuf::from("target/test-scratch/container-relay");
    let relay = job(&job_json_local_fixture(
        &[root_relay.join("sandbox")],
        &root_relay.join("sandbox"),
        true,
        &root_relay,
        &[9],
    ));
    assert!(
        relay["lease"].as_str().is_some_and(|v| !v.is_empty()),
        "中继夹具也必须带独占 lease：{}",
        relay
    );
    assert_ne!(a["lease"], relay["lease"], "中继夹具不能与普通探针共用身份");
    assert_eq!(
        relay["ledger_dir"], "target/test-scratch/container-relay/data/state",
        "中继夹具的台账必须与清理根一致（否则预写/运行不会记进可回收的账）：{}",
        relay
    );
}

#[test]
fn container_starts_and_passes_stdio_through() {
    if skip_unless_live("container_starts_and_passes_stdio_through") {
        return;
    }
    let dir = scratch("container-ok");
    let cleanup = fence_cleanup(&dir);
    let (code, out, err, events) = run_launcher_events(&spec_for(&dir), "echo container-ok", &[]);
    if env_blocks_container(&events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏：{}（请在普通 shell 里重跑本探针）",
            events.describe()
        );
        return;
    }
    assert!(
        events.degraded_on("fs").is_none(),
        "本机应能建起容器：{}",
        events.describe()
    );
    assert!(
        out.contains("container-ok"),
        "stdout 要透传：{} / {}",
        out,
        err
    );
    assert_eq!(code, Some(0));
    cleanup.clean_now().expect("容器启动夹具应当按根收尾成功");
}

#[test]
fn container_cannot_read_outside_its_roots() {
    if skip_unless_live("container_cannot_read_outside_its_roots") {
        return;
    }
    let dir = scratch("container-deny-read");
    let cleanup = fence_cleanup(&dir);
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, "SECRET-DO-NOT-LEAK").unwrap();
    let (code, out, err, events) =
        run_launcher_events(&spec_for(&dir), &format!("type {}", secret.display()), &[]);
    if env_blocks_container(&events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏，跳过越界读断言：{}",
            events.describe()
        );
        return;
    }
    assert!(
        !out.contains("SECRET-DO-NOT-LEAK"),
        "越界读必须拿不到（{}）：{} / {}",
        events.describe(),
        out,
        err
    );
    assert_ne!(code, Some(0), "越界读应以非零退出：{} / {}", out, err);
    // 判据只有「拿不到 + 非零退出」：回执不声称失败原因（守门进程看不见子进程里的拒绝，
    // 逐次因果拒绝需平台带外观察，属平台差异，见 docs/kernel/README.md 的「平台差异」）。
    cleanup.clean_now().expect("越界读夹具应当按根收尾成功");
}

#[test]
fn container_cannot_write_outside_its_roots() {
    if skip_unless_live("container_cannot_write_outside_its_roots") {
        return;
    }
    let dir = scratch("container-deny-write");
    let cleanup = fence_cleanup(&dir);
    let target = dir.join("should-not-exist.txt");
    let (code, out, err, events) = run_launcher_events(
        &spec_for(&dir),
        &format!("echo x> {}", target.display()),
        &[],
    );
    if env_blocks_container(&events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏，跳过越界写断言：{}",
            events.describe()
        );
        return;
    }
    assert!(
        !target.exists(),
        "越界写不该落盘（{}）：{} / {}",
        events.describe(),
        out,
        err
    );
    assert_ne!(code, Some(0));
    cleanup.clean_now().expect("越界写夹具应当按根收尾成功");
}

/// **共享区产品契约**：容器的 rw 只有 agent 沙箱（共享主副本不在其中），
/// 所以模块工具进程绕不过 work_add / work_push 直接读写共享区（工具层那一半由 workspace 的用例钉住）。
#[test]
fn container_keeps_the_shared_area_out_of_reach() {
    if skip_unless_live("container_keeps_the_shared_area_out_of_reach") {
        return;
    }
    let sandbox = scratch("container-shared-sandbox");
    let shared = scratch("container-shared-work");
    let cleanup = fence_cleanup(&sandbox);
    let planted = shared.join("planted.txt");
    std::fs::write(&planted, "SHARED-CONTENT").unwrap();
    // 运行期 agent 的真实形态：rw = [沙箱]，共享区不在其中。
    let spec = spec_for(&sandbox);

    // 容器跑得起来（对照：不是整条机制坏了）——用 stdio 往返，**不要求写盘**：
    // 这些探针不写目录 ACL（授权是产品在真实会话里做的），所以 rw 里的正向写盘不能当断言。
    let (code, out, err, events) = run_launcher_events(&spec, "echo container-ok", &[]);
    if env_blocks_container(&events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏，跳过共享区断言：{}",
            events.describe()
        );
        return;
    }
    assert_eq!(code, Some(0), "容器要起得来：{}", err);
    assert!(
        out.contains("container-ok"),
        "stdio 要透传：{} / {}",
        out,
        err
    );

    // 共享区在 rw 之外：读不到、写不进。
    let target = shared.join("pwn.txt");
    let (_wc, _wo, _we) = run_launcher(&spec, &format!("echo x> {}", target.display()));
    assert!(!target.exists(), "共享区不该被工具进程直接写");
    let (_rc, ro, _re) = run_launcher(&spec, &format!("type {}", planted.display()));
    assert!(
        !ro.contains("SHARED-CONTENT"),
        "共享区不该被工具进程直接读：{}",
        ro
    );
    cleanup.clean_now().expect("共享区夹具应当按根收尾成功");
}

/// **网络开关**：`net=false` 断网；`net=true` 只授 internetClient（公网出站）。
/// 先在本机证明外网可达，再分别验两种模式；本机没有可比对的外网时如实跳过。
#[test]
fn container_network_follows_the_net_flag() {
    if skip_unless_live("container_network_follows_the_net_flag") {
        return;
    }
    // 用外网（IP 直连，避开 DNS）而不是回环：AppContainer 的回环行为另有一条边界探针。
    let cmd = "curl -s -m 4 -o NUL -w %{http_code} http://1.1.1.1/".to_string();
    let outside = Command::new("cmd")
        .arg("/C")
        .arg(&cmd)
        .output()
        .expect("容器外跑一遍");
    let outside_code = String::from_utf8_lossy(&outside.stdout).trim().to_string();
    if outside_code.is_empty() || outside_code == "000" {
        eprintln!(
            "[探针] 容器外也连不上外网（{}）：本机没有可比对的网络，跳过网络开关断言（不静默当作通过）",
            outside_code
        );
        return;
    }
    let dir = scratch("container-net");
    let cleanup = fence_cleanup(&dir);
    let (_, out, err, events) = run_launcher_events(&spec_for_net(&dir, false), &cmd, &[]);
    if env_blocks_container(&events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏，跳过网络开关断言：{}",
            events.describe()
        );
        return;
    }
    assert_eq!(
        out.trim(),
        "000",
        "net=false 不该连得上外网（容器外={}）：stderr={}",
        outside_code,
        err
    );
    let (_, out, err, _events) = run_launcher_events(&spec_for_net(&dir, true), &cmd, &[]);
    if env_blocks_container(&_events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏，跳过网络开关断言：{}",
            _events.describe()
        );
        return;
    }
    let inside_code = out.trim();
    assert!(
        !inside_code.is_empty() && inside_code != "000",
        "net=true 应授 internetClient 出站（容器外={}，容器内={}）：stderr={}",
        outside_code,
        inside_code,
        err
    );
    cleanup.clean_now().expect("网络开关夹具应当按根收尾成功");
}

/// **网络边界**：只授 internetClient，不授 privateNetworkClientServer，也不做 loopback 豁免。
/// 先让本机回环监听真的应答，再验容器里连不上；连不上才算边界成立。
#[test]
fn internet_client_does_not_open_loopback() {
    if skip_unless_live("internet_client_does_not_open_loopback") {
        return;
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占回环端口");
    let port = listener.local_addr().expect("取回环端口").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            let _ = std::io::Write::write_all(
                &mut stream,
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            );
        }
    });
    let cmd = format!(
        "curl -s -m 4 -o NUL -w %{{http_code}} http://127.0.0.1:{}/",
        port
    );
    let host = Command::new("cmd")
        .arg("/C")
        .arg(&cmd)
        .output()
        .expect("容器外跑一遍");
    if String::from_utf8_lossy(&host.stdout).trim() != "200" {
        eprintln!("[探针] 本机回环监听没有应答，跳过 loopback 边界断言");
        return;
    }
    let dir = scratch("container-net-loopback");
    let cleanup = fence_cleanup(&dir);
    let (_, out, err, events) = run_launcher_events(&spec_for_net(&dir, true), &cmd, &[]);
    if env_blocks_container(&events) {
        eprintln!(
            "[探针] 本环境不允许容器围栏，跳过 loopback 边界断言：{}",
            events.describe()
        );
        return;
    }
    assert_eq!(
        out.trim(),
        "000",
        "只授 internetClient，不该打开 loopback：stderr={}",
        err
    );
    cleanup.clean_now().expect("回环边界夹具应当按根收尾成功");
}

/// 解释器基线：`node <文件>` 的命令要在运行期白名单里带上"跳过 realpath"的两个开关——容器里 node 才不会在
/// 脚本执行前倒在 `lstat 盘卷根`（真机组对照见 crate 内的容器往返探针）。别的解释器不带它。
/// 不改本机状态（不写 ACL、不建 profile），所以不归 --fence-live 管。
#[test]
fn node_commands_carry_the_realpath_skip_in_the_runtime_env() {
    let dir = scratch("container-node-env");
    let spec = job_json(
        std::slice::from_ref(&dir),
        &PathBuf::from("C:\\Windows\\System32"),
        true,
    );
    let opts = runtime_env(&spec, "node tools/report.js")
        .into_iter()
        .find(|(k, _)| k == "NODE_OPTIONS")
        .map(|(_, v)| v)
        .expect("node 命令的运行期环境里应当有 NODE_OPTIONS");
    for flag in ["--preserve-symlinks", "--preserve-symlinks-main"] {
        assert!(
            opts.contains(flag),
            "两个开关都要（只开一个，另一半照样 realpath）：{}",
            opts
        );
    }
    assert!(
        !runtime_env(&spec, "python tools/x.py")
            .iter()
            .any(|(k, _)| k == "NODE_OPTIONS"),
        "非 node 命令不该带它（免得在不需要的地方改模块解析语义）"
    );
}

/// 未授权时段（`prepared = false`）的机制验证：把"本环境不允许建容器"与"我们的步骤写错了"分开。
/// 与上面几条探针的尺子相反——那些要的是**跑起来**，这条只要**结论**（不写任何 ACL）。
/// 这条不改本机状态（不写权限项），但会建一次容器 profile，所以仍归真机开关管。
/// **三态都要认**：runner 上容器建得起来（真机 CI 就是这一态，断言要照它过）也走这一条；
/// 只有既不是建起来了、也不是本环境不允许的结论才该响亮失败（那才是"步骤写错"）。
#[test]
fn verify_separates_env_unavailable_from_broken_container_steps() {
    use crate::probe::{job_json, verdict_is_broken, verdict_is_env_unavailable, verify_fence};
    if skip_unless_live("verify_separates_env_unavailable_from_broken_container_steps") {
        return;
    }
    let dir = scratch("container-verify");
    // prepared = false：这正是未授权机器上的真实形态（外层不写 ACL，只问机制能不能用）。
    let spec = job_json(
        std::slice::from_ref(&dir),
        &PathBuf::from("C:\\Windows\\System32"),
        false,
    );
    let verdict = verify_fence(&spec, "cmd");
    if verdict_is_env_unavailable(&verdict) {
        eprintln!(
            "[探针] 本环境不允许建容器 profile（环境结论，如实跳过）：{}",
            verdict
        );
        return;
    }
    assert!(
        !verdict_is_broken(&verdict),
        "本机能建容器时步骤就该走得通，走不通就是步骤写错：{}",
        verdict
    );
}
/// 未授权时段 + **本环境不允许建容器**这一路（测试专用注入）：结论必须是 env-unavailable（不是 broken），
/// 而且守门进程要**照常执行命令**（如实降级，不是拒绝执行）——这条分支要靠环境恰好不允许才会出现。
/// 注入不改本机状态（不写 ACL、不建 profile），所以不归 --fence-live 管。
#[test]
fn env_unavailable_degrades_and_still_runs_the_command() {
    use crate::probe::{
        SELFCHECK_FAIL_FLAG, job_json, run_launcher_events, verdict_is_broken,
        verdict_is_env_unavailable, verify_fence_with,
    };
    let dir = scratch("container-env-unavailable");
    let spec = job_json(
        std::slice::from_ref(&dir),
        &PathBuf::from("C:\\Windows\\System32"),
        false,
    );
    let injected: &[(&str, &str)] = &[(SELFCHECK_FAIL_FLAG, "1")];

    let verdict = verify_fence_with(&spec, "cmd", injected);
    assert!(
        verdict_is_env_unavailable(&verdict),
        "注入后必须报本环境不允许：{}",
        verdict
    );
    assert!(
        !verdict_is_broken(&verdict),
        "本环境不允许不是我们写错了：{}",
        verdict
    );

    let mark = dir.join("ran.txt");
    let (code, _out, err, events) =
        run_launcher_events(&spec, &format!("echo ok> {}", mark.display()), injected);
    assert_eq!(code, Some(0), "本环境不允许时应降级照跑：{}", err);
    assert!(mark.exists(), "命令要真的执行了：{}", err);
    // 两路都算环境结论：外层没写本机授权（unavailable）或建 profile 被环境挡住（env-blocked）；
    // 具体走哪一路取决于这台机器能不能写 ACL，探针只钉「不在场的是环境，不是我们写错了」。
    let cause = events.degraded_on("fs");
    assert!(
        matches!(cause, Some("unavailable" | "env-blocked")),
        "回报要如实交出「容器围栏没装上、原因是环境不允许」：{}",
        events.describe()
    );
    assert!(
        events.exec(),
        "降级是照跑，不是拒绝执行：{}",
        events.describe()
    );
    assert!(
        !events.enforced(),
        "降级不能正面声明围栏成立：{}",
        events.describe()
    );
    // 这一路**不写**本机任何权限项：与「我们写错了」那条拒绝执行的路径形成对照，
    // 也让"降级照跑"不等于"偷偷动了本机状态"这一点可判。
    assert!(
        !dir.join("fence-grants.json").exists() && !dir.join("ledger").exists(),
        "本机不允许这一路不该留下任何授权台账：{:?}",
        std::fs::read_dir(&dir)
            .map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>())
            .unwrap_or_default()
    );
}

/// 探针用的回环客户端：连 `127.0.0.2:<端口>`（容器里经中继到达宿主的同名端口），把结果写进文件。
/// 三种结果：`OK <载荷>` / `ERR <错误码>` / `TIMEOUT`——判据读文件，不靠 stdout（容器 stdio 会混进别的输出）。
const RELAY_CLIENT: &str = r#"
const net = require('net');
const [port, addr, out] = process.argv.slice(2);
const fs = require('fs');
const s = net.connect(Number(port), addr);
let got = '';
s.setTimeout(4000, () => { fs.writeFileSync(out, 'TIMEOUT'); s.destroy(); });
s.on('data', (c) => { got += c.toString(); });
s.on('end', () => fs.writeFileSync(out, 'OK ' + got.trim()));
s.on('error', (e) => fs.writeFileSync(out, 'ERR ' + e.code));
"#;

/// **回环中继**：`net=Local` 时容器里访问 `127.0.0.2:<端口>` 要真的到宿主的 `127.0.0.1:<端口>`；
/// 不在清单里的端口在容器里连不上（中继只绑清单内的端口）。两个方向都断言：
/// 只证"通"会把"全放行"当通过，只证"不通"会把"机制根本没起来"当通过。
#[test]
fn container_reaches_listed_host_ports_through_the_relay() {
    if skip_unless_live("container_reaches_listed_host_ports_through_the_relay") {
        return;
    }
    const MARK: &str = "RELAY-MARK-7731";
    let served = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占宿主的回环端口");
    let port = served.local_addr().expect("取端口").port();
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits = accepted.clone();
    std::thread::spawn(move || {
        for stream in served.incoming() {
            let Ok(mut s) = stream else { continue };
            hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = std::io::Write::write_all(&mut s, MARK.as_bytes());
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
    // 一个**没有**人监听、也没进清单的端口：容器里应当立刻连不上（不是超时）。
    let free = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("取一个空端口");
    let unlisted = free.local_addr().expect("取端口").port();
    drop(free);

    let root = scratch("container-relay");
    // 夹具根独占：预写、运行与收尾都认它，收尾只按它的台账撤，不扫全机 profile。
    let cleanup = fence_cleanup(&root);
    let sandbox = root.join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("建夹具沙箱");
    // Node 26 的入口格式判定会逐级向上找 package.json；sandbox 在 target/tmp 内，
    // 够不到的仓库根清单会报 ERR_INVALID_PACKAGE_CONFIG——把作用域清单留在沙箱里。
    std::fs::write(sandbox.join("package.json"), "{ \"type\": \"commonjs\" }")
        .expect("写探针作用域 package.json");
    let client = sandbox.join("relay-client.js");
    std::fs::write(&client, RELAY_CLIENT).expect("写探针脚本");
    let allowed_out = sandbox.join("relay-allowed.txt");
    let blocked_out = sandbox.join("relay-blocked.txt");
    let allowed = format!(
        "node \"{}\" {} 127.0.0.2 \"{}\"",
        client.display(),
        port,
        allowed_out.display()
    );
    // 中继进程是本产品自己的可执行文件，它那条单文件只读授权只能由授权这一步写下：先授权、再执行。
    let spec = job_json_local_fixture(
        std::slice::from_ref(&sandbox),
        &sandbox,
        true,
        &root,
        &[port],
    );
    let (gcode, _gout, gerr) = prepare_fence(&spec, &allowed);
    if prepare_was_refused(&gerr) {
        eprintln!(
            "[探针] 本机写不了围栏授权，跳过回环中继断言：{}",
            gerr.trim()
        );
        return;
    }
    assert_eq!(gcode, Some(0), "围栏授权应当授上：{}", gerr);

    let (code, _out, err) = run_launcher(&spec, &allowed);
    let got = std::fs::read_to_string(&allowed_out).unwrap_or_default();
    assert!(
        got.contains(MARK),
        "容器应当经中继拿到宿主的应答（exit={:?}，结果={:?}，宿主被连={}）：{}",
        code,
        got,
        accepted.load(std::sync::atomic::Ordering::SeqCst),
        err
    );

    let blocked = format!(
        "node \"{}\" {} 127.0.0.2 \"{}\"",
        client.display(),
        unlisted,
        blocked_out.display()
    );
    let (_code, _out, err) = run_launcher(&spec, &blocked);
    let got = std::fs::read_to_string(&blocked_out).unwrap_or_default();
    assert!(
        got.starts_with("ERR"),
        "清单外的端口不该连得上（结果={:?}）：{}",
        got,
        err
    );
    cleanup.clean_now().expect("回环中继夹具应当按根收尾成功");
}

/// **按根收尾的作用域**：清理 A 的夹具后，B 的容器 profile 必须还在。
/// 这条钉住的是「单测 teardown 不许做全机清扫」：旧实现用 `--fence-clean`，会把 B 一起删掉。
#[test]
fn local_cleanup_only_releases_its_own_fixture() {
    if skip_unless_live("local_cleanup_only_releases_its_own_fixture") {
        return;
    }
    let root_a = scratch("container-clean-a");
    let root_b = scratch("container-clean-b");
    let clean_a = fence_cleanup(&root_a);
    let _clean_b = fence_cleanup(&root_b);
    let mut prepared = Vec::new();
    for (root, lease) in [(&root_a, "clean-a"), (&root_b, "clean-b")] {
        let sandbox = root.join("sandbox");
        std::fs::create_dir_all(&sandbox).expect("建夹具沙箱");
        let spec = job_json_home(std::slice::from_ref(&sandbox), &sandbox, lease, true, root);
        let (code, _out, err) = prepare_fence(&spec, "echo ok");
        if prepare_was_refused(&err) {
            eprintln!(
                "[探针] 本机写不了围栏授权，跳过按根收尾断言：{}",
                err.trim()
            );
            return;
        }
        assert_eq!(code, Some(0), "围栏授权应当授上：{}", err);
        // profile 在真正跑进容器时才建、才记台账；预写只写授权。
        let (rcode, _rout, rerr, events) = run_launcher_events(&spec, "echo ok", &[]);
        if env_blocks_container(&events) {
            eprintln!("[探针] 本环境不允许容器围栏：{}", events.describe());
            return;
        }
        assert_eq!(rcode, Some(0), "容器里应当跑得起来：{}", rerr);
        prepared.push(ledger_profile_name(root).expect("跑过容器后台账里要有 profile"));
    }
    assert_ne!(prepared[0], prepared[1], "两个夹具的 profile 必须不同");

    // 只收 A：A 的台账条目销掉，B 的 profile 在盘上仍然存在。
    clean_a.clean_now().expect("A 夹具应当按根收尾成功");
    assert!(
        ledger_profile_name(&root_a).is_none(),
        "按根收尾后 A 的 profile 台账条目应当销掉"
    );
    let out = Command::new(bin())
        .arg("--root")
        .arg(&root_b)
        .arg("--fence-profile-rm")
        .arg(&prepared[1])
        .output()
        .expect("按名删 B 的 profile");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains("已按台账删掉这个容器 profile"),
        "清理 A 不能把 B 的 profile 一起扫掉：{}",
        text
    );
}
