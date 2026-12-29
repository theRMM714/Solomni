//! 目的：产品根的视图盘——把产品根映射成一个盘符（如 Z:），容器 cwd 走视图写法，
//!   于是容器只需要产品根这一级的读属性，不必再向产品根之外的祖先链写 ACL。
//! 管：盘符分配与回收（DefineDosDeviceW / QueryDosDeviceW）、记录文件 data/state/view-drive.json 的
//!   清扫与多实例复用、进程级 active 视图、以及给沙箱用的路径编解码（PathCodec）。
//! 不管：ACL 授权（confine/windows）、装配层在何时调用（入口层组合根与守门进程）。
//! 联动：confine/windows.rs 的 prepare_fence 用 active_shell_view(spec) 判断祖先链边界，
//!   container.rs 用它决定 CreateProcessW 的 cwd 与程序名写法；ports::PathCodec 的实现在这里。
//!   记录文件 data/state/view-drive.json 是对象：预留字母 + 在用的条目。
//!   {"reserved":"Z:","entries":[{"letter":"Z:","root":"D:\\…","users":[{"pid":123,"created":133456789012345678}]}]}。
//!   **字母先定、产物后生**：容器里生成的环境（python 虚拟环境、node_modules）会把 cwd 的盘符写进
//!   自己的文件（pyvenv.cfg、脚本头、.bin 里的相对链），这些坐标我们控制不了；字母若每次启动重挑，
//!   已生成的产物就指向一个不存在的盘。所以首次分配时把字母记成 reserved 并持久化，之后每次启动
//!   都用它——reserved 与「这次有没有映射」无关：映射仍按进程分配、退出即撤，字母留到下次。
//!   每个进程启动时分配（预留字母、登记自己的 pid 与进程创建时刻），退出时注销；启动清扫归属已死的
//!   条目、目标不存在或不匹配的条目，让残留的盘符映射不会越积越多。系统会复用 pid，所以只认
//!   「pid + 创建时刻」这一对——与围栏台账 current_owner 的归属模型同一口径。盘符映射是登录会话级的
//!   （同用户的所有进程都看得见），因此守门进程只调 attach_view_drive 读记录、校验映射，不重复登记。

use crate::kernel::contracts::fence::FencePlan;
use crate::kernel::ports::PathCodec;
use crate::units::business::viewdrive::domain::ViewLetterChange;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 目的：一个生效中的视图盘：盘符 + 它指向的真实产品根。
/// 约束：letter 形如 "Z:"（含冒号、不含反斜杠）；root 是规范化后的真实绝对路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewDrive {
    letter: String,
    root: PathBuf,
}

impl ViewDrive {
    /// 目的：盘符（"Z:" 形式）。
    ///   契约方法——装配层与诊断按需取用；bin crate 内暂时没有调用点，故放行 dead_code。
    #[allow(dead_code)]
    pub fn letter(&self) -> &str {
        &self.letter
    }

    /// 目的：这个视图的纯值（守门进程与契约面用）。
    pub fn spec(&self) -> crate::kernel::contracts::view::ViewSpec {
        crate::kernel::contracts::view::ViewSpec {
            letter: self.letter.clone(),
            root: self.root.clone(),
        }
    }

    /// 目的：视图盘指向的真实产品根。
    #[allow(dead_code, reason = "契约方法：诊断与测试按需取，生产路径不直接读它")]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 目的：真实路径转视图写法；不在产品根下（或不是绝对路径）给 None。
    /// 约束：比较逐分量、大小写不敏感（Windows 路径语义）；产品根本身译成 "Z:\\"。
    pub fn view_of(&self, host: &Path) -> Option<PathBuf> {
        if !host.is_absolute() {
            return None;
        }
        let rel = relative_under(&self.root, host)?;
        let mut text = format!("{}\\", self.letter);
        let rel_text = rel.to_string_lossy();
        if !rel_text.is_empty() {
            text.push_str(&rel_text);
        }
        Some(PathBuf::from(text))
    }

    /// 目的：视图写法转真实路径；不是本视图盘的写法（盘符不同、或不是绝对路径）给 None。
    pub fn host_of(&self, view: &Path) -> Option<PathBuf> {
        let mut comps = view.components();
        match comps.next() {
            Some(Component::Prefix(prefix)) => {
                if !prefix
                    .as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&self.letter)
                {
                    return None;
                }
            }
            _ => return None,
        }
        if !matches!(comps.next(), Some(Component::RootDir)) {
            return None;
        }
        let mut out = self.root.clone();
        for c in comps {
            match c {
                Component::Normal(n) => out.push(n),
                Component::CurDir => {}
                _ => return None,
            }
        }
        Some(out)
    }

    /// 目的：测试用构造：只造一个读写路径的视图对象，不碰盘符映射。
    #[cfg(test)]
    #[allow(dead_code, reason = "测试夹具：只在 Windows 视图盘用例里按需取")]
    pub(crate) fn for_test(letter: &str, root: &Path) -> ViewDrive {
        ViewDrive {
            letter: letter.to_string(),
            root: root.to_path_buf(),
        }
    }

    /// 目的：这个路径是不是本视图盘的写法（只看盘符，不要求路径存在）。
    pub fn is_view(&self, path: &Path) -> bool {
        match path.components().next() {
            Some(Component::Prefix(prefix)) => prefix
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&self.letter),
            _ => false,
        }
    }
}

/// 目的：当前进程可用的视图盘；没有就是 None（调用方据此回退到真实路径）。
/// 约束：当前值由内核契约 `contracts::view` 持有——视图盘的「值」是共享的，盘符分配仍是本机制的事。
pub fn active_view() -> Option<ViewDrive> {
    crate::kernel::contracts::view::active().map(|v| ViewDrive {
        letter: v.letter,
        root: v.root,
    })
}

/// 目的：这次围栏调用该不该用视图写法——只有 cwd 落在私有沙箱（shell 这类）才算。
///   模块工具的 cwd 是模块根，沿用宿主 cwd 与宿主程序名：把它也译成视图写法，程序名里带分隔符的
///   相对路径会被算成跨卷绝对路径，容器里反而调不起来；而它本就不需要视图盘（祖先链只对
///   cwd == private 的深叶路径写）。
/// 参数：spec —— 本次围栏的意图。
/// 返回：视图盘生效且 spec.cwd 就是 spec.home 时给盘；否则 None（调用方回退真实路径）。
#[allow(
    dead_code,
    reason = "视图盘单元迁出前的语义存档：围栏已改走 contracts::view，本函数留给单元自己的测试"
)]
pub(crate) fn active_shell_view(spec: &FencePlan) -> Option<ViewDrive> {
    if spec.home.as_os_str().is_empty() || spec.cwd != spec.home {
        return None;
    }
    active_view()
}

fn set_active(view: &ViewDrive) {
    crate::kernel::contracts::view::install(Some(view.spec()));
}

fn clear_active(letter: &str) {
    crate::kernel::contracts::view::clear_if_letter(letter);
}

/// 目的：按当前视图盘把宿主路径译成视图写法；没视图盘或是相对路径就给 None。
///   契约出口——围栏内一律用 active_shell_view 判断，bin crate 内暂时没有调用点。
#[allow(dead_code)]
pub fn view_of(host: &Path) -> Option<PathBuf> {
    active_view().and_then(|v| v.view_of(host))
}

/// 目的：按当前视图盘把视图写法译回真实路径；不是视图写法就给 None。
///   契约出口——工具参数里的视图写法由装配层在需要时译回；bin crate 内暂时没有调用点。
#[allow(dead_code)]
pub fn host_of(view: &Path) -> Option<PathBuf> {
    active_view().and_then(|v| v.host_of(view))
}

/// 目的：给沙箱用的路径编解码器：写视图写法、读回真实路径。
pub fn view_codec() -> Option<Arc<dyn PathCodec>> {
    active_view().map(|v| Arc::new(ViewCodec(v)) as Arc<dyn PathCodec>)
}

/// PathCodec 的视图盘实现：to_view 译成盘符写法，to_host 把视图写法译回真实路径，
/// 收到的已经是真实路径就原样通过（编解码器要能同时吃两种写法）。
#[derive(Debug)]
struct ViewCodec(ViewDrive);

impl PathCodec for ViewCodec {
    fn to_host(&self, raw: &str) -> Option<PathBuf> {
        let path = Path::new(raw);
        if self.0.is_view(path) {
            self.0.host_of(path)
        } else if path.is_absolute() {
            Some(path.to_path_buf())
        } else {
            None
        }
    }

    fn to_view(&self, host: &Path) -> String {
        self.0
            .view_of(host)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_else(|| host.to_string_lossy().into_owned())
    }
}

/// 目的：记录文件里的一条：盘符、真实根、还在用它的进程。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ViewEntry {
    letter: String,
    root: String,
    #[serde(default)]
    users: Vec<User>,
}

/// 目的：一条归属——进程 pid 与它的创建时刻（FILETIME，100ns）。
/// 约束：系统会复用 pid，pid 单独不足以证明「还是登记的那个进程」；创建时刻对不上即判死。
///   created = 0 是记录里没有归属证据（旧格式），判活按已死处理，交清扫回收。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct User {
    pid: u32,
    #[serde(default)]
    created: u64,
}

/// 目的：记录文件的整体形状：预留字母 + 在用的条目。
/// 约束：reserved 一旦写定就只由 `reserve_letter` 改（换字母意味着容器内已生成产物的坐标失效）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    reserved: Option<String>,
    #[serde(default)]
    entries: Vec<ViewEntry>,
}

/// 目的：把用户/环境给的字母规范成 "Z:" 形状；不在 C–Z 的字母直接拒绝。
/// 参数：raw —— 可以是 "z"、"Z:"、"Z:\\"、"z:\\" 等写法，前后空白忽略。
/// 返回：规范化后的字母；不认识的写法给错误说明。
fn normalize_letter(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    let mut chars = trimmed.chars();
    let first = chars.next().ok_or_else(|| "没有给盘符".to_string())?;
    let rest: String = chars.collect();
    if !first.is_ascii_alphabetic() || !(rest.is_empty() || rest == ":") {
        return Err(format!("不是盘符：{}（要一个 C–Z 的字母）", raw.trim()));
    }
    let letter = format!("{}:", first.to_ascii_uppercase());
    if !LETTERS.iter().any(|known| *known == letter) {
        return Err(format!("{} 不能作视图盘（A: / B: 是软盘传统字母）", letter));
    }
    Ok(letter)
}

/// 目的：视图盘记录目录（`data/state`）——kernel 机制一律持产品安装根，介质子路径只在 layout 拼。
fn state_dir(root: &Path) -> PathBuf {
    crate::units::pure::layout::api::state(root)
}

fn record_path(root: &Path) -> PathBuf {
    state_dir(root).join("view-drive.json")
}

fn lock_path(root: &Path) -> PathBuf {
    state_dir(root).join("view-drive.lock")
}

/// 目的：常规路径（分配 / 清扫 / 正常退出）愿意为记录锁等多久。
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// 目的：视图盘记录的跨进程写事务锁（与台账同一套路：进程内互斥 + 文件锁、60 秒有界等待）。
struct ViewGuard {
    _proc: std::sync::MutexGuard<'static, ()>,
    _file: std::fs::File,
}

static VIEW_MUTEX: Mutex<()> = Mutex::new(());

fn lock_view(root: &Path) -> Result<ViewGuard, String> {
    lock_view_within(root, LOCK_WAIT)
}

/// 目的：同上，但跨进程锁的等待上限由调用方给——退出清理只肯等很短，不能堵住进程退出。
fn lock_view_within(root: &Path, wait: std::time::Duration) -> Result<ViewGuard, String> {
    let proc = VIEW_MUTEX
        .lock()
        .map_err(|_| "视图盘记录进程内锁已被毒化".to_string())?;
    crate::kernel::api::fs::ensure_dir(&state_dir(root))
        .map_err(|e| format!("建记录目录失败：{}", e))?;
    // 跨进程那半是内核的文件锁契约；等多久是本模块自己的策略。
    let file = crate::kernel::api::lock::lock_within(&lock_path(root), wait, "视图盘记录")?;
    Ok(ViewGuard {
        _proc: proc,
        _file: file,
    })
}

fn load_record(root: &Path) -> Record {
    std::fs::read_to_string(record_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Record>(&t).ok())
        .unwrap_or_default()
}

/// 目的：把记录落盘；既没有预留字母也没有条目就删掉记录文件——空记录也算残留，不留。
/// 约束：调用方必须已持有 lock_view；文件本来就不存在时删除不算错。
fn save_record(root: &Path, record: &Record) -> Result<(), String> {
    if record.reserved.is_none() && record.entries.is_empty() {
        return crate::kernel::api::fs::remove_tree(&record_path(root))
            .map_err(|e| format!("删视图盘记录失败：{}", e));
    }
    crate::kernel::api::fs::ensure_dir(&state_dir(root))
        .map_err(|e| format!("建记录目录失败：{}", e))?;
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    crate::kernel::api::fs::write(
        None,
        &record_path(root),
        text.as_bytes(),
        crate::kernel::api::fs::Expect::Any,
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// 目的：清扫后留下的条目，以及要撤掉的盘符映射（盘符 + 记录的根，撤映射时用它做精确匹配）。
struct Sweep {
    kept: Vec<ViewEntry>,
    remove: Vec<ViewEntry>,
}

/// 目的：纯逻辑清扫——死归属摘掉、映射不在或指向别处就丢条目、目标根已不存在就撤映射、没用户的撤映射。
/// 参数：alive 判一条归属的活性；query 查盘符当前映射目标（None = 没映射）；exists 判记录的目标根还在不在。
/// 约束：映射指向别处（别的程序占了同一字母）时只丢条目、不撤别人的映射。
fn sweep_entries(
    entries: Vec<ViewEntry>,
    alive: impl Fn(&User) -> bool,
    query: impl Fn(&str) -> Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
) -> Sweep {
    let mut kept = Vec::new();
    let mut remove = Vec::new();
    for mut entry in entries {
        let mapped = query(&entry.letter);
        let same = mapped
            .as_deref()
            .is_some_and(|target| same_path(target, Path::new(&entry.root)));
        if !same {
            continue;
        }
        if !exists(Path::new(&entry.root)) {
            remove.push(entry);
            continue;
        }
        entry.users.retain(|user| alive(user));
        if entry.users.is_empty() {
            remove.push(entry);
        } else {
            kept.push(entry);
        }
    }
    Sweep { kept, remove }
}

/// 视图盘可用的盘符顺序：从 Z: 往 C:（跳过 A:/B: 软盘传统字母）。
const LETTERS: [&str; 24] = [
    "Z:", "Y:", "X:", "W:", "V:", "U:", "T:", "S:", "R:", "Q:", "P:", "O:", "N:", "M:", "L:", "K:",
    "J:", "I:", "H:", "G:", "F:", "E:", "D:", "C:",
];

/// 目的：清扫时兜底撤掉**记录里没有**的孤儿映射——崩溃 / 强杀绕过 release，映射还在、记录已空。
/// 参数：root = 本产品根（home 的父级）；kept = 清扫后仍在用的条目；query = 查盘符当前的映射目标。
/// 返回：要撤的（盘符, 映射目标）。
/// 约束：只撤目标**正好是本产品根**的字母（映射只指向根，不指向根内子目录）；别的程序占的字母、
///   别的产品实例的根一律不碰，产品根本身是盘根时也不会误撤别人的映射；记录里还有活持有者的字母也不碰。
fn orphan_mappings(
    root: &Path,
    kept: &[ViewEntry],
    query: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for letter in LETTERS {
        if kept.iter().any(|e| e.letter.eq_ignore_ascii_case(letter)) {
            continue;
        }
        let Some(target) = query(letter) else {
            continue;
        };
        if same_path(&target, root) {
            out.push((letter.to_string(), target));
        }
    }
    out
}

/// 目的：从 Z: 往 C: 找一个没人用的盘符（跳过 A:/B: 软盘传统字母）。
fn free_letter(occupied: impl Fn(&str) -> bool) -> Option<String> {
    LETTERS
        .into_iter()
        .find(|letter| !occupied(letter))
        .map(str::to_string)
}

/// 目的：规范化产品根：必须是绝对路径且存在，去掉 Windows 扩展前缀（\\\\?\\），统一成分量比较。
fn normalize_root(root: &Path) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(root)
        .map_err(|e| format!("产品根不可用（{}）：{}", root.display(), e))?;
    let text = canonical.to_string_lossy();
    let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let path = PathBuf::from(stripped);
    if !path.is_absolute() {
        return Err(format!("产品根不是绝对路径：{}", path.display()));
    }
    Ok(path)
}

/// 目的：逐分量比较两个绝对路径（Windows 大小写不敏感）。
fn same_path(a: &Path, b: &Path) -> bool {
    let ac: Vec<Component> = a.components().collect();
    let bc: Vec<Component> = b.components().collect();
    ac.len() == bc.len()
        && ac.iter().zip(bc.iter()).all(|(x, y)| {
            x.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&y.as_os_str().to_string_lossy())
        })
}

/// 目的：path 在 root 之下时的相对部分（逐分量、大小写不敏感）；不在其下给 None。
fn relative_under(root: &Path, path: &Path) -> Option<PathBuf> {
    let rc: Vec<Component> = root.components().collect();
    let pc: Vec<Component> = path.components().collect();
    if rc.is_empty() || pc.len() < rc.len() {
        return None;
    }
    for (r, p) in rc.iter().zip(pc.iter()) {
        if !r
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&p.as_os_str().to_string_lossy())
        {
            return None;
        }
    }
    let mut out = PathBuf::new();
    for c in &pc[rc.len()..] {
        out.push(c.as_os_str());
    }
    Some(out)
}

mod imp {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::{
        DDD_EXACT_MATCH_ON_REMOVE, DDD_REMOVE_DEFINITION, DefineDosDeviceW, QueryDosDeviceW,
    };

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// 目的：盘符当前的映射目标（真实路径）；没有映射或查不到给 None。
    /// 约束：测试也要用（判断"这台机器有没有把这个字母占掉"），故在模块内可见。
    pub(super) fn query_letter(letter: &str) -> Option<PathBuf> {
        let name = wide(letter);
        let mut buf = [0u16; 1024];
        // SAFETY: name 是 NUL 结尾的宽字符盘符串、活过调用；buf 是栈上 [u16; 1024]，as_mut_ptr
        // 按 u16 对齐、可写 1024 个字符且独占借用，传入容量与缓冲一致；返回长度在使用前已按 buf.len() 截断。
        let len = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        if len == 0 {
            return None;
        }
        // 值是 MULTI_SZ：多个目标串以 NUL 分隔、最后再加一个 NUL；返回长度可能把结尾 NUL 算进来，
        // 所以按第一个 NUL 截断，别把 NUL 带进路径（带进去就永远比不中产品根）。
        let stored = &buf[..(len as usize).min(buf.len())];
        let end = stored.iter().position(|c| *c == 0).unwrap_or(stored.len());
        let raw = String::from_utf16_lossy(&stored[..end]);
        let stripped = raw.strip_prefix(r"\??\").unwrap_or(&raw);
        let text = stripped
            .strip_prefix(r"UNC\")
            .map(|rest| format!(r"\\{}", rest))
            .unwrap_or_else(|| stripped.to_string());
        if text.is_empty() {
            None
        } else {
            Some(PathBuf::from(text))
        }
    }

    /// 目的：真实产品根转 DefineDosDeviceW 的设备目标写法（\??\D:\…；UNC 加 UNC\ 前缀）。
    fn device_target(root: &Path) -> String {
        let text = root.to_string_lossy().replace('/', r"\");
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return format!(r"\??\{}", rest);
        }
        if let Some(rest) = text.strip_prefix(r"\\") {
            return format!(r"\??\UNC\{}", rest);
        }
        format!(r"\??\{}", text)
    }

    /// 目的：建映射（不校验是否被占用；调用方先查空）。
    fn define_mapping(letter: &str, root: &Path) -> Result<(), String> {
        let name = wide(letter);
        let target_text = device_target(root);
        let target = wide(&target_text);
        // SAFETY: name 与 target 都是 wide 构造的 NUL 结尾宽串、活过整个调用；DefineDosDeviceW
        // 只在调用期间读这两个串，无输出缓冲；flags=0 即建映射。
        if unsafe { DefineDosDeviceW(0, name.as_ptr(), target.as_ptr()) } == 0 {
            let err = std::io::Error::last_os_error();
            return Err(format!(
                "盘符 {} 映射到 {} 失败：{}",
                letter,
                root.display(),
                err
            ));
        }
        Ok(())
    }

    /// 目的：撤映射；精确匹配目标，避免误撤别的程序刚建在同一字母上的映射。
    /// 约束：映射已经不在（竞态）按成功处理。
    fn remove_mapping(letter: &str, root: &Path) -> Result<(), String> {
        let name = wide(letter);
        let target_text = device_target(root);
        let target = wide(&target_text);
        let flags = DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE;
        // SAFETY: 同上：name/target 为活过调用的 NUL 结尾宽串，API 只读这两个串；撤映射标志
        // 只影响语义，无输出缓冲。
        if unsafe { DefineDosDeviceW(flags, name.as_ptr(), target.as_ptr()) } == 0 {
            // SAFETY: GetLastError 无参数、只读本线程的最后错误码；紧跟失败的 DefineDosDeviceW，
            // 中间没有其它 Win32 调用改写错误码。
            let code = unsafe { GetLastError() };
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            return Err(format!(
                "撤盘符 {}（{}）失败：错误码 {}",
                letter,
                root.display(),
                code
            ));
        }
        Ok(())
    }

    /// 目的：一条归属还算不算活着——创建时刻对得上才算，pid 复用了也对不上。
    /// 约束：记录里没有归属证据（created = 0）判死，交清扫回收——留着的代价是死实例永久占住盘符
    ///   （下一次清扫照样认不出它是谁）。读不到创建时刻分两种：进程已不在（判死），
    ///   或拒绝访问 / 取不到时间（判不了）——后者按 `procs::presence` 的三态保守留下，
    ///   宁可漏回收也不误撤正在用的盘符；等它下次能被打开时再判。
    pub(super) fn user_alive(user: &User) -> bool {
        if user.pid == 0 || user.created == 0 {
            return false;
        }
        match crate::kernel::api::procs::created(user.pid) {
            Some(created) => created == user.created,
            None => !matches!(
                crate::kernel::api::procs::presence(user.pid),
                crate::kernel::api::procs::Presence::Dead
            ),
        }
    }

    /// 目的：本进程的归属（pid + 创建时刻）——登记前必须拿到，证不出归属就不登记。
    /// 约束：读不到自己的创建时刻说明查询链路坏了；此时登记只会写一条清扫时判不出的记录，直接报错。
    pub(super) fn self_owner() -> Result<User, String> {
        let pid = std::process::id();
        match crate::kernel::api::procs::created(pid) {
            Some(created) if created != 0 => Ok(User { pid, created }),
            _ => Err("读不到本进程创建时刻，无法登记视图盘归属（映射不做无主登记）".to_string()),
        }
    }

    /// 目的：清扫记录并尽力撤掉孤儿映射，返回留下的条目与被撤掉的盘符。
    /// 约束：调用方必须已持有 lock_view；撤不掉的条目以空 users 保留，留给下次清扫。
    fn sweep_locked(root: &Path) -> (Record, Vec<String>) {
        let mut record = load_record(root);
        let sweep = sweep_entries(
            std::mem::take(&mut record.entries),
            user_alive,
            query_letter,
            |path| path.is_dir(),
        );
        let mut kept = sweep.kept;
        let mut removed = Vec::new();
        for entry in sweep.remove {
            match remove_mapping(&entry.letter, Path::new(&entry.root)) {
                Ok(()) => removed.push(entry.letter),
                Err(e) => {
                    // 撤不掉就留下空归属条目，让下次启动清扫再试——不能凭空丢掉"这里有个映射"的事实。
                    eprintln!("[视图盘] {}", e);
                    kept.push(ViewEntry {
                        letter: entry.letter,
                        root: entry.root,
                        users: Vec::new(),
                    });
                }
            }
        }
        // 兜底：记录里没有的孤儿映射（崩溃 / 强杀绕过 release，映射还在、记录已空）。
        // 只撤目标正好是本产品根的字母——别的程序占的字母、别的实例的根、根内子目录一律不碰。
        for (letter, target) in orphan_mappings(root, &kept, query_letter) {
            match remove_mapping(&letter, &target) {
                Ok(()) => removed.push(letter),
                Err(e) => eprintln!("[视图盘] {}", e),
            }
        }
        record.entries = kept;
        (record, removed)
    }

    /// 目的：只清扫记录、不分配盘符：摘死归属与目标不存在的条目、撤孤儿映射、落盘。
    /// 返回：撤掉的盘符个数（--fence-clean 据此报结论）。
    pub(super) fn sweep(root: &Path) -> usize {
        let Ok(_lock) = lock_view(root) else {
            return 0;
        };
        let (record, removed) = sweep_locked(root);
        if let Err(e) = save_record(root, &record) {
            eprintln!("[视图盘] 记录落盘失败：{}", e);
        }
        for letter in &removed {
            clear_active(letter);
        }
        removed.len()
    }

    /// 目的：分配/复用视图盘：清扫记录、按**预留字母**建映射（首次运行先把字母定下来并落盘）；
    ///   成功设进程级 active。
    /// 约束：预留字母被别的程序占用时报错、**不换字母**——换字母会让容器内已生成产物的坐标失效，
    ///   该由用户确认（`reserve_letter`）。映射仍是每进程一份、退出即撤；字母跨启动不变。
    pub(super) fn ensure(root: &Path) -> Result<ViewDrive, String> {
        let root = normalize_root(root)?;
        let _lock = lock_view(&root)?;
        let (mut record, _removed) = sweep_locked(&root);
        let me = self_owner()?;
        let letter = match record.reserved.clone() {
            Some(letter) => letter,
            None => {
                let Some(letter) = free_letter(|candidate| query_letter(candidate).is_some())
                else {
                    return Err("没有空闲盘符可作视图盘（请先释放被占用的盘符映射）".to_string());
                };
                record.reserved = Some(letter.clone());
                letter
            }
        };
        // 同字母同根：上次运行留下的条目（或另一个还在跑的实例），复用并登记本进程。
        if let Some(entry) = record.entries.iter_mut().find(|e| {
            e.letter.eq_ignore_ascii_case(&letter) && same_path(Path::new(&e.root), &root)
        }) {
            if !entry.users.contains(&me) {
                entry.users.push(me.clone());
            }
            save_record(&root, &record)?;
            let view = ViewDrive { letter, root };
            set_active(&view);
            return Ok(view);
        }
        // 预留字母还被别的东西占着：如实报冲突，不私自换字母。
        if let Some(target) = query_letter(&letter)
            && !same_path(&target, &root)
        {
            return Err(format!(
                "盘符 {} 已被占用（当前映射到 {}），视图盘不能用它；换字母要先确认",
                letter,
                target.display()
            ));
        }
        if query_letter(&letter).is_none() {
            define_mapping(&letter, &root)?;
        }
        if !query_letter(&letter).is_some_and(|target| same_path(&target, &root)) {
            let mapped = query_letter(&letter);
            let _ = remove_mapping(&letter, &root);
            return Err(format!(
                "盘符 {} 建好后校验不上（映射目标 {:?} 与产品根 {} 不一致）",
                letter,
                mapped.map(|p| p.display().to_string()),
                root.display()
            ));
        }
        // 同根的残条目：上一套字母留下的（换字母前没清干净），撤掉它的映射，别留两个字母指向同一个根。
        for stale in record.entries.iter().filter(|e| {
            !e.letter.eq_ignore_ascii_case(&letter) && same_path(Path::new(&e.root), &root)
        }) {
            let _ = remove_mapping(&stale.letter, Path::new(&stale.root));
        }
        record
            .entries
            .retain(|e| !same_path(Path::new(&e.root), &root));
        record.entries.push(ViewEntry {
            letter: letter.clone(),
            root: root.to_string_lossy().into_owned(),
            users: vec![me],
        });
        if let Err(e) = save_record(&root, &record) {
            let _ = remove_mapping(&letter, &root);
            return Err(e);
        }
        let view = ViewDrive { letter, root };
        set_active(&view);
        Ok(view)
    }

    /// 目的：定或换预留字母——`want` 给出就用它，没给就沿用现有的（还没有就挑一个空闲字母）。
    /// 参数：root = 产品根；want = 用户指定的字母（"S"、"S:" 都认）。
    /// 返回：定下的字母、换字母时的旧字母与被标成待重建的环境目录。
    /// 约束：目标字母必须空闲（映射到本根算空：那是上次崩掉的孤儿）；换字母会撤掉旧字母的映射与
    ///   条目，并把工作区里（agent 私沙与产品内共享区）容器生成的环境改名（坐标记的是旧字母，必须重建才算干净）。
    pub(super) fn reserve(root: &Path, want: Option<&str>) -> Result<ViewLetterChange, String> {
        let root = normalize_root(root)?;
        let _lock = lock_view(&root)?;
        let (mut record, _removed) = sweep_locked(&root);
        let previous = record.reserved.clone();
        let letter = match want.map(normalize_letter).transpose()?.or(previous.clone()) {
            Some(letter) => letter,
            None => {
                let Some(letter) = free_letter(|candidate| query_letter(candidate).is_some())
                else {
                    return Err("没有空闲盘符可作视图盘（请先释放被占用的盘符映射）".to_string());
                };
                record.reserved = Some(letter.clone());
                save_record(&root, &record)?;
                return Ok(ViewLetterChange {
                    letter,
                    replaced_from: None,
                    retired: Vec::new(),
                });
            }
        };
        if let Some(target) = query_letter(&letter)
            && !same_path(&target, &root)
        {
            return Err(format!(
                "盘符 {} 已被占用（当前映射到 {}）",
                letter,
                target.display()
            ));
        }
        if previous
            .as_deref()
            .is_some_and(|old| old.eq_ignore_ascii_case(&letter))
        {
            return Ok(ViewLetterChange {
                letter,
                replaced_from: None,
                retired: Vec::new(),
            });
        }
        let replaced_from = previous.filter(|old| !old.eq_ignore_ascii_case(&letter));
        if let Some(old) = &replaced_from {
            for entry in record
                .entries
                .iter()
                .filter(|e| e.letter.eq_ignore_ascii_case(old))
            {
                match remove_mapping(&entry.letter, Path::new(&entry.root)) {
                    Ok(()) => {}
                    Err(e) => eprintln!("[视图盘] {}", e),
                }
            }
            record
                .entries
                .retain(|e| !e.letter.eq_ignore_ascii_case(old));
        }
        record.reserved = Some(letter.clone());
        save_record(&root, &record)?;
        let retired = match &replaced_from {
            Some(old) => retire_generated_envs(&root, old),
            None => Vec::new(),
        };
        Ok(ViewLetterChange {
            letter,
            replaced_from,
            retired,
        })
    }

    /// 目的：守门进程只挂现成视图盘：读记录、要求映射仍指向记录的产品根，不登记 pid。
    /// 约束：优先选产品安装根本身的条目；找不到就退而取第一条映射有效的条目。
    pub(super) fn attach(root: &Path) -> Option<ViewDrive> {
        let entries = load_record(root).entries;
        let preferred = root.is_dir().then(|| root.to_path_buf());
        let mut fallback: Option<ViewDrive> = None;
        for entry in entries {
            let Some(mapped) = query_letter(&entry.letter) else {
                continue;
            };
            let root = PathBuf::from(&entry.root);
            if !same_path(&mapped, &root) || !root.is_dir() {
                continue;
            }
            let view = ViewDrive {
                letter: entry.letter,
                root,
            };
            if let Some(pref) = &preferred
                && same_path(pref, view.root())
            {
                set_active(&view);
                return Some(view);
            }
            if fallback.is_none() {
                fallback = Some(view);
            }
        }
        if let Some(view) = &fallback {
            set_active(view);
        }
        fallback
    }

    /// 目的：注销本进程并回收没人用的映射（撤不掉就留下空归属条目给下次启动清扫）。
    pub(super) fn release(root: &Path) {
        release_within(root, LOCK_WAIT)
    }

    /// 目的：同上，但锁等待有上限：控制台事件线程上退出时不能久等。
    pub(super) fn release_within(root: &Path, wait: std::time::Duration) {
        let Ok(_lock) = lock_view_within(root, wait) else {
            return;
        };
        let mut record = load_record(root);
        let pid = std::process::id();
        let mut changed = false;
        let mut removed_letters: Vec<String> = Vec::new();
        for entry in &mut record.entries {
            // 按 pid 摘本进程的条目：同 pid 的旧归属（上一世创建时刻不同）本来就是死的，一起摘掉不吃亏。
            let Some(pos) = entry.users.iter().position(|user| user.pid == pid) else {
                continue;
            };
            entry.users.remove(pos);
            changed = true;
            if !entry.users.is_empty() {
                continue;
            }
            let mapping = query_letter(&entry.letter);
            let same = mapping
                .as_deref()
                .is_some_and(|target| same_path(target, Path::new(&entry.root)));
            if same && let Err(e) = remove_mapping(&entry.letter, Path::new(&entry.root)) {
                eprintln!("[视图盘] {}", e);
                continue;
            }
            removed_letters.push(entry.letter.clone());
        }
        record.entries.retain(|e| {
            !removed_letters
                .iter()
                .any(|letter| letter.eq_ignore_ascii_case(&e.letter))
        });
        if changed && let Err(e) = save_record(root, &record) {
            eprintln!("[视图盘] 记录落盘失败：{}", e);
        }
        for letter in removed_letters {
            clear_active(&letter);
        }
    }
}

/// 目的：只清扫视图盘记录、不分配盘符：摘死归属与目标不存在的条目、撤孤儿映射、落盘。
/// 返回：撤掉的盘符个数（--fence-clean 据此报结论）。
/// 约束：不登记本进程、不改 active。
pub fn sweep_view_drive(root: &Path) -> usize {
    imp::sweep(root)
}

/// 目的：分配（或复用）产品根的视图盘并设为进程级 active。
pub fn ensure_view_drive(root: &Path) -> Result<ViewDrive, String> {
    imp::ensure(root)
}

/// 目的：守门进程挂现成视图盘（读记录 + 校验映射），不分配、不登记 pid。
#[allow(
    dead_code,
    reason = "契约方法：守门进程改由 FenceJob 携带视图值，浅层入口留给单元与探针"
)]
pub fn attach_view_drive(root: &Path) -> Option<ViewDrive> {
    imp::attach(root)
}

/// 目的：注销本进程的登记；该盘没有别的存活进程时撤映射并清条目。
pub fn release_view_drive(root: &Path) {
    imp::release(root)
}

/// 目的：同上，但跨进程记录锁最多等 wait：给进程退出清理用，不能堵在锁上不退出。
pub fn release_view_drive_within(root: &Path, wait: std::time::Duration) {
    imp::release_within(root, wait)
}

/// 目的：定或换预留字母（`want` 给出就用它，没给就沿用现有的）。
/// 返回：定下的字母、换字母时的旧字母与被标成待重建的环境目录。
/// 约束：目标字母被别人占着就报错，不静默换字母。
pub fn reserve_view_letter(root: &Path, want: Option<&str>) -> Result<ViewLetterChange, String> {
    imp::reserve(root, want)
}

/// 容器内生成的环境目录名：它们把 cwd 的盘符写进了自己的文件（虚拟环境的 pyvenv.cfg、脚本头、
/// node 的 .bin 相对链），换字母后这些坐标全部失效，必须重建。
const GENERATED_ENVS: [&str; 3] = [".venv", "venv", "node_modules"];

/// 版本库目录名：产品元数据（历史按内容哈希寻址），不是容器生成的环境，退役扫描跳过。
/// 与 workspace 单元 topology::STORE 同名；kernel 不反向依赖业务单元，这里钉住名字。
const VERSION_STORE: &str = ".work";

/// 目的：换字母后，把工作区里（agent 私沙与产品内共享区）容器生成的环境改名成 `<原名>.stale-<旧字母>`——下次在沙箱里生成时重建。
/// 为什么改名而不是删除：容器里生成的目录从外面看不出归属，删了无法挽回；改名既保留内容，又让工具
///   必须按新字母重新生成。
/// 返回：被改名的路径（相对工作区根），调用方据此给人读回执。
/// 约束：只认 `GENERATED_ENVS` 这几个约定名；只扫工作区根下 `ENV_SCAN_DEPTH` 层；版本库 `VERSION_STORE`
///   与符号链接 / 目录联接一概不碰（目标可能在工作区根之外，改名会动到别人的东西）；单个目录失败只记一行，不影响启动。
fn retire_generated_envs(root: &Path, old: &str) -> Vec<String> {
    /// 覆盖 `workspaces/<工作区>/trees/<树>/<agent>/<项目>/.venv` 这类深度，多留一层余量。
    const ENV_SCAN_DEPTH: usize = 7;
    let workspaces = crate::units::pure::layout::api::workspaces(root);
    let tag = old.trim_end_matches(':').to_ascii_lowercase();
    let mut out = Vec::new();
    let mut stack = vec![(workspaces.clone(), 1usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case(VERSION_STORE) {
                continue;
            }
            if GENERATED_ENVS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(&name))
            {
                let target = stale_name(&dir, &name, &tag);
                match crate::kernel::api::fs::move_file(&entry.path(), &target) {
                    Ok(()) => out.push(
                        target
                            .strip_prefix(&workspaces)
                            .unwrap_or(&target)
                            .display()
                            .to_string(),
                    ),
                    Err(e) => eprintln!(
                        "[视图盘] 环境目录 {} 改名失败：{}",
                        entry.path().display(),
                        e
                    ),
                }
                continue;
            }
            if depth < ENV_SCAN_DEPTH {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    out.sort();
    out
}

/// 目的：改名目标——`<原名>.stale-<旧字母>`，同名已存在就加序号，不覆盖任何东西。
fn stale_name(dir: &Path, name: &str, tag: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{}.stale-{}", name, tag));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{}.stale-{}-{}", name, tag, n));
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests;
