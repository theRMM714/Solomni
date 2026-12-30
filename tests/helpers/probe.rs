//! 目的：供跨平台与平台探针共用、不依赖 crate 内部类型的命令行协议驱动工具。
//! 管：bin/scratch/job_json/runtime_env/fenced_command/spawn_fenced/run_launcher/verify_fence/verdict/python 等辅助。
//! 不管：crate 内部类型；只用命令行协议驱动被测二进制。
//! 联动：tests/cross-platform/、tests/linux/、tests/macos/、tests/windows/、crates/kernel/src/kernel/detail/confine/。

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// 目的：围栏装不上时的退出码（与 crates/kernel/src/kernel/detail/confine.rs 的 FENCE_FAILED 一致）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub const FENCE_FAILED: i32 = 111;

/// 目的：被测二进制（cargo 保证它在跑集成测试前已构建）。
pub fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_solomni"))
}

/// 目的：每次用的干净落点（target/ 下，不入库）。
pub fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-scratch")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("建探针目录");
    d
}

/// 目的：真机探针的总闸——只有 `--fence-live`（门禁注入 `SOLOMNI_FENCE_LIVE=1`）才允许改本机状态
///   （建 AppContainer profile、写目录 ACL）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn live_enabled() -> bool {
    std::env::var("SOLOMNI_FENCE_LIVE")
        .map(|v| v == "1")
        .unwrap_or(false)
}

/// 目的：没开真机档就如实跳过：返回 `true` 表示已打 `[探针]`、调用方直接 return。
/// 参数：`name` = 用例名（写进跳过原因，报告里对得上号）。
/// 约束：行首必须是 `[探针]`（报告里的 envSkips 认这个前缀），它是「本机验不了」不是通过；
///   `--fence-live` 下门禁把含围栏 / ACL 字样的这类行判红（发布机必须真验，见 tests/gates/steps.js 的 securitySkipsIn）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn skip_unless_live(name: &str) -> bool {
    if live_enabled() {
        return false;
    }
    eprintln!(
        "[探针] 未开启真机围栏测试：{} 会建 AppContainer profile / 写目录 ACL（改本机状态），已跳过；要真跑加 --fence-live",
        name
    );
    true
}

/// 目的：手写守门进程的入参 JSON（字段与 kernel/contracts/fence.rs 的 `FencePlan` 同层，外加 `prepared`）。
///   `prepared` = 外层是否已经把本机授权做完（只有 Windows 的容器围栏用得上）。
///   验容器机制传 true（ACL 授权是产品在真实会话里做的，探针不写本机权限项）；验协议与降级路径传 false
///   ——那正是未授权机器上的真实路径。
pub fn job_json(rw: &[PathBuf], cwd: &Path, prepared: bool) -> String {
    job_json_net(rw, cwd, prepared, false)
}

/// 目的：JSON 里的路径（反斜杠统一成正斜杠，免得转义出错）。
fn esc(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// 目的：一条授予的 JSON——`access` 只有 Read/Write，`reach` 只有 Dir/Tree。
fn grant_json(path: &Path, access: &str, reach: &str) -> String {
    format!(
        "{{\"path\":\"{}\",\"access\":\"{}\",\"reach\":\"{}\"}}",
        esc(path),
        access,
        reach
    )
}

/// 目的：`FencePlan` 的 JSON 骨架（探针固定 agent 名，不给私有沙箱：探针要的是授予本身）。
fn plan_json(cwd: &Path, net: bool, grants: Vec<String>, tail: &str) -> String {
    let net = if net { "Public" } else { "Off" };
    format!(
        "{{\"tag\":\"probe\",\"cwd\":\"{}\",\"grants\":[{}],\"net\":\"{}\"{}}}",
        esc(cwd),
        grants.join(","),
        net,
        tail
    )
}

/// 目的：带网络开关的守门进程入参——net 为真时由平台机制放行出站（Windows internetClient / macOS network-outbound）。
pub fn job_json_net(rw: &[PathBuf], cwd: &Path, prepared: bool, net: bool) -> String {
    let grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    plan_json(cwd, net, grants, &format!(",\"prepared\":{}", prepared))
}

/// 目的：真机夹具的容器身份——按**夹具根**派生一个独占租约。
///   并行探针不得共用同一个 AppContainer profile：Windows 对同名 profile 的并发创建没有跨进程锁，
///   一条会拿到 E_ACCESSDENIED（env-blocked 跳过），另一条可能在使用尚未建完的 profile 时启动失败、
///   降级成宿主执行（真机 CI 看到的现象：越界读竟然读到了 secret）。
///   约束：同一根多次构造得到同一身份，不同根得到不同身份；租约只进测试夹具，不是用户数据。
fn fixture_lease(root: &Path) -> String {
    format!("probe:{}", root.to_string_lossy().replace('\\', "/"))
}

/// 目的：把夹具根写成作业的 `lease` + 台账落点，收尾按同一个根撤回。
fn fixture_tail(root: &Path, prepared: bool) -> String {
    format!(
        ",\"lease\":{},\"product_home\":\"{}\",\"ledger_dir\":\"{}\",\"prepared\":{}",
        serde_json::to_string(&fixture_lease(root)).expect("租约 JSON 字符串一定可序列化"),
        esc(root),
        esc(&root.join("data").join("state")),
        prepared
    )
}

/// 目的：按夹具根独占容器身份、带台账与网络档的探针入参（真机探针用）。
///   与 `job_json_net` 的差别只有身份与台账：`job_json_net` 给不写本机状态的协议探针用，
///   它们共用固定 probe 身份也不会并发建 profile；会真跑容器的夹具必须各自有 lease，
///   否则同名 profile 并发创建会互相打断。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_net_fixture(
    rw: &[PathBuf],
    cwd: &Path,
    prepared: bool,
    net: bool,
    product_home: &Path,
) -> String {
    let grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    plan_json(cwd, net, grants, &fixture_tail(product_home, prepared))
}

/// 目的：按夹具根独占容器身份、带回环中继档与台账的探针入参（真机中继探针用）。
///   约束：`product_home` 必填；`--fence-prepare` 与 `--fence-run` 都按它的 `data/state` 落台账，
///   `fence_cleanup` 才能把本夹具建过的 profile 和 ACL 收干净。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_local_fixture(
    rw: &[PathBuf],
    cwd: &Path,
    prepared: bool,
    product_home: &Path,
    ports: &[u16],
) -> String {
    let grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    let ports = ports
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"tag\":\"probe\",\"cwd\":\"{}\",\"grants\":[{}],\"net\":{{\"Local\":{{\"ports\":[{}]}}}}{}}}",
        esc(cwd),
        grants.join(","),
        ports,
        fixture_tail(product_home, prepared)
    )
}

/// 目的：带 `product_home` 的普通守门进程入参（net=off）：夹具要按自己的根记台账 / profile 时用它。
///   与 `job_json_local` 的区别只是网络档：这里不装回环中继。
/// 参数：`lease` = 会话租约；容器身份按「租约 + agent」派生，同一 agent 名的不同夹具必须给不同租约。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_home(
    rw: &[PathBuf],
    cwd: &Path,
    lease: &str,
    prepared: bool,
    product_home: &Path,
) -> String {
    let grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    plan_json(
        cwd,
        false,
        grants,
        &format!(
            ",\"lease\":\"{}\",\"product_home\":\"{}\",\"ledger_dir\":\"{}\",\"prepared\":{}",
            lease,
            esc(product_home),
            esc(&product_home.join("data").join("state")),
            prepared
        ),
    )
}

/// 目的：回环中继档的守门进程入参：`net` 是 `Local { ports }`——容器里只放行这几个宿主本机端口。
///   约束：真跑中继要先用 `prepare_fence` 把授权写进本机（含本产品可执行文件那一条），再给 `prepared = true`。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_local(
    rw: &[PathBuf],
    cwd: &Path,
    prepared: bool,
    product_home: Option<&Path>,
    ports: &[u16],
) -> String {
    let grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    let ports = ports
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let home = match product_home {
        Some(h) => format!(",\"product_home\":\"{}\"", esc(h)),
        None => String::new(),
    };
    format!(
        "{{\"tag\":\"probe\",\"cwd\":\"{}\",\"grants\":[{}],\"net\":{{\"Local\":{{\"ports\":[{}]}}}}{},\"prepared\":{}}}",
        esc(cwd),
        grants.join(","),
        ports,
        home,
        prepared
    )
}

/// 目的：带 `FenceRunPolicy` 的守门进程入参——验“要求强制但机制不可用”时的拒绝路径。
/// 约束：缺省探针只测降级，主动要求 `allow_degraded=false` 才能钉住 fail-closed。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_net_policy(
    rw: &[PathBuf],
    cwd: &Path,
    prepared: bool,
    net: bool,
    require_fs: bool,
    require_net: bool,
    allow_degraded: bool,
) -> String {
    let grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    plan_json(
        cwd,
        net,
        grants,
        &format!(
            ",\"prepared\":{},\"policy\":{{\"require_fs\":{},\"require_net\":{},\"allow_degraded\":{}}}",
            prepared, require_fs, require_net, allow_degraded
        ),
    )
}

/// 目的：带**只读根**的守门进程入参（只读档的探针用）：`ro` 只授这一层（不递归），`prepared` 说明外层有没有做完本机授权。
///   只读根的授权只在 Windows 上需要写 ACE；unix 的机制在守门进程内自足，所以 prepared 传什么都行。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_ro(rw: &[PathBuf], ro: &[PathBuf], cwd: &Path, prepared: bool) -> String {
    let mut grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    grants.extend(ro.iter().map(|p| grant_json(p, "Read", "Dir")));
    plan_json(cwd, false, grants, &format!(",\"prepared\":{}", prepared))
}

/// 目的：带**只读子树**的守门进程入参：模块目录对 agent 只读时用它——整棵子树可读（`Read` + `Tree`）。
/// 参数：`lease` = 会话租约（同一 agent 名的不同夹具必须给不同租约）；`product_home` = 夹具的台账根
///   （给了就按它记台账 / 放容器临时目录，收尾才按同一根撤回；unix 的机制在守门进程内自足，可以不给）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn job_json_tree(
    rw: &[PathBuf],
    ro_tree: &[PathBuf],
    cwd: &Path,
    lease: &str,
    prepared: bool,
    product_home: Option<&Path>,
) -> String {
    let mut grants: Vec<String> = rw.iter().map(|p| grant_json(p, "Write", "Tree")).collect();
    grants.extend(ro_tree.iter().map(|p| grant_json(p, "Read", "Tree")));
    let home = match product_home {
        Some(h) => format!(",\"product_home\":\"{}\"", esc(h)),
        None => String::new(),
    };
    plan_json(
        cwd,
        false,
        grants,
        &format!(",\"lease\":\"{}\"{},\"prepared\":{}", lease, home, prepared),
    )
}

/// 目的：运行期交给工具进程的环境白名单：**问产品自己拿**（`--print-fence-env`），不在这里另抄一份（它随命令而变）。
///   探针必须在**同一个环境**里驱动守门进程：环境不同，围栏的真实行为就不同。
pub fn runtime_env(spec: &str, command: &str) -> Vec<(String, String)> {
    let out = Command::new(bin())
        .arg("--print-fence-env")
        .arg(spec)
        .arg("--")
        .arg(command)
        .output()
        .expect("问产品要环境白名单");
    assert!(
        out.status.success(),
        "环境白名单要能问出来：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            line.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect()
}

/// 起守门进程：先套运行期的环境（清空 + 白名单），再补调用方要的排障开关。
fn fenced_command(spec: &str, command: &str, extra: &[(&str, &str)]) -> Command {
    let mut cmd = Command::new(bin());
    cmd.arg("--fence-run").arg(spec).arg("--").arg(command);
    cmd.env_clear();
    for (k, v) in runtime_env(spec, command) {
        cmd.env(k, v);
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
    cmd
}

/// 目的：按运行期同一套逻辑起守门进程（同样的环境；Unix 独立进程组；Windows 靠它自己的 Job Object）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn spawn_fenced(spec: &str, command: &str) -> Child {
    spawn_fenced_env(spec, command, &[])
}

/// 目的：同上，并给守门进程补调用方要的环境（与 `prepare_fence_env` 用同一份 PATH 等）。
///   三路管道都接管：长驻服务探针要按行喂 stdin、读 stdout 并按需收 stderr。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn spawn_fenced_env(spec: &str, command: &str, extra: &[(&str, &str)]) -> Child {
    let mut cmd = fenced_command(spec, command, extra);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().expect("拉起守门进程")
}

/// 目的：与运行期 kill_tree 同一套语义：Unix 杀整个进程组，Windows 杀守门进程（Job Object 连根收）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn kill_like_runtime(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: kill(2) 无指针参数；pid 取自本进程 spawn 的 Child（尚未 wait 回收，pid 不会被复用），
    // 取负即针对 pgid=pid 的进程组（spawn_fenced 用 process_group(0) 让子进程当组长）；组已不存在
    // 也只是返回 ESRCH，无内存风险。返回值有意忽略：随后 wait 负责收尸。
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// 目的：跑一次守门进程，拿回（退出码, stdout, stderr）——环境与运行期一致。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn run_launcher(spec: &str, command: &str) -> (Option<i32>, String, String) {
    run_launcher_env(spec, command, &[])
}

/// 目的：同上，并给**守门进程**补上调用方要的环境（例如 macOS 的 profile 排障开关：它不在白名单里，探针自己带）。
pub fn run_launcher_env(
    spec: &str,
    command: &str,
    extra: &[(&str, &str)],
) -> (Option<i32>, String, String) {
    let out = fenced_command(spec, command, extra)
        .output()
        .expect("跑守门进程");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 目的：把作业 JSON 指到一条回报文件上（守门进程结构化回报：一条事件一行 JSON）。
///   为什么探针走路径形态：生产 Unix 由父进程接一个固定 fd 交给守门进程，探针没有那层父进程；
///   路径形态同一条通道、平台无关（守门进程两种都认）。
fn with_report(job: &str, path: &Path) -> String {
    let inner = job
        .trim_end()
        .strip_suffix('}')
        .expect("作业 JSON 要以 } 收尾");
    format!("{inner},\"report\":\"{}\"}}", esc(path))
}

/// 目的：读一条回报文件（不存在 = 没有通道 = 空事实；坏行、版本不符、不认识的成员一律忽略）。
fn report_path(tag: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "solomni-probe-fence-{tag}-{}-{seq}.jsonl",
        std::process::id()
    ));
    // 守门进程按追加打开：文件必须先存在（Windows 上还要保证建立时就允许共享读）。
    std::fs::File::create(&path).expect("建回报文件");
    path
}

/// 目的：守门进程按结构化事件交出的事实（降级/拒绝/围栏是否真装上/命令是否起过）。
///   为什么探针要读它：守门进程不再往 stderr 写面向用户的散文，结论只能从事件里认。
#[derive(Default, Debug)]
pub struct FenceEvents {
    degraded: Vec<(String, String)>,
    refused: Vec<(String, String)>,
    enforced: bool,
    exec: bool,
}

impl FenceEvents {
    /// 目的：从一个回报文件读回事件；读侧与守门进程同一套宽容规则。
    fn read(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut events = Self::default();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                continue;
            };
            if v["v"].as_u64() != Some(1) {
                continue;
            }
            let pair = || {
                (
                    v["piece"].as_str().unwrap_or_default().to_string(),
                    v["cause"].as_str().unwrap_or_default().to_string(),
                )
            };
            match v["e"].as_str() {
                Some("degraded") => events.degraded.push(pair()),
                Some("refused") => events.refused.push(pair()),
                Some("enforced") => events.enforced = true,
                Some("exec") => events.exec = true,
                _ => {}
            }
        }
        events
    }

    /// 目的：这一项围栏没装上时的原因（None = 装上了或没提）。
    #[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
    pub fn degraded_on(&self, piece: &str) -> Option<&str> {
        self.degraded
            .iter()
            .find(|(p, _)| p == piece)
            .map(|(_, cause)| cause.as_str())
    }

    /// 目的：这一项围栏被拒绝执行时的原因（None = 没拒绝）。
    #[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
    pub fn refused_on(&self, piece: &str) -> Option<&str> {
        self.refused
            .iter()
            .find(|(p, _)| p == piece)
            .map(|(_, cause)| cause.as_str())
    }

    /// 目的：我们写错了（机制自检已过、规则/profile 却被拒）——探针遇到必须响亮失败。
    #[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
    pub fn rejected(&self) -> bool {
        self.degraded
            .iter()
            .chain(self.refused.iter())
            .any(|(_, cause)| cause.ends_with("-rejected"))
    }

    /// 目的：这次要求的围栏是否真的都装上了（正向边界声明的前提）。
    #[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
    pub fn enforced(&self) -> bool {
        self.enforced
    }

    /// 目的：命令到底起过没有（有 exec 事件 = 起过，退出码才算工具自己的）。
    pub fn exec(&self) -> bool {
        self.exec
    }

    /// 目的：panic 文本里要看得见的结构化事实。
    pub fn describe(&self) -> String {
        let list = |items: &[(String, String)]| {
            items
                .iter()
                .map(|(piece, cause)| format!("{piece}:{cause}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        format!(
            "degraded=[{}] refused=[{}] enforced={} exec={}",
            list(&self.degraded),
            list(&self.refused),
            self.enforced,
            self.exec
        )
    }
}

/// 目的：跑一次守门进程，并把它的结构化回报一并读回（环境与运行期一致）。
pub fn run_launcher_events(
    spec: &str,
    command: &str,
    extra: &[(&str, &str)],
) -> (Option<i32>, String, String, FenceEvents) {
    let path = report_path("run");
    let spec = with_report(spec, &path);
    let (code, out, err) = run_launcher_env(&spec, command, extra);
    let events = FenceEvents::read(&path);
    let _ = std::fs::remove_file(&path);
    (code, out, err, events)
}

/// 目的：给一个子进程装上「内核拒绝建命名空间」的现场——exec 之前装一条只拦 `unshare(2)` 的
///   seccomp 过滤器，命中就返回 `EPERM`。
/// 为什么这样造现场：Ubuntu 23.10+ 默认用 AppArmor 挡住未受约束进程建 user namespace
///   （`kernel.apparmor_restrict_unprivileged_userns=1`），被测代码在那种机器上看到的就是 `unshare`
///   返回 `EPERM`。这里造的是**同一个 syscall 上的同一个 errno**，不是把产品的自检谎报成不可用
///   （那条路另有 `SELFCHECK_FAIL_FLAG`），也不需要 root、不改本机状态。
/// 约束：`pre_exec` 里只许系统调用（fork 之后可能还有别的线程在跑），所以过滤器数组提前备好；
///   装不上 = 造不出受限现场，让 `spawn` 直接失败并响亮报错，绝不降级成跳过。
///   为拿到跨 fork 的稳定指针这里 `Box::leak` 了几条指令（几十字节），测试进程退出即回收。
/// 形状参照：`crates/kernel/src/kernel/detail/confine/linux.rs` 的 `network_filter`（同一套 BPF 编码）。
#[cfg(target_os = "linux")]
fn deny_namespaces(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // BPF 编码：0x20 = BPF_LD|BPF_W|BPF_ABS，0x15 = BPF_JMP|BPF_JEQ|BPF_K，0x06 = BPF_RET|BPF_K。
    const BPF_LOAD_NR: u16 = 0x20;
    const BPF_JEQ: u16 = 0x15;
    const BPF_RET: u16 = 0x06;
    const RET_ERRNO_EPERM: u32 = 0x0005_0000 | 1;
    const RET_ALLOW: u32 = 0x7fff_0000;
    let filter = Box::leak(
        vec![
            // seccomp_data.nr 在偏移 0：先取 syscall 号。
            libc::sock_filter {
                code: BPF_LOAD_NR,
                jt: 0,
                jf: 0,
                k: 0,
            },
            libc::sock_filter {
                code: BPF_JEQ,
                jt: 0,
                jf: 1,
                k: libc::SYS_unshare as u32,
            },
            libc::sock_filter {
                code: BPF_RET,
                jt: 0,
                jf: 0,
                k: RET_ERRNO_EPERM,
            },
            libc::sock_filter {
                code: BPF_RET,
                jt: 0,
                jf: 0,
                k: RET_ALLOW,
            },
        ]
        .into_boxed_slice(),
    );
    let len = filter.len() as libc::c_ushort;
    // 裸指针不是 Sync，`pre_exec` 的闭包要求 Send + Sync：地址按 usize 带走，进闭包再还原。
    let addr = filter.as_mut_ptr() as usize;
    // SAFETY: pre_exec 的闭包在 fork 之后、exec 之前的子进程里跑，只许异步信号安全操作：这里只做
    // prctl 系统调用与 errno 读取（构造 io::Error 不分配、不加锁）；先 PR_SET_NO_NEW_PRIVS 再装过滤器，
    // 满足非特权装 seccomp 的内核前置；过滤器数组已 Box::leak，子进程继承同一地址空间，指针与 len
    // （4 条指令）在调用期间恒有效，地址经 usize 往返不改变指向。
    unsafe {
        cmd.pre_exec(move || {
            let prog = libc::sock_fprog {
                len,
                filter: addr as *mut libc::sock_filter,
            };
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER as libc::c_ulong,
                &prog,
            ) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// 目的：受限现场（见 `deny_namespaces`）下跑一次守门进程，并读回它的结构化回报。
#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn run_launcher_events_namespaces_denied(
    spec: &str,
    command: &str,
    extra: &[(&str, &str)],
) -> (Option<i32>, String, String, FenceEvents) {
    let path = report_path("run-denied");
    let spec = with_report(spec, &path);
    let mut cmd = fenced_command(&spec, command, extra);
    deny_namespaces(&mut cmd);
    let out = cmd.output().expect("在受限现场跑守门进程");
    let events = FenceEvents::read(&path);
    let _ = std::fs::remove_file(&path);
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        events,
    )
}

/// 目的：受限现场下问一次产品的只读入口（`--print-host-capabilities` / `--fence-verify` 这一类）。
/// 约束：这两条只读本机事实、不装围栏也不执行命令，环境沿用调用方的（与不受限那一趟同条件才有可比性）。
#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn run_namespaces_denied(args: &[&str]) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    deny_namespaces(&mut cmd);
    let out = cmd.output().expect("在受限现场跑产品入口");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 目的：非 Linux 平台没有「非特权命名空间」这一档，这两个入口只用来让别的主机仍能编译这份探针。
#[cfg(not(target_os = "linux"))]
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn run_launcher_events_namespaces_denied(
    _spec: &str,
    _command: &str,
    _extra: &[(&str, &str)],
) -> (Option<i32>, String, String, FenceEvents) {
    panic!("受限现场只在 Linux 上造：非 Linux 主机这条用例应被 ignore 掉，不该跑到这里");
}

#[cfg(not(target_os = "linux"))]
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn run_namespaces_denied(_args: &[&str]) -> (Option<i32>, String, String) {
    panic!("受限现场只在 Linux 上造：非 Linux 主机这条用例应被 ignore 掉，不该跑到这里");
}

/// 目的：预写围栏授权（`--fence-prepare`）：只把授权写进本机，不执行命令。
///   为什么探针需要它：容器里要跑**本产品自己的**中继进程，而它那条单文件只读授权只能由授权这一步写下；
///   真实会话里这是外层工具进程做的事，探针没有那层，所以直接调同一个入口。
/// 约束：台账与容器临时目录的落点是 **spec 里的 `product_home`**（`--fence-prepare` 在取根之前分派，`--root` 不参与）；
///   夹具必须把 `product_home` 写成夹具根，收尾才能按同一个根撤回。
/// 返回：（退出码, stdout, stderr）；0 = 必要落点全授上。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn prepare_fence(spec: &str, command: &str) -> (Option<i32>, String, String) {
    prepare_fence_env(spec, command, &[])
}

/// 目的：同上，并给**授权进程**补上调用方要的环境：解释器是按它的 PATH 解析的，
///   所以探针要把 PATH 钉在自己的夹具解释器上时，授权与运行必须看到**同一份** PATH——
///   否则授权授的是一个目录，容器里跑的是另一个（真机见过：授权跳过了，容器报 Access is denied）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn prepare_fence_env(
    spec: &str,
    command: &str,
    extra: &[(&str, &str)],
) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(bin());
    cmd.arg("--fence-prepare").arg(spec).arg("--").arg(command);
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("预写围栏授权");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 目的：按**这个夹具根**的台账收尾：只撤本根记过的授权、快照与 profile。
/// 约束：绝不调用全机的 `--fence-clean`；根必须由本测试独占（`scratch` 保证）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn fence_clean_local(root: &Path) -> Result<(), String> {
    let out = Command::new(bin())
        .arg("--fence-clean-local")
        .arg("--root")
        .arg(root)
        .output();
    match out {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // 行首不能是 [探针]：那是「环境跳过」的诚实标记，门禁会把它算成一条安全探针跳过（CI 不容忍）。
            eprintln!("围栏按根收尾：{}{}", stdout, stderr);
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "按根收尾失败（exit={:?}）：{}{}",
                    out.status.code(),
                    stdout,
                    stderr
                ))
            }
        }
        Err(e) => Err(format!("按根收尾没跑起来：{}", e)),
    }
}

/// 目的：夹具收尾的 RAII guard：断言失败 / panic 展开时也会按根收尾。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub struct FenceCleanup {
    root: PathBuf,
}

impl FenceCleanup {
    /// 目的：立即收尾（重复调用是幂等的；Drop 还会再调一次兜底）。
    #[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
    pub fn clean_now(&self) -> Result<(), String> {
        fence_clean_local(&self.root)
    }
}

impl Drop for FenceCleanup {
    fn drop(&mut self) {
        // Drop 里不能 panic（会盖住真正的断言失败）：失败只如实打出来，显式调用点负责断言。
        if let Err(e) = self.clean_now() {
            eprintln!("[探针] 围栏按根收尾失败：{}", e);
        }
    }
}

/// 目的：为一个夹具根挂上按根收尾；根必须由本测试独占。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn fence_cleanup(root: &Path) -> FenceCleanup {
    FenceCleanup {
        root: root.to_path_buf(),
    }
}

/// 目的：读这个根台账里记着的容器 profile 名（没有就 None）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn ledger_profile_name(root: &Path) -> Option<String> {
    let out = Command::new(bin())
        .arg("--root")
        .arg(root)
        .arg("--fence-ledger")
        .output()
        .expect("读围栏台账");
    let view: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    view["entries"]
        .as_array()?
        .iter()
        .find(|e| e["kind"] == "profile")
        .and_then(|e| e["path"].as_str())
        .map(str::to_string)
}

/// 目的：本环境是否不允许容器围栏（探针据此如实跳过——依据是环境结论，不是被测代码的成功与否）。
///   判据是结构化事件：文件系统那一项没装上、且原因是环境挡住（`env-blocked`）或机制不可用（`unavailable`）。
///   规则被拒（`broken`/`*-rejected`）不算环境结论，那是我方写错，探针要响亮失败。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn env_blocks_container(events: &FenceEvents) -> bool {
    matches!(
        events.degraded_on("fs"),
        Some("env-blocked" | "unavailable")
    )
}

/// 目的：`--fence-prepare`（外层授权这一步）没成：本环境建不出容器身份或写不了目录 ACL。
///   为什么这里还看文本：授权发生在父进程，那条路不在本缺口范围内（结构化回报只覆盖守门进程）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn prepare_was_refused(err: &str) -> bool {
    err.contains("授不上")
}

/// 目的：这一项围栏本机没装上（环境结论）→ 调用方如实跳过；规则被拒 = 我们写错了，响亮失败。
///   判据只认结构化回报：守门进程不再往 stderr 写面向用户的散文。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn unenforced(events: &FenceEvents, piece: &str) -> bool {
    assert!(
        !events.rejected(),
        "围栏规则被拒（规则/profile 写错，不是环境不允许）：{}",
        events.describe()
    );
    match events.degraded_on(piece) {
        Some(_) => {
            eprintln!(
                "[探针] 本机 {piece} 围栏不产生实际约束（环境结论，如实跳过，不作为通过）：{}",
                events.describe()
            );
            true
        }
        None => false,
    }
}

/// 目的：测试专用的自检注入开关（与 crates/kernel/src/kernel/detail/confine.rs 的 SELFCHECK_FAIL_FLAG 一致）。
///   打开它 = 让机制验证确定性地报「本机不允许」，用来覆盖那条正常 runner 上碰不到的分支。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub const SELFCHECK_FAIL_FLAG: &str = "SOLOMNI_FENCE_SELFCHECK_FAIL";

/// 目的：机制验证（机器可读）：**不装围栏、不写任何权限项**，只问"这次能不能强制住"。
///   三态原话交回调用方（enforced / env-unavailable / broken）：探针据此决定 env-skip 还是失败。
pub fn verify_fence(spec: &str, command: &str) -> String {
    verify_fence_with(spec, command, &[])
}

/// 目的：同上，并给守门进程补上调用方要的环境（例如测试专用的自检注入开关）。
pub fn verify_fence_with(spec: &str, command: &str, extra: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(bin());
    cmd.arg("--fence-verify")
        .arg(spec)
        .arg("--")
        .arg(command)
        .env_clear()
        .envs(runtime_env(spec, command));
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("问产品要机制验证结论");
    assert!(
        out.status.success(),
        "机制验证要能跑完：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// 目的：自检已确认机制有效却仍装不上 = 我们写错了（不是环境不允许）。
///   与守门进程结构化回报里的 `*-rejected` 原因同义（探针看 `FenceEvents::rejected`）。
pub fn verdict_is_broken(verdict: &str) -> bool {
    verdict.starts_with("broken")
}

/// 目的：本环境不允许装围栏（环境结论：如实跳过，而不是失败）。
pub fn verdict_is_env_unavailable(verdict: &str) -> bool {
    verdict.starts_with("env-unavailable")
}

/// 目的：本机可用的 python 可执行名（没有就 None）。
///   平台差异如实处理：Linux / macOS 常见的是 python3，Windows 常见的是 python。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn python_name() -> Option<&'static str> {
    for name in ["python", "python3"] {
        if let Ok(o) = Command::new(name).arg("-c").arg("print(1)").output()
            && o.status.success()
        {
            return Some(name);
        }
    }
    None
}

/// 目的：本机有没有能用的 python（没有就如实跳过需要它的探针）。
///   平台差异如实处理：Linux / macOS 常见的是 python3，Windows 常见的是 python。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn python_command(script: &str) -> Option<String> {
    python_name().map(|name| format!("{} -c \"{}\"", name, script))
}

/// 目的：等一会儿（探针里等子进程写文件用）。
#[allow(dead_code, reason = "共享探针模块，按测试目标子集消费")]
pub fn wait(d: Duration) {
    std::thread::sleep(d);
}
