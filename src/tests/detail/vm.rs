//! 目的：虚拟机档在真实进程 / 网络 / 文件系统上的适配器边界用例。
//! 管：QGA 重置后重连、固件目录发现、cloud-init 种子 HTTP 服务、guest helper 解释器解析与注入、入口缓存落盘。
//! 不管：纯参数拼装与状态机（在 vm 单元内联用例）；真实 QEMU / 共享后端由 T4 / T5 覆盖。
//! 联动：`vm/detail/qemu.rs`、`vm/detail/guest_helper.rs`、`vm/service.rs`；隔离根 `tests::scratch`。

use crate::kernel::api::types::ToolOutcome;
use crate::tests::doubles::{FakeEngine, NamedShare};
use crate::tests::scratch;
use crate::units::business::sandbox::api::GuestImage;
use crate::units::business::vm::api::Vm;
use crate::units::business::vm::detail::guest_helper::{
    HELPER_PATH, HELPER_SCRIPT, MINI_GUEST_PATH, install,
};
use crate::units::business::vm::detail::qemu::{QemuHandle, SeedServer, firmware_dir};
use crate::units::business::vm::domain::guest::{GuestRun, GuestSpec, SeedDocs, staged_entry_path};
use crate::units::business::vm::ports::{GuestChannel, ShareBackend};
use crate::units::business::vm::service::VmService;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// 目的：QGA 通道被 QEMU 重置（chardev 未就绪时连上的那条会被 RST）不是故障——`ping` 要自己重连一次再握手。
#[test]
fn qga_ping_reconnects_after_a_reset_channel() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑端口");
    let port = listener.local_addr().expect("地址").port();
    let server = std::thread::spawn(move || {
        // 第一条：接受后立刻丢掉（模拟 QEMU 在 chardev 就绪前 RST 掉的那条连接）。
        let (first, _) = listener.accept().expect("accept#1");
        drop(first);
        // 第二条：正常服务一次 guest-sync（回它收到的那个 id）。
        let (mut second, _) = listener.accept().expect("accept#2");
        let read = second.try_clone().expect("clone");
        let mut r = BufReader::new(read);
        let mut line = String::new();
        r.read_line(&mut line).expect("读请求");
        let v: serde_json::Value = serde_json::from_str(line.trim()).expect("请求是 JSON");
        let id = v
            .get("arguments")
            .and_then(|a| a.get("id"))
            .and_then(|i| i.as_u64())
            .expect("guest-sync 要带 id");
        second
            .write_all(format!("{{\"return\": {}}}\n", id).as_bytes())
            .expect("写回包");
        std::thread::sleep(Duration::from_millis(200));
    });
    let first =
        std::net::TcpStream::connect(("127.0.0.1", port)).expect("先连上（会被服务器丢掉）");
    first
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("读超时");
    let mut handle = QemuHandle {
        daemon: None,
        reader: BufReader::new(first.try_clone().expect("clone")),
        writer: first,
        port,
        seed: None,
        overlay: None,
        exec_disk: None,
    };
    assert!(handle.ping(), "被 RST 的那条连接要能靠重连救回来");
    server.join().expect("服务器线程");
}

/// 目的：便携包的固件目录认 `bin/` 的兄弟 `share/qemu`；没有就给 None（不瞎指）。
#[test]
fn firmware_dir_is_beside_bin() {
    let root = scratch("qemu-fw");
    std::fs::create_dir_all(root.join("bin")).expect("建 bin");
    std::fs::create_dir_all(root.join("share").join("qemu")).expect("建固件目录");
    let exe = root.join("bin").join("qemu-system-x86_64");
    let fw = firmware_dir(&exe.to_string_lossy()).expect("有固件目录");
    assert_eq!(fw, root.join("share").join("qemu"));
    assert!(
        firmware_dir("/nonexistent/bin/qemu-system-x86_64").is_none(),
        "没有固件目录就不能瞎指 -L"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：首启种子服务只认 `/user-data` 与 `/meta-data`，其余 404；是真的本机 HTTP。
#[test]
fn seed_server_serves_cloud_init_documents() {
    fn http_get(port: u16, path: &str) -> (u16, String) {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).expect("连种子服务");
        s.set_read_timeout(Some(Duration::from_secs(3)))
            .expect("读超时");
        write!(s, "GET {} HTTP/1.0\r\nHost: x\r\n\r\n", path).expect("写请求");
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        let status = buf
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let body = buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        (status, body)
    }
    let mut server = SeedServer::start(&SeedDocs {
        user_data: "#cloud-config\nruncmd: [true]\n".to_string(),
        meta_data: "instance-id: t\n".to_string(),
    })
    .expect("起种子服务");
    assert!(
        server.url().starts_with("http://10.0.2.2:"),
        "{}",
        server.url()
    );
    let (s1, b1) = http_get(server.port(), "/user-data");
    assert_eq!(s1, 200);
    assert!(b1.contains("#cloud-config"), "{}", b1);
    let (s2, b2) = http_get(server.port(), "/meta-data");
    assert_eq!(s2, 200);
    assert!(b2.contains("instance-id"), "{}", b2);
    let (s3, _) = http_get(server.port(), "/nope");
    assert_eq!(s3, 404);
    server.stop();
}

/// 目的：解释器白名单要沿 shebang / `env` 的下一跳把真身安装根放行——
///   npm 的 `#!/usr/bin/env node` 不会再次被 Landlock 误拒。
/// 约束：本机没有可用的 python 时打印行首 `[探针]` 记环境跳过，不算通过。
#[test]
fn interpreter_dirs_follow_shebang_and_env() {
    let Some(py) = crate::tests::doubles::python() else {
        eprintln!("[探针] 本机没有可用的 python，跳过 guest helper 解释器用例");
        return;
    };
    let root = scratch("guest-helper-interpreters");
    let bin = root.join("bin");
    let node_root = root.join("node");
    std::fs::create_dir_all(&bin).expect("建 bin");
    std::fs::create_dir_all(node_root.join("bin")).expect("建 node/bin");
    std::fs::write(bin.join("npm"), "#!/usr/bin/env node\nconsole.log(1)\n").expect("写 npm");
    std::fs::write(bin.join("solomni"), "#!/bin/sh\necho hi\n").expect("写 solomni");
    std::fs::write(node_root.join("bin").join("node"), "ELF-binary\n").expect("写 node");
    std::fs::write(
        root.join("localscript.js"),
        "#!/usr/bin/env node\nconsole.log(2)\n",
    )
    .expect("写 localscript.js");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in [
            bin.join("npm"),
            bin.join("solomni"),
            node_root.join("bin").join("node"),
            root.join("localscript.js"),
        ] {
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("给执行位");
        }
    }
    let body = HELPER_SCRIPT
        .rsplit_once("\nmain()")
        .expect("helper 末尾要有 main() 调用")
        .0;
    let harness = root.join("harness.py");
    std::fs::write(
        &harness,
        format!(
            "{body}\nimport os as _os\n_os.chdir(sys.argv[1])\n_os.environ['PATH'] = sys.argv[2]\nprint('NPM=' + '|'.join(interpreter_dirs('cd x && npm install')))\nprint('REL=' + '|'.join(interpreter_dirs('./localscript.js', _os.getcwd())))\nprint('TOOL=' + '|'.join(interpreter_dirs('solomni version', _os.getcwd(), sys.argv[2])))\n"
        ),
    )
    .expect("写 harness");
    let out = std::process::Command::new(py)
        .arg(&harness)
        .arg(&root)
        .arg("bin:node/bin")
        .output()
        .expect("跑 python harness");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "harness 要成功：{stderr}\n{stdout}");
    // 隔离根在 worktree 下可能是指向共享 target 的 junction；Python 的 getcwd 会给出真实落点，
    // 这里也按真实落点比较，避免同一目录的两种写法被当成不同路径。
    let node_want = {
        let real = std::fs::canonicalize(&node_root).unwrap_or(node_root.clone());
        let text = real.to_string_lossy();
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
    };
    let npm = stdout.lines().find(|l| l.starts_with("NPM=")).unwrap_or("");
    assert!(
        npm.contains(&node_want),
        "npm 的 shebang env node 要为 node 真身安装根放行：want={node_want:?} npm={npm:?} / {stdout} / {stderr}"
    );
    let rel = stdout.lines().find(|l| l.starts_with("REL=")).unwrap_or("");
    let tool = stdout
        .lines()
        .find(|l| l.starts_with("TOOL="))
        .unwrap_or("");
    assert!(
        tool.split('|')
            .any(|p| p == "bin" || p.ends_with("/bin") || p.ends_with("\\bin")),
        "Landlock 的解释器放行要用 guest-tools 前置后的 PATH：{stdout} / {stderr}"
    );
    assert!(
        rel.contains(&node_want),
        "cwd 里直接执行的相对脚本，其 shebang 解释器也要放行：{stdout} / {stderr}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

struct InstallChannel {
    files: Vec<(String, Vec<u8>)>,
    commands: Vec<String>,
}

impl GuestChannel for InstallChannel {
    fn exec(&mut self, run: &GuestRun) -> ToolOutcome {
        self.commands.push(run.command.clone());
        ToolOutcome::new(true, "ok".to_string())
    }

    fn put_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.push((path.to_string(), bytes.to_vec()));
        Ok(())
    }
}

/// 目的：独立 solomni-mini 与 host 的 HELPER_SCRIPT 都由 QGA 注入 guest，不能再从 guest-tools 层取 helper。
#[test]
fn install_uploads_host_helper_and_standalone_mini() {
    let root = scratch("guest-helper-install");
    let mini = root.join("solomni-mini");
    std::fs::write(&mini, b"standalone-mini").expect("写 mini");
    let mut ch = InstallChannel {
        files: Vec::new(),
        commands: Vec::new(),
    };
    install(&mut ch, Some(&mini)).expect("安装 assistant+mini");
    assert!(
        ch.files
            .iter()
            .any(|(p, b)| p == HELPER_PATH && b.as_slice() == HELPER_SCRIPT.as_bytes()),
        "应注入 host 的 helper 常量"
    );
    assert!(
        ch.files
            .iter()
            .any(|(p, b)| p == MINI_GUEST_PATH && b == b"standalone-mini"),
        "应注入独立 solomni-mini"
    );
    assert!(
        ch.commands
            .iter()
            .any(|c| c.contains("chmod 0755") && c.contains(MINI_GUEST_PATH))
    );
    assert!(
        !HELPER_SCRIPT.contains(".work/bin/solomni-linux"),
        "旧的 .work/bin 复制路径应移除"
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn shares() -> Vec<Arc<dyn ShareBackend + Send + Sync>> {
    vec![Arc::new(NamedShare::new("9p", true))]
}

fn spec(lease: &str) -> GuestSpec {
    GuestSpec {
        lease: lease.to_string(),
        image: GuestImage::linux("g", PathBuf::from("/guest/rootfs.qcow2"), None, None),
        mounts: Vec::new(),
        net: false,
        engine_path: None,
        share_path: None,
        shares: Vec::new(),
        seed: None,
        isolated: false,
        cache_disk: None,
        exec_disk: None,
        guest_cli: None,
    }
}

#[test]
fn stage_exec_copies_once_per_stamp_and_reports_guest_failure() {
    let dir = scratch("vm-stage-exec");
    let host = dir.join("tool.sh");
    crate::tests::write_fixture(&host, b"#!/bin/sh\necho hi\n");

    let engine = FakeEngine::new();
    let vm = VmService::new(Arc::new(engine.clone()), shares());
    vm.guest_start(&spec("L")).expect("guest_start");
    let dest = vm
        .stage_exec("L", "mod", &host, "./bin/tool")
        .expect("stage_exec 应成功");
    assert_eq!(dest, staged_entry_path("mod", "bin/tool"));
    assert_eq!(
        engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .filter(|c| c.starts_with("run:"))
            .count(),
        1,
        "首次要把入口复制进 guest"
    );

    assert_eq!(
        vm.stage_exec("L", "mod", &host, "bin/tool")
            .expect("缓存命中"),
        dest
    );
    assert_eq!(
        engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .filter(|c| c.starts_with("run:"))
            .count(),
        1,
        "文件没变时不重复复制"
    );

    let mut failed = FakeEngine::new();
    failed.exec_result = Some(ToolOutcome::new(false, "boom".to_string()));
    let vm2 = VmService::new(Arc::new(failed), shares());
    vm2.guest_start(&spec("F")).expect("guest_start");
    let err = vm2
        .stage_exec("F", "mod", &host, "bin/tool")
        .expect_err("guest 复制失败要如实拒绝");
    assert!(err.contains("把模块入口落进 guest 失败：boom"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
