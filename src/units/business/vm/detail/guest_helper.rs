//! 目的：Linux guest 内的执行助手——把 host 侧翻好的 per-agent 允许集交给 Landlock，再执行命令。
//! 管：助手脚本文本、装进 guest、在 boot 后确认它可执行；超时/退出杀整棵进程树、环境白名单与输出由同一份策略驱动。
//! 不管：策略从哪里来（host 侧 FencePlan）、guest 通道实现（qemu.rs）。
//! 联动：qemu.rs 在挂载后调用 install；exec_fenced 用 `HELPER_PATH` 执行；诊断协议常量在 `domain/diagnose.rs`。

use crate::units::business::vm::domain::guest::GuestRun;
use crate::units::business::vm::ports::GuestChannel;

/// 目的：助手缺省超时（与本机守门进程的 30 秒同一口径）；每次执行的 timeout_secs 由策略给，缺省用它。
#[allow(dead_code)]
pub const HELPER_TIMEOUT_SECS: u64 = 30;

/// 目的：助手诊断行的统一前缀（围栏装不上 / 起不了进程这类「没执行」的事实）。
pub const HELPER_DIAG_PREFIX: &str = "solomni-guest-fence: ";

/// 目的：被信号结束的机器标记——通道据此产出「退出码未知（被信号结束）」并剥掉标记。
pub const HELPER_SIGNAL_MARKER: &str = "solomni-guest-fence: signal";

// 协议常量的唯一定义在 domain/diagnose.rs；这里重导出，维持通道侧与测试的既有取用面。
pub use crate::units::business::vm::domain::diagnose::{HELPER_PATH, HELPER_TIMEOUT_MARKER};

/// 目的：独立 solomni-mini 在 guest 的安装位置；宿主启动后用 QGA 传入，并由 shell-only 入口直通。
pub const MINI_GUEST_PATH: &str = "/opt/solomni/bin/solomni";

/// 目的：助手脚本正文。guest 只需 python3（虚拟根基线已自证）；缺 python3 时执行必然失败，不降级。
pub const HELPER_SCRIPT: &str = r#"#!/usr/bin/env python3
import ctypes
import json
import os
import signal
import subprocess
import sys
import time
import warnings

warnings.filterwarnings("ignore", category=DeprecationWarning)

SYS_CREATE = 444
SYS_ADD = 445
SYS_RESTRICT = 446
RULE_PATH_BENEATH = 1
CLONE_NEWNET = 0x40000000
CHILD = None
# 规则路径的 O_PATH fd 要活到 helper 退出（子进程仍在跑）：9p 默认 cache=none 不复用 inode，
# 规则绑定子目录 inode 后，dentry 一旦被回收，后续查找拿到的新 inode 就匹配不上，围栏会拒绝合法写。
# fd 带 CLOEXEC、不继承给子进程，只在父进程里钉住 dentry / inode。
KEEP_FDS = []


def on_term(signum, frame):
    child = CHILD
    if child is not None:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except OSError:
            pass
    # 取消由宿主侧的取消旗判定（通道据此产出「用户停止」状态行）；这里只杀树、只留退出码。
    sys.exit(143)


def die(msg):
    sys.stderr.write("solomni-guest-fence: " + msg + "\n")
    sys.exit(111)


def add_dir(path, rights, ruleset, read_ok, handled):
    if not path:
        return
    try:
        pfd = os.open(path, os.O_PATH | os.O_CLOEXEC)
    except OSError:
        return
    if os.path.isdir(path):
        allowed = rights
    else:
        allowed = ((1 << 0) | (1 << 1) | (1 << 2)) & rights
        if rights & (1 << 13):
            allowed |= 1 << 13
        if rights & (1 << 14):
            allowed |= 1 << 14
    rule = PathBeneath(allowed, pfd)
    if libc.syscall(SYS_ADD, ruleset, RULE_PATH_BENEATH, ctypes.byref(rule), 0) < 0:
        die("landlock_add_rule(" + path + "): " + os.strerror(ctypes.get_errno()))
    # 不在这里 close：见 KEEP_FDS。提前关闭，9p 子目录规则会随 dentry 回收失配。
    KEEP_FDS.append(pfd)


def required_dir(path, rights, ruleset, read_ok, handled):
    if not path:
        return
    if not os.path.exists(path):
        die("permission root is missing: " + path)
    add_dir(path, rights, ruleset, read_ok, handled)


def install_dir(bin_dir):
    leaf = os.path.basename(bin_dir).lower()
    if leaf in ("bin", "scripts"):
        up = os.path.dirname(bin_dir)
        if up and up != "/":
            return up
    return bin_dir


def shebang_words(path):
    try:
        with open(path, "rb") as f:
            first = f.readline(256)
    except OSError:
        return []
    if not first.startswith(b'#!'):
        return []
    text = first[2:].decode("utf-8", "replace").strip()
    return text.split()


def path_command(name, path_var):
    if not name:
        return ""
    if os.path.isabs(name):
        return name if os.path.isfile(name) and os.access(name, os.X_OK) else ""
    for entry in path_var.split(":"):
        entry = entry.strip('"')
        if not entry:
            continue
        candidate = os.path.join(entry, name)
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return ""


def follow_interpreters(path, path_var, dirs, seen, add_self=True):
    # 看这层入口的真身目录；脚本再沿 shebang 找它自己 exec 的解释器（如 npm -> env -> node）。
    # add_self=False：命令里直接执行的相对脚本（其所在目录早由 rw 规则覆盖），只追它的解释器。
    if not path or path in seen:
        return
    seen.add(path)
    if add_self:
        dirs.add(install_dir(os.path.dirname(path)))
    real = os.path.realpath(path)
    if add_self and real != path:
        dirs.add(install_dir(os.path.dirname(real)))
    words = shebang_words(real)
    if not words:
        return
    interp = words[0]
    if os.path.basename(interp) == "env":
        i = 1
        while i < len(words) and (words[i].startswith("-") or "=" in words[i]):
            i += 1
        if i < len(words):
            follow_interpreters(path_command(words[i], path_var), path_var, dirs, seen)
        return
    if os.path.isabs(interp) and os.access(interp, os.X_OK):
        follow_interpreters(interp, path_var, dirs, seen)


def interpreter_dirs(script, cwd="", path_var=None):
    if path_var is None:
        path_var = os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin")
    dirs = set()
    seen = set()
    for raw in script.replace("\n", " ").split(" "):
        token = raw.strip("\"'()")
        if not token or token.startswith(("-", "/", "%")):
            continue
        if os.path.isabs(token):
            continue
        candidate = path_command(token, path_var)
        if candidate:
            follow_interpreters(candidate, path_var, dirs, seen)
            continue
        local = os.path.join(cwd, token) if cwd else ""
        if local and os.path.isfile(local) and os.access(local, os.X_OK):
            follow_interpreters(local, path_var, dirs, seen, False)
    return sorted(d for d in dirs if d and os.path.isdir(d))


def read_text(path):
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


def cpu_counters():
    for line in read_text("/proc/stat").splitlines():
        if line.startswith("cpu "):
            vals = []
            for part in line.split()[1:]:
                try:
                    vals.append(int(part))
                except ValueError:
                    vals.append(0)
            while len(vals) < 8:
                vals.append(0)
            return vals[:8]
    return [0, 0, 0, 0, 0, 0, 0, 0]


def counter_sum(vals):
    total = 0
    for v in vals:
        total += v
    return total


def read_pid_stat(pid):
    data = read_text("/proc/" + str(pid) + "/stat")
    if not data:
        return None
    left = data.find("(")
    right = data.rfind(")")
    if left < 0 or right < left:
        return None
    comm = data[left + 1:right]
    rest = data[right + 2:].split()
    if len(rest) < 20:
        return None
    try:
        return {
            "state": rest[0],
            "ppid": int(rest[1]),
            "ticks": int(rest[11]) + int(rest[12]),
            "starttime": int(rest[19]),
            "comm": comm,
        }
    except (ValueError, IndexError):
        return None


def process_table():
    table = {}
    try:
        names = os.listdir("/proc")
    except OSError:
        return table
    for name in names:
        if not name.isdigit():
            continue
        pid = int(name)
        stat = read_pid_stat(pid)
        if stat is None:
            continue
        table[pid] = stat
    return table


def read_rss_kb(pid):
    for line in read_text("/proc/" + str(pid) + "/status").splitlines():
        if line.startswith("VmRSS:"):
            parts = line.split()
            if len(parts) >= 2:
                try:
                    return int(parts[1])
                except ValueError:
                    return 0
    return 0


def read_args(pid, fallback):
    text = read_text("/proc/" + str(pid) + "/cmdline").replace(chr(0), " ").strip()
    if not text:
        text = fallback
    return text[:80]


def read_meminfo():
    out = {}
    for line in read_text("/proc/meminfo").splitlines():
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        parts = value.split()
        if not parts:
            continue
        try:
            out[key.strip()] = int(parts[0])
        except ValueError:
            continue
    return out


def read_loadavg():
    parts = read_text("/proc/loadavg").split()
    values = []
    for i in range(3):
        try:
            values.append(round(float(parts[i]), 2))
        except (ValueError, IndexError):
            values.append(0.0)
    return values


def read_uptime():
    parts = read_text("/proc/uptime").split()
    try:
        return float(parts[0])
    except (ValueError, IndexError):
        return 0.0


def read_mounts():
    out = []
    for line in read_text("/proc/mounts").splitlines():
        parts = line.split()
        if len(parts) < 3:
            continue
        source = parts[0]
        target = parts[1]
        fstype = parts[2]
        try:
            st = os.statvfs(target)
        except OSError:
            continue
        total = st.f_blocks * st.f_frsize
        free = st.f_bavail * st.f_frsize
        if total <= 0:
            continue
        out.append({
            "source": source[:120],
            "target": target[:160],
            "fstype": fstype[:32],
            "total_kb": total // 1024,
            "free_kb": free // 1024,
        })
        if len(out) >= 40:
            break
    return out


def read_nproc():
    try:
        return max(1, len(os.sched_getaffinity(0)))
    except (AttributeError, OSError):
        cpus = os.cpu_count()
        if cpus and cpus > 0:
            return cpus
        return 1


def read_hz():
    try:
        hz = int(os.sysconf("SC_CLK_TCK"))
    except (AttributeError, ValueError, OSError):
        hz = 100
    if hz < 1:
        return 100
    return hz


def encode_report(report):
    return json.dumps(report, ensure_ascii=False, separators=(",", ":"))


def shrink_report(report):
    limit = 11800
    if len(encode_report(report)) > limit:
        for row in report["processes"]:
            row["args"] = row["args"][:24]
            row["comm"] = row["comm"][:16]
        report["truncated"] = True
    # 先收进程表，再收挂载表：挂载事实是共享档判据，不能先被进程表挤掉。
    while len(encode_report(report)) > limit and report["processes"]:
        report["processes"].pop()
        report["truncated"] = True
    while len(encode_report(report)) > limit and len(report["mounts"]) > 8:
        report["mounts"].pop()
        report["truncated"] = True
    if len(encode_report(report)) > limit:
        report["mounts"] = []
        report["processes"] = []
        report["truncated"] = True
    return report


def collect_diagnosis():
    first = process_table()
    first_cpu = cpu_counters()
    time.sleep(1.0)
    second = process_table()
    second_cpu = cpu_counters()
    up = read_uptime()
    hz = read_hz()
    ncpu = read_nproc()
    delta_total = counter_sum(second_cpu) - counter_sum(first_cpu)
    if delta_total < 1:
        delta_total = 1
    rows = []
    for pid in second:
        stat = second[pid]
        before = first.get(pid)
        delta = 0
        if before is not None:
            delta = stat["ticks"] - before["ticks"]
        if delta < 0:
            delta = 0
        percent = round(delta / float(delta_total) * 100.0 * ncpu, 1)
        etime = up - stat["starttime"] / float(hz)
        if etime < 0:
            etime = 0.0
        rows.append({
            "pid": pid,
            "ppid": stat["ppid"],
            "state": stat["state"][:8],
            "cpu_percent": percent,
            "rss_kb": read_rss_kb(pid),
            "etime_secs": int(etime),
            "comm": stat["comm"][:64],
            "args": read_args(pid, stat["comm"]),
        })
    process_total = len(rows)
    rows.sort(key=lambda row: (row["cpu_percent"], row["rss_kb"]), reverse=True)
    truncated = process_total > 80
    rows = rows[:80]
    mem = read_meminfo()
    total_kb = mem.get("MemTotal", 0)
    available_kb = mem.get("MemAvailable", 0)
    if available_kb == 0:
        available_kb = mem.get("MemFree", 0) + mem.get("Buffers", 0) + mem.get("Cached", 0)
    used_percent = 0.0
    if total_kb > 0:
        used_percent = round((total_kb - available_kb) * 100.0 / total_kb, 1)
    if used_percent < 0:
        used_percent = 0.0
    cpu = cpu_counters()
    cpu_sum = counter_sum(cpu)
    idle_percent = 0.0
    if cpu_sum > 0:
        idle_percent = round(cpu[3] * 100.0 / cpu_sum, 1)
    report = {
        "uptime_secs": round(up, 1),
        "loadavg": read_loadavg(),
        "process_total": process_total,
        "truncated": truncated,
        "processes": rows,
        "memory": {
            "total_kb": total_kb,
            "available_kb": available_kb,
            "free_kb": mem.get("MemFree", 0),
            "buffers_kb": mem.get("Buffers", 0),
            "cached_kb": mem.get("Cached", 0),
            "swap_total_kb": mem.get("SwapTotal", 0),
            "swap_free_kb": mem.get("SwapFree", 0),
            "used_percent": used_percent,
        },
        "cpu": {
            "user": cpu[0],
            "nice": cpu[1],
            "system": cpu[2],
            "idle": cpu[3],
            "iowait": cpu[4],
            "irq": cpu[5],
            "softirq": cpu[6],
            "steal": cpu[7],
            "idle_percent": idle_percent,
        },
        "mounts": read_mounts(),
        "guest": {
            "kernel": os.uname().release[:120],
            "nproc": ncpu,
        },
    }
    return shrink_report(report)


def run_diagnosis():
    try:
        report = collect_diagnosis()
    except Exception as exc:
        sys.stderr.write("solomni-guest-diagnose: " + str(exc) + "\n")
        sys.stderr.flush()
        sys.exit(111)
    sys.stdout.write(encode_report(report) + "\n")
    sys.stdout.flush()
    sys.exit(0)


def main():
    global CHILD
    if len(sys.argv) != 2:
        die("usage: policy.json")
    path = sys.argv[1]
    with open(path, "r", encoding="utf-8") as f:
        policy = json.load(f)
    try:
        os.unlink(path)
    except OSError:
        pass
    # 本机把本次 timeout_secs 写进策略；缺省 / 非法值退回 30 秒（helper 始终有界）。
    try:
        timeout_secs = int(policy.get("timeout_secs", 30))
    except (TypeError, ValueError):
        timeout_secs = 30
    if timeout_secs < 1:
        timeout_secs = 1
    # host 取消：QGA 发 SIGTERM 给 helper，handler 杀掉子进程组再退出。
    signal.signal(signal.SIGTERM, on_term)

    global libc
    libc = ctypes.CDLL(None, use_errno=True)
    abi = libc.syscall(SYS_CREATE, None, 0, 1)
    if abi < 1:
        die("landlock is unavailable")
    handled = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6)
    handled |= (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12)
    if abi >= 2:
        handled |= 1 << 13
    if abi >= 3:
        handled |= 1 << 14

    global PathBeneath
    class Ruleset(ctypes.Structure):
        _fields_ = [("handled_access_fs", ctypes.c_uint64)]

    class PathBeneath(ctypes.Structure):
        _pack_ = 1
        _fields_ = [("allowed_access", ctypes.c_uint64), ("parent_fd", ctypes.c_int32)]

    attr = Ruleset(handled)
    fd = libc.syscall(SYS_CREATE, ctypes.byref(attr), ctypes.sizeof(attr), 0)
    if fd < 0:
        die("landlock_create_ruleset: " + os.strerror(ctypes.get_errno()))

    read_ok = (1 << 0) | (1 << 2) | (1 << 3)
    write_file = 1 << 1
    # 运行基线：由宿主按 kernel 契约传下来，与本机 Linux 后端同一份。
    baseline_ro = policy.get("baseline_ro")
    if not isinstance(baseline_ro, list) or not baseline_ro:
        die("permission baseline is missing")
    baseline_rw = set(policy.get("baseline_rw", []))
    for base in baseline_ro:
        rights = read_ok | write_file if base in baseline_rw else read_ok
        add_dir(base, rights, fd, read_ok, handled)
    for p in policy.get("ro_tree", []) + policy.get("ro", []):
        required_dir(p, read_ok, fd, read_ok, handled)
    cwd = policy.get("cwd", "")
    if cwd:
        ordinary = cwd
        if os.path.isdir(ordinary):
            add_dir(ordinary, read_ok, fd, read_ok, handled)
    for p in policy.get("rw", []):
        required_dir(p, handled, fd, read_ok, handled)
    private = policy.get("private", "")
    if private:
        required_dir(private, handled, fd, read_ok, handled)
    exec_home = policy.get("exec_home", "")
    if exec_home and not policy.get("diagnose"):
        for sub in ("", "tmp", "bin", ".local/bin"):
            try:
                os.makedirs(os.path.join(exec_home, sub), exist_ok=True)
            except OSError as e:
                die("exec_home(" + exec_home + "): " + str(e))
        add_dir(exec_home, handled, fd, read_ok, handled)
        # 受控端点配置按 $HOME/.work 找：把沙箱的 work 实例挂过来，HOME 换了之后 `solomni work` 仍能走端点。
        if private:
            link = os.path.join(exec_home, ".work")
            if not os.path.lexists(link):
                try:
                    os.symlink(private.rstrip("/") + "/.work", link)
                except OSError:
                    pass
    # Landlock 用的 PATH 先带 guest-tools 的入口目录：稍后子进程 env 的 PATH 也会这样前置；
    # 若仍按宿主的旧 PATH 查解释器，/opt/solomni/bin/solomni 会被 Landlock 拒绝，shell 会回落到旧的 /usr/local/bin/solomni。
    landlock_path = os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin")
    try:
        with open("/opt/solomni/guest-tools.json", "r", encoding="utf-8") as tools_file:
            tools_manifest = json.load(tools_file)
        tools_path = [p for p in tools_manifest.get("path", []) if isinstance(p, str) and p]
        if tools_path:
            landlock_path = ":".join(tools_path) + ":" + landlock_path
    except (OSError, ValueError):
        pass
    for p in interpreter_dirs(policy.get("script", ""), cwd, landlock_path):
        add_dir(p, read_ok, fd, read_ok, handled)

    if libc.prctl(38, 1, 0, 0, 0) != 0:
        die("prctl(PR_SET_NO_NEW_PRIVS): " + os.strerror(ctypes.get_errno()))
    if libc.syscall(SYS_RESTRICT, fd, 0) < 0:
        die("landlock_restrict_self: " + os.strerror(ctypes.get_errno()))
    os.close(fd)

    # 系统级只读诊断：Landlock 已 restrict（只读根由策略给），不 spawn 命令、只采 /proc。
    if policy.get("diagnose"):
        run_diagnosis()

    if cwd:
        try:
            os.chdir(cwd)
        except OSError as e:
            die("chdir(" + cwd + "): " + str(e))

    # 环境白名单：不继承守护进程环境；只保留运行时需要的最小集合 + 该模块的隐秘字段名。
    keep = ("PATH", "LANG", "LC_ALL", "TZ", "PYTHONIOENCODING", "PYTHONUTF8")
    env = {k: os.environ[k] for k in keep if k in os.environ}
    # QGA 不保证带 PATH（也可能给空串）；不给默认值，g++ 的 collect2 会找不到 ld。
    if not env.get("PATH"):
        env["PATH"] = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
    for k in policy.get("env_names", []):
        if k and k in os.environ:
            env[k] = os.environ[k]
    # guest-tools 的清单是工具入口 PATH 的事实来源；没有这张清单时沿用镜像基线。
    try:
        with open("/opt/solomni/guest-tools.json", "r", encoding="utf-8") as tools_file:
            tools_manifest = json.load(tools_file)
        tools_path = [p for p in tools_manifest.get("path", []) if isinstance(p, str) and p]
        if tools_path:
            env["PATH"] = ":".join(tools_path + [env.get("PATH", "")])
    except (OSError, ValueError):
        pass
    home = exec_home or private or cwd
    if home:
        env["HOME"] = home
        scratch = os.path.join(exec_home, "tmp") if exec_home else home
        env["TMPDIR"] = scratch
        env["TMP"] = scratch
        env["TEMP"] = scratch
    if exec_home:
        env["PATH"] = (os.path.join(exec_home, ".local", "bin") + ":"
                       + os.path.join(exec_home, "bin") + ":" + env["PATH"])

    # 默认镜像带 bash：shell 工具的顶层命令优先 bash -c；没有就回退 /bin/sh（Debian 上是 dash）。
    # /bin/sh 的链接本身不动——shebang / `sh 脚本` / npm 自己的 script-shell 仍按 sh。
    shell = "/usr/bin/bash" if os.access("/usr/bin/bash", os.X_OK) else "/bin/sh"
    env["SHELL"] = shell
    env["npm_config_script_shell"] = shell

    # 本次调用没有网络 reach：给子进程一个空网络命名空间。失败必须 fail-closed，
    # 不能把"应该断网"悄悄降级成"照常联网"。
    if not policy.get("net", True):
        if libc.unshare(CLONE_NEWNET) != 0:
            die("unshare(CLONE_NEWNET): " + os.strerror(ctypes.get_errno()))

    try:
        child = subprocess.Popen(
            [shell, "-c", policy.get("script", "")],
            env=env,
            cwd=cwd or None,
            start_new_session=True,
        )
    except OSError as e:
        die("spawn(" + shell + "): " + str(e))
    CHILD = child
    try:
        code = child.wait(timeout=timeout_secs)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except OSError:
            pass
        try:
            child.wait(timeout=5)
        except Exception:
            pass
        sys.stderr.write("solomni-guest-fence: timeout\n")
        sys.stderr.flush()
        sys.exit(124)
    if code is None or code < 0:
        sys.stderr.write("solomni-guest-fence: signal\n")
        sys.stderr.flush()
        sys.exit(111)
    sys.exit(code)


main()
"#;

/// 目的：把 host 的围栏助手与独立 solomni-mini 装进 guest（先建目录、写脚本/二进制、给执行位）；任一步失败都返回原因。
/// 约束：助手来自本产品的 HELPER_SCRIPT；mini 来自 `GuestSpec.guest_cli`（不再从 guest-tools 层取）。
pub fn install(
    channel: &mut dyn GuestChannel,
    mini: Option<&std::path::Path>,
) -> Result<(), String> {
    let mk = channel.exec(&GuestRun {
        command: "mkdir -p /usr/local/sbin /opt/solomni/bin".to_string(),
        args_json: "{}".to_string(),
        env: Vec::new(),
        cwd: String::new(),
        timeout_secs: 30,
        output_limit: crate::units::business::vm::domain::guest::OutputLimit::Head,
        local_home: false,
    });
    if !mk.ok {
        return Err(format!("建 guest 助手目录失败：{}", mk.output));
    }
    channel.put_file(HELPER_PATH, HELPER_SCRIPT.as_bytes())?;
    if let Some(mini) = mini {
        let bytes = std::fs::read(mini)
            .map_err(|e| format!("读 solomni-mini 失败（{}）：{e}", mini.display()))?;
        if bytes.is_empty() {
            return Err(format!("solomni-mini 是空文件：{}", mini.display()));
        }
        channel.put_file(MINI_GUEST_PATH, &bytes)?;
    }
    let chmod_cmd = if mini.is_some() {
        format!(
            "chmod 0755 {HELPER_PATH} {MINI_GUEST_PATH} && ln -sf {MINI_GUEST_PATH} /opt/solomni/bin/solomni-mini"
        )
    } else {
        format!("chmod 0755 {HELPER_PATH}")
    };
    let chmod = channel.exec(&GuestRun {
        command: chmod_cmd,
        args_json: "{}".to_string(),
        env: Vec::new(),
        cwd: String::new(),
        timeout_secs: 30,
        output_limit: crate::units::business::vm::domain::guest::OutputLimit::Head,
        local_home: false,
    });
    if !chmod.ok {
        return Err(format!(
            "给 guest 助手或 solomni-mini 加执行位失败：{}",
            chmod.output
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：解释器白名单要沿 shebang / `env` 的下一跳把真身安装根放行——
    ///   npm 的 `#!/usr/bin/env node` 不会再次被 Landlock 误拒。
    #[test]
    fn interpreter_dirs_follow_shebang_and_env() {
        let Some(py) = crate::tests::doubles::python() else {
            eprintln!("[探针] 本机没有可用的 python，跳过 guest helper 解释器用例");
            return;
        };
        let root = crate::tests::scratch("guest-helper-interpreters");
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
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))
                    .expect("给执行位");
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
        let node_want = node_root.to_string_lossy().into_owned();
        let npm = stdout.lines().find(|l| l.starts_with("NPM=")).unwrap_or("");
        assert!(
            npm.contains(&node_want),
            "npm 的 shebang env node 要为 node 真身安装根放行：{stdout} / {stderr}"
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
    }
}

/// 目的：shell 工具在 guest 里优先 bash，没有就回退 /bin/sh；并把 SHELL 与 npm 的 script-shell 对齐到实际解释器。
#[test]
fn helper_prefers_bash_when_available() {
    assert!(HELPER_SCRIPT.contains("os.access(\"/usr/bin/bash\", os.X_OK)"));
    assert!(HELPER_SCRIPT.contains("env[\"SHELL\"] = shell"));
    assert!(HELPER_SCRIPT.contains("env[\"npm_config_script_shell\"] = shell"));
    assert!(HELPER_SCRIPT.contains("[shell, \"-c\", policy.get(\"script\", \"\")]"));
}

/// 目的：guest helper 的 PATH 来自 guest-tools manifest，不写死工具入口。
#[test]
fn helper_takes_path_from_guest_tools_manifest() {
    assert!(HELPER_SCRIPT.contains("/opt/solomni/guest-tools.json"));
    assert!(HELPER_SCRIPT.contains("tools_manifest.get(\"path\""));
    assert!(HELPER_SCRIPT.contains("env[\"PATH\"] = \":\".join(tools_path"));
}

/// 目的：独立 solomni-mini 与 host 的 HELPER_SCRIPT 都由 QGA 注入 guest，不能再从 guest-tools 层取 helper。
#[cfg(test)]
mod install_tests {
    use super::*;

    struct InstallChannel {
        files: Vec<(String, Vec<u8>)>,
        commands: Vec<String>,
    }

    impl GuestChannel for InstallChannel {
        fn exec(
            &mut self,
            run: &crate::units::business::vm::domain::guest::GuestRun,
        ) -> crate::kernel::api::types::ToolOutcome {
            self.commands.push(run.command.clone());
            crate::kernel::api::types::ToolOutcome::new(true, "ok".to_string())
        }

        fn put_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
            self.files.push((path.to_string(), bytes.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn install_uploads_host_helper_and_standalone_mini() {
        let root = crate::tests::scratch("guest-helper-install");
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
}
