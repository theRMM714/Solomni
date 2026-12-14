//! 目的：长驻子进程的施工面与账——起、记账、回收；谁在跑、属于谁、什么时候起的，核心没了也不留孤儿。
//! 管：起进程的唯一施工面（`spawn::Spawn` → `daemon::Daemon`：进程组、父死子亡、长命线程、stderr 抽干）、
//!   登记表（`data/state/processes.json`）、父死子亡的接线与结论（Linux 内核信号 / macOS 守门进程 / Windows 作业对象）、
//!   进程身份（Unix 命令行标记 / Windows 创建时间）、存活探测与终止、启动时对账。
//! 不管：命令行怎么拼、就绪判据、优雅停机语义与重启策略（在单元）、业务语义（purpose / owner 只是标签，不参与决策）。
//! 联动：单元经 `api::process::spawn` 起长驻进程并拿回 `Daemon`；组合根启动时对一次账，`--doctor` 与 `/api/processes` 把它读出来；
//!   macOS 的父死子亡由本文件的守门模式实现，入口层只做 argv 分发（`main.rs` / `guard::proc_watch`）。

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as platform;

pub mod daemon;
pub mod pty;
pub mod spawn;

/// 目的：对账时对一条登记的身份结论——是我们就收，认不出就只报，其余销账。
struct Ownership {
    ours: bool,
    keep_alive: bool,
}

/// 目的：macOS 的长驻子进程守门模式（内部协议）：`--proc-watchdog <核心 pid> <子进程 pid>`。
/// 约束：只在 macOS 上真起作用（Linux 由内核的 PDEATHSIG 兜、Windows 由作业对象兜）；用户不接触。
pub const WATCHDOG_FLAG: &str = "--proc-watchdog";

/// 目的：一条登记——一个我们亲手起的长驻子进程。
/// 约束：身份按平台用**能证明的判据**——Unix 是命令行里的 `marker`，Windows 是进程创建时间 `created`；
///   两者都用来确认"这个 pid 还是我们那一个"，避免误杀别人的进程。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub pid: u32,
    /// 目的：起的时间（unix 秒）——只作呈现与"新旧"判断，不参与身份确认。
    pub since: u64,
    /// 目的：用途标签（guest / share:virtiofs / share:smb / resident）。
    pub purpose: String,
    /// 目的：归属（租约 = 会话名；共享则记落点；常驻服务记 `resident/<模块>/<服务>`）。
    pub owner: String,
    /// 目的：命令行里应出现的标记。
    pub marker: String,
    /// 目的：身份（Windows：进程创建时间，FILETIME）；Unix 为 None（身份靠 `marker`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    /// 目的：父死子亡这一层没挂上的原因（None = 挂上了，或本平台由内核信号 / 守门进程兜）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard_note: Option<String>,
}

/// 目的：启动对账的结果——死条目删掉几条、收掉几个孤儿、还有哪些"账上有且活着"的（如实报，不假装）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub dropped: usize,
    pub killed: usize,
    pub alive: Vec<Entry>,
}

impl Report {
    /// 目的：对账有没有动过什么（组合根据此决定要不要打印一行）。
    pub fn touched(&self) -> bool {
        self.dropped > 0 || self.killed > 0 || !self.alive.is_empty()
    }
}

/// 目的：长驻子进程的账——落 `data/state/processes.json`，进程内一份内存表（跨线程共享）。
pub struct ProcessBook {
    path: PathBuf,
    entries: Mutex<Vec<Entry>>,
}

impl ProcessBook {
    /// 目的：打开账本（读不懂就当空账：账坏了不该挡住启动，但会如实少一份记录）。
    /// 参数：`dir` 台账目录（调用方算好，通常是盘面单元的 state）；账本就是它下面的 `processes.json`。
    pub fn open(dir: &Path) -> Arc<ProcessBook> {
        let path = dir.join("processes.json");
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<Entry>>(&t).ok())
            .unwrap_or_default();
        let book = ProcessBook {
            path,
            entries: Mutex::new(entries),
        };
        // 账本只在该目录存在时才有意义；首次启动时补建它。
        if let Some(dir) = book.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Arc::new(book)
    }

    /// 目的：记一条（同一 pid 只留最新一条）。
    pub fn record(&self, entry: Entry) {
        let mut book = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        book.retain(|e| e.pid != entry.pid);
        book.push(entry);
        self.save(&book);
    }

    /// 目的：注销一个 pid（进程收掉了；幂等）。
    pub fn forget(&self, pid: u32) {
        let mut book = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let before = book.len();
        book.retain(|e| e.pid != pid);
        if book.len() != before {
            self.save(&book);
        }
    }

    /// 目的：当前账上有什么（按起始时间升序：先起的先列）。
    pub fn list(&self) -> Vec<Entry> {
        let mut out = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        out.sort_by_key(|e| (e.since, e.pid));
        out
    }

    /// 目的：账上有没有某一用途下仍在活的进程（用途只是标签，语义归调用方）。
    /// 约束：只看"账上记着且 pid 还活着"，不证明进程身份——认身份的程度是 `reconcile` 的事。
    pub fn has_live(&self, purpose: &str) -> bool {
        self.list()
            .iter()
            .any(|e| e.purpose == purpose && alive(e.pid))
    }

    /// 目的：启动时对账——已经不在的删掉；还在的确认身份后收掉，认不出来就如实报出来。
    /// 约束：误杀别人的进程是硬伤，所以先证明"这个 pid 还是我们那一个"：Unix 看命令行里的标记，
    ///   Windows 看进程创建时间；两者都证明不了（账上没记身份）就只报不动手。
    pub fn reconcile(&self) -> Report {
        let list = self.list();
        let mut report = Report::default();
        for entry in list {
            if !alive(entry.pid) {
                report.dropped += 1;
                self.forget(entry.pid);
                continue;
            }
            let ownership = platform::ownership(&entry);
            if ownership.ours {
                if terminate(entry.pid).is_ok() {
                    report.killed += 1;
                    self.forget(entry.pid);
                } else {
                    report.alive.push(entry);
                }
            } else if ownership.keep_alive {
                // 认不出（账上没有身份）：只报不动手——宁可不收，也不误杀别人的进程。
                report.alive.push(entry);
            } else {
                // 身份对不上或对账前一瞬退掉了：账上的条目作废。
                report.dropped += 1;
                self.forget(entry.pid);
            }
        }
        report
    }

    /// 目的：落盘（临时文件 + 改名：半个文件比没有更糟）。
    fn save(&self, book: &[Entry]) {
        let text = match serde_json::to_string_pretty(book) {
            Ok(t) => t,
            Err(_) => return,
        };
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

/// 目的：给要起的子进程上"父死子亡"的保险（在 `spawn_raw` 之前调；调用方走 `spawn.rs`）。
/// 约束：所有 Unix 都开独立进程组（收整棵树时不用牵连自己）；父死子亡只有 Linux 由内核给
///   （`PR_SET_PDEATHSIG`——macOS 的 libc 没有它），macOS 由 spawn 之后起的守门进程负责（见 `watch`）；
///   Windows 在 spawn 之后经作业对象绑（见 `bind`）。
pub(crate) fn guard(cmd: &mut Command) {
    platform::guard(cmd);
}

/// 目的：在专门的长命线程上 spawn（`spawn.rs` 的施工面底下就是这一层）。
/// 约束：PR_SET_PDEATHSIG 绑的是**发起 spawn 的那个线程**，不是进程；在每请求一线程（Web）或短命
///   工作线程上起长驻子进程，线程一退就会把它们一并 SIGKILL。挪到长命线程上，父死子亡
///   仍按进程成立（核心真死了它才死），也不会误杀活着的会话。Windows 走作业对象、macOS 走守门进程
///   （都与发起线程无关；Windows 直接 spawn，Unix 共用这一条路径，经长命线程没有副作用）。
pub(crate) fn spawn_raw(cmd: Command) -> std::io::Result<Child> {
    platform::spawn(cmd)
}

/// 目的：一把起进程之后要记下的事实：身份（Windows 创建时间）与父死子亡兜底的结论。
pub(crate) struct Launched {
    pub created: Option<u64>,
    pub guard_note: Option<String>,
}

/// 目的：给刚起的子进程挂上"父死子亡"这一层（Windows 作业对象 / macOS 守门进程；Linux 由 `guard` 里的内核信号兜）。
/// 约束：挂不上只如实报一条、**不阻断启动**——这层兜底缺失时核心被强杀会留下这个进程，
///   所以把原因交给调用方记进账：`--doctor` 与界面据此把该条标成"会留孤儿"。
pub(crate) fn attach(child: &Child, purpose: &str) -> Launched {
    let guard_note = match bind(child).and_then(|()| watch(child)) {
        Ok(()) => None,
        Err(e) => {
            eprintln!(
                "[进程] {} 的父死子亡没挂上：{}（核心被强杀时这个进程会留下）",
                purpose, e
            );
            Some(e)
        }
    };
    Launched {
        created: created(child.id()),
        guard_note,
    }
}

/// 目的：把刚起的子进程绑到本进程的作业对象上（Windows：核心一死，它们跟着死，不留孤儿）。
/// 约束：作业对象只建一次（KILL_ON_JOB_CLOSE）；绑失败只返回错误，由 `attach` 如实报出来、不阻断启动。
pub fn bind(child: &Child) -> Result<(), String> {
    platform::bind(child)
}

/// 目的：进程身份（Windows：创建时间 FILETIME）——对账时用它区分"还是我们那一个"与"pid 被复用"。
/// 约束：Unix 没有同样便宜可信的读法，身份改由命令行标记证明，这里如实返回 None。
pub fn created(pid: u32) -> Option<u64> {
    platform::created(pid)
}

/// 目的：macOS 的父死子亡——另起一个本程序的守门进程（`--proc-watchdog`）盯住核心，核心一死就收掉子进程组。
/// 约束：Linux 由内核的 `PR_SET_PDEATHSIG` 兜、Windows 由作业对象兜，这里只对 macOS 生效；
///   守门进程自己**不**挂 PDEATHSIG（它要活过发起 spawn 的线程），进独立进程组（终端信号不会先把它带走），
///   不继承环境（密钥与凭据不跟着它走）。起不来如实返回原因（由 `attach` 记一条），不阻断启动。
pub fn watch(child: &Child) -> Result<(), String> {
    platform::watch(child)
}

/// 目的：守门进程本体——盯住核心与子进程，谁先没了决定要不要收掉子进程组。
/// 返回：0 = 该收的收了（或本来就没得收）；2 = 盯不住（如实报错，不假装守住了）。
/// 约束：kqueue 的 `EVFILT_PROC` / `NOTE_EXIT` 在进程**退出**时就报（不要求父进程先收尸），
///   所以核心被强杀也能立刻收；同时盯子进程是为了在它正常收场时不误杀一个可能被复用的进程组。
pub fn watchdog_serve(parent: u32, child: u32) -> i32 {
    platform::watchdog_serve(parent, child)
}

/// 目的：一个 pid 的存在性结论——「判不了」与「已不在」分开，让各调用方自己定保守方向。
/// 约束：`Unknown` 只覆盖**权限不足**（句柄打不开、拒绝访问）；进程已退出与 pid 空号都算 `Dead`。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Presence {
    /// 目的：进程还在。
    Live,
    /// 目的：进程已不在（含已退出、pid 空号）。
    Dead,
    /// 目的：判不了（打不开句柄）——调用方决定往哪边保守。
    Unknown,
}

/// 目的：探一个 pid 现在还在不在，三态如实回。
/// 约束：0 号 pid 是空号，直接判死，不问平台。
pub fn presence(pid: u32) -> Presence {
    if pid == 0 {
        return Presence::Dead;
    }
    platform::presence(pid)
}

/// 目的：这个 pid 还活着吗（探不到就当没了：账上留一条死记录比误判活着更糟）。
/// 约束：判不了的按不在处理——本机制只关心「能不能确认它还活着」；要按「判不了就留下」的
///   方向保守，用 `presence` 自己解释三态。
pub fn alive(pid: u32) -> bool {
    presence(pid) == Presence::Live
}

/// 目的：收掉一个进程（先礼后兵：Unix 先 TERM 再 KILL；Windows 连整棵树）。
/// 约束：Unix 先按**进程组**发信号（我们起的长驻子进程都是组长：`guard` 里 `process_group(0)`，
///   组员含守门进程拉起的服务）；不是组长（测试里直接 spawn 的）就退回单 pid。
pub fn terminate(pid: u32) -> Result<(), String> {
    platform::terminate(pid)
}

/// 目的：当前时间（unix 秒），给登记表用。
pub fn now_ts() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 目的：当前时间（unix 秒，有符号）——时间戳要写进转录、参与比较或序列化时用它。
/// 返回：unix 秒；时钟早于纪元时回 0。
pub fn unix_seconds() -> i64 {
    now_ts() as i64
}

#[cfg(test)]
mod tests;
