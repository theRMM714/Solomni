//! 目的：进程级「路径视图」的契约与当前生效值——把产品根映射成盘符后，容器 cwd 与程序名用它换算。
//! 管：`ViewSpec`（盘符 + 真实根）的纯换算（view_of / host_of / is_view）、当前生效值（install / active / clear_if_letter）
//!   与「这次调用该不该用视图写法」（active_for_shell）。
//! 不管：盘符怎么分配、记录怎么落盘、字母怎么预留（在用户态的 viewdrive 单元）；ACL 与进程怎么起（在围栏机制）。
//! 联动：viewdrive 单元在分配 / 释放时调用 install；围栏与容器启动只经本契约取当前视图，不依赖视图盘的实现。

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// 目的：一次生效中的路径视图：盘符（形如 `Z:`）+ 它指向的真实根。
/// 约束：纯值、可序列化——守门进程靠它拿到外层进程的视图，不重读记录、也不自己分配。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ViewSpec {
    /// 目的：盘符写法（含冒号，不含反斜杠），例如 `"Z:"`。
    pub letter: String,
    /// 目的：映射指向的真实绝对路径。
    pub root: PathBuf,
}

impl ViewSpec {
    /// 目的：这个路径是不是本视图的写法（只看盘符前缀，不要求路径存在）。
    /// 约束：契约方法——viewdrive 单元的 PathCodec 与宿主侧反译都会用；当前 bin 内只有测试点。
    #[allow(dead_code)]
    pub fn is_view(&self, path: &Path) -> bool {
        match path.components().next() {
            Some(Component::Prefix(prefix)) => prefix
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&self.letter),
            _ => false,
        }
    }

    /// 目的：真实路径转视图写法；不在根下（或不是绝对路径）给 `None`。
    /// 约束：比较逐分量、大小写不敏感；根本身译成 `"Z:"`。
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

    /// 目的：视图写法转真实路径；不是本视图的写法（盘符不同或不是绝对路径）给 `None`。
    /// 约束：契约方法——宿主侧反译（工具参数里的视图写法）用它；当前 bin 内只有测试点。
    #[allow(dead_code)]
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
}

/// 目的：本进程当前生效的视图；没有就是 `None`（调用方回退真实路径）。
static ACTIVE: Mutex<Option<ViewSpec>> = Mutex::new(None);

/// 目的：安装 / 清空当前视图（由 viewdrive 单元在分配与释放时调用）。
pub fn install(view: Option<ViewSpec>) {
    if let Ok(mut g) = ACTIVE.lock() {
        *g = view;
    }
}

/// 目的：当前生效的视图。
pub fn active() -> Option<ViewSpec> {
    ACTIVE.lock().ok().and_then(|g| g.clone())
}

/// 目的：只有这个字母还是当前视图时才清空（换字母 / 释放时避免误清别人的）。
pub fn clear_if_letter(letter: &str) {
    if let Ok(mut g) = ACTIVE.lock()
        && g.as_ref()
            .is_some_and(|v| v.letter.eq_ignore_ascii_case(letter))
    {
        *g = None;
    }
}

/// 目的：这次围栏调用该不该用视图写法——只有 cwd 落在私有沙箱（shell 这类）才算。
/// 参数：`home` 是本次的私有沙箱；`cwd` 是这次执行的工作目录。
/// 返回：视图生效且 `cwd == home` 时给当前视图，否则 `None`。
pub fn active_for_shell(home: &Path, cwd: &Path) -> Option<ViewSpec> {
    if home.as_os_str().is_empty() || cwd != home {
        return None;
    }
    active()
}

/// 目的：path 在 root 之下时的相对部分（逐分量、大小写不敏感）；不在其下给 `None`。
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：根下路径双向换算；根外、相对路径与别的盘符都不算。
    #[cfg(windows)]
    #[test]
    fn view_and_host_round_trip() {
        let v = ViewSpec {
            letter: "Z:".to_string(),
            root: PathBuf::from("C:\\product"),
        };
        let inside = PathBuf::from("C:\\product\\data\\x.txt");
        let viewed = v.view_of(&inside).expect("根下路径要能译成视图写法");
        assert_eq!(viewed, PathBuf::from("Z:\\data\\x.txt"));
        assert_eq!(v.host_of(&viewed), Some(inside));
        assert!(v.view_of(&PathBuf::from("C:\\other\\x")).is_none());
        assert!(v.view_of(Path::new("data\\x")).is_none());
        assert!(v.host_of(Path::new("Q:\\x")).is_none());
        assert!(v.is_view(Path::new("z:\\x")), "盘符比较不区分大小写");
    }

    /// 目的：只有 cwd == home 才是 shell 调用；空 home 永远不算。
    #[test]
    fn shell_view_needs_cwd_equal_home() {
        let home = PathBuf::from("C:\\product\\home");
        install(Some(ViewSpec {
            letter: "Z:".to_string(),
            root: PathBuf::from("C:\\product"),
        }));
        assert!(active_for_shell(&home, &home).is_some());
        assert!(active_for_shell(&home, &PathBuf::from("C:\\product\\mods")).is_none());
        assert!(active_for_shell(Path::new(""), &home).is_none());
        clear_if_letter("Z:");
        assert!(active().is_none());
    }
}
