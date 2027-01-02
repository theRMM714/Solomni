//! 目的：会话历史落盘——`session/<名字>/meta.yaml` + `transcript.jsonl`，实现本单元的 `HistoryStore` 端口。
//! 管：目录布局（顶层 `session/<名字>/`，子会话嵌在 `children/<名字>/`，任意深度）与文件格式；流水只追加；meta 损坏的会话由 `damaged()` 列出，`list()` 跳过。
//! 不管：名字校验与队列调度（在 `runtime`）；会话状态派生（在 `domain/`）。
//! 联动：组合根构造后经 `ports::HistoryStore` 注入 `service.rs`；会话中心经同一端口读列表与元信息。
use crate::kernel::api::fs;
use crate::units::business::conversation::session::ports::HistoryStore;
use crate::units::business::session_model::api::{DamagedHistoryView, HistoryView, SessionMeta};
use crate::units::business::transcript::api::Content;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct FsHistory {
    dir: PathBuf,
    /// 名字 → 目录 的命中缓存：按名查不再每次都递归扫整棵 children 树。
    /// 只信命中的路径（用前 stat 一次 meta.yaml 还在）；没命中就重扫一遍。
    index: Mutex<HashMap<String, PathBuf>>,
}

impl FsHistory {
    pub fn new(dir: PathBuf) -> FsHistory {
        FsHistory {
            dir,
            index: Mutex::new(HashMap::new()),
        }
    }

    /// 顶层会话目录里专放子会话的那一层。
    const CHILDREN: &'static str = "children";

    /// 墓碑区：要删的顶层会话先原子改名进来——列表与按名读取都不再看得见它。
    const TRASH: &'static str = ".trash";

    /// 顶层会话目录。
    fn top_dir(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// 一个会话（顶层或子会话）的落点：`meta.parent` 有值就落在**父会话目录**的 children/ 下。
    /// 父会话自己也可能嵌套（`session/<顶层>/children/<父>/`），所以先按名字定位父目录再往下拼；
    /// 归属不从名字里解析分隔符（工作名本身可以含 `-`）。
    fn dir_of(&self, meta: &SessionMeta) -> PathBuf {
        match &meta.parent {
            Some(p) => match self.find(p) {
                Some(pd) => pd.join(Self::CHILDREN).join(&meta.name),
                // 父会话不在盘上（不该发生）：退回顶层同名目录，读写会如实报"无此会话"。
                None => self.top_dir(&meta.name),
            },
            None => self.top_dir(&meta.name),
        }
    }

    /// 只按名字定位（append / load / delete 用）：命中索引就直接用，没命中才扫一遍全树。
    /// 目录名就是会话名，所以不需要从名字里猜父会话；墓碑区里的目录不算会话。
    fn find(&self, name: &str) -> Option<PathBuf> {
        // 命中也要 stat 一次 meta.yaml：删掉 / 改名过的旧路径不能当活会话用。
        if let Some(p) = self
            .index
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .filter(|p| p.join("meta.yaml").is_file())
            .cloned()
        {
            return Some(p);
        }
        // 只缓存「找得到」的路径：没命中就重扫，不会因为缓存而漏掉新出现的会话。
        let fresh = self.scan_index();
        let out = fresh.get(name).cloned();
        let mut index = self.index.lock().unwrap_or_else(|e| e.into_inner());
        index.extend(fresh);
        out
    }

    /// 目的：整棵会话目录树的「名字 → 目录」表（只 stat meta.yaml，不读转录）。
    fn scan_index(&self) -> HashMap<String, PathBuf> {
        fn walk(dir: &std::path::Path, out: &mut HashMap<String, PathBuf>) {
            if dir.join("meta.yaml").is_file()
                && let Some(name) = dir.file_name().and_then(|n| n.to_str())
            {
                out.insert(name.to_string(), dir.to_path_buf());
            }
            if let Ok(kids) = std::fs::read_dir(dir.join(FsHistory::CHILDREN)) {
                for kid in kids.flatten() {
                    if kid.path().is_dir() {
                        walk(&kid.path(), out);
                    }
                }
            }
        }
        let mut out = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                if entry.file_name().to_str() == Some(Self::TRASH) {
                    continue;
                }
                if entry.path().is_dir() {
                    walk(&entry.path(), &mut out);
                }
            }
        }
        out
    }

    /// 只读一个会话的 meta.yaml（不回放流水）：拿不到就如实报"无此会话"。
    fn read_meta(dir: &std::path::Path, name: &str) -> Result<SessionMeta, String> {
        let text = std::fs::read_to_string(dir.join("meta.yaml"))
            .map_err(|_| format!("无此会话：{}", name))?;
        yaml_serde::from_str(&text).map_err(|e| format!("会话数据非法：{}", e))
    }

    /// 目的：meta.yaml 相对历史根的路径（路径组件拼接后转 `/` 书写形式，不含机器绝对路径）。
    fn rel_meta(&self, dir: &std::path::Path) -> String {
        let rel = dir
            .strip_prefix(&self.dir)
            .unwrap_or_else(|_| std::path::Path::new(""));
        crate::kernel::api::path::slash(&rel.join("meta.yaml"))
    }

    /// 目的：目录名（会话名）；非 UTF-8 目录名用有损写法，坏会话也要能报出来。
    fn dir_name(dir: &std::path::Path) -> String {
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// 目的：拼一条损坏条目（目录名 + 相对路径 + 原始错误文案）。
    fn damaged_entry(&self, dir: &std::path::Path, error: String) -> DamagedHistoryView {
        DamagedHistoryView {
            name: Self::dir_name(dir),
            path: self.rel_meta(dir),
            error,
        }
    }

    /// 目的：读一个会话目录：meta.yaml 解析成功给列表视图，读取 / 解析失败给损坏条目。
    /// 约束：`list` / `damaged` / `read_view` 共用这一处判定，不各自解析一遍。
    fn classify_dir(&self, dir: &std::path::Path) -> Result<HistoryView, DamagedHistoryView> {
        let text = std::fs::read_to_string(dir.join("meta.yaml"))
            .map_err(|e| self.damaged_entry(dir, e.to_string()))?;
        let meta = yaml_serde::from_str::<SessionMeta>(&text)
            .map_err(|e| self.damaged_entry(dir, e.to_string()))?;
        let done = std::fs::read_to_string(dir.join("transcript.jsonl"))
            .map(|t| t.contains("\"type\":\"ended\""))
            .unwrap_or(false);
        Ok(HistoryView {
            name: meta.name,
            agent: meta
                .agents
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default(),
            ts: meta.ts,
            done,
            // 执行环境来自 meta 的 sandbox 段：列表视图据此提示"环境已变"，不拦打开。
            sandbox: meta.sandbox,
            facts: meta.facts,
            access: meta.access,
            // 编排者：子会话在侧栏里缩进挂在父会话下。
            parent: meta.parent,
            // 工作区是**整棵树**的一个 id（子会话也指向它）：外部根与目录形状由工作区记录回答，
            // 详情层不查盘——"工作区还在不在"是 work 视图结合记录判的。
            workspace: Some(meta.workspace.id.clone()),
            workspace_missing: false,
            // 运行态：侧栏据此标出已暂停 / 已关闭的会话。
            run: meta.run,
        })
    }

    /// 读一个会话目录的列表视图（meta 缺失或非法 = None）；损坏判定与 `damaged()` 同源。
    fn read_view(&self, dir: &std::path::Path) -> Option<HistoryView> {
        self.classify_dir(dir).ok()
    }
}

impl HistoryStore for FsHistory {
    fn create(&self, meta: &SessionMeta) -> Result<(), String> {
        let d = self.dir_of(meta);
        fs::ensure_dir(&d).map_err(|fault| fault.message)?;
        let text = yaml_serde::to_string(meta).map_err(|e| e.to_string())?;
        fs::write(None, &d.join("meta.yaml"), text.as_bytes(), fs::Expect::Any)
            .map(|_| ())
            .map_err(|fault| fault.message)
    }

    fn save_meta(&self, meta: &SessionMeta) -> Result<(), String> {
        // 与 create 同一落点：meta.parent 是位置的唯一判据。
        self.create(meta)
    }

    fn append(&self, name: &str, content: &Content) -> Result<(), String> {
        let d = self
            .find(name)
            .ok_or_else(|| format!("无此会话：{}", name))?;
        let events = content.to_events();
        let mut text = String::new();
        for ev in &events {
            text.push_str(&serde_json::to_string(ev).map_err(|e| e.to_string())?);
            text.push('\n');
        }
        fs::append(None, &d.join("transcript.jsonl"), text.as_bytes())
            .map_err(|fault| fault.message)
    }

    fn replace(&self, name: &str, content: &Content) -> Result<(), String> {
        let d = self
            .find(name)
            .ok_or_else(|| format!("无此会话：{}", name))?;
        let events = content.to_events();
        let mut text = String::new();
        for ev in &events {
            text.push_str(&serde_json::to_string(ev).map_err(|e| e.to_string())?);
            text.push('\n');
        }
        // 整份替换走内核事务：同目录暂存 + 原子发布，发布失败不留半份流水。
        fs::write(
            None,
            &d.join("transcript.jsonl"),
            text.as_bytes(),
            fs::Expect::Any,
        )
        .map(|_| ())
        .map_err(|fault| fault.message)
    }

    fn list(&self) -> Result<Vec<HistoryView>, String> {
        // 子会话在 <会话目录>/children/ 下，并可再往下嵌套：整棵 children/ 树都收进来。
        fn walk(h: &FsHistory, dir: &std::path::Path, out: &mut Vec<HistoryView>) {
            if let Some(v) = h.read_view(dir) {
                out.push(v);
            }
            if let Ok(kids) = std::fs::read_dir(dir.join(FsHistory::CHILDREN)) {
                for kid in kids.flatten() {
                    if kid.path().is_dir() {
                        walk(h, &kid.path(), out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.to_string()),
        };
        for entry in entries.flatten() {
            // 墓碑区不是会话：已进的删除立刻从列表里消失。
            if entry.file_name().to_str() == Some(Self::TRASH) {
                continue;
            }
            let p = entry.path();
            if p.is_dir() {
                walk(self, &p, &mut out);
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.ts));
        Ok(out)
    }

    fn damaged(&self) -> Vec<DamagedHistoryView> {
        // 与 list 同一棵树、同一处判定：children 都收，墓碑区跳过。
        fn walk(h: &FsHistory, dir: &std::path::Path, out: &mut Vec<DamagedHistoryView>) {
            if let Err(d) = h.classify_dir(dir) {
                eprintln!("[历史] 会话记录损坏，已跳过：{}（{}）", d.path, d.error);
                out.push(d);
            }
            if let Ok(kids) = std::fs::read_dir(dir.join(FsHistory::CHILDREN)) {
                for kid in kids.flatten() {
                    if kid.path().is_dir() {
                        walk(h, &kid.path(), out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(_) => return out,
        };
        for entry in entries.flatten() {
            // 墓碑区不是会话：与列表同一条跳过判据。
            if entry.file_name().to_str() == Some(Self::TRASH) {
                continue;
            }
            let p = entry.path();
            if p.is_dir() {
                walk(self, &p, &mut out);
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn meta(&self, name: &str) -> Result<SessionMeta, String> {
        let d = self
            .find(name)
            .ok_or_else(|| format!("无此会话：{}", name))?;
        Self::read_meta(&d, name)
    }

    fn load(&self, name: &str) -> Result<(SessionMeta, Content), String> {
        let d = self
            .find(name)
            .ok_or_else(|| format!("无此会话：{}", name))?;
        let meta: SessionMeta = Self::read_meta(&d, name)?;
        let mut events = Vec::new();
        if let Ok(t) = std::fs::read_to_string(d.join("transcript.jsonl")) {
            for line in t.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                    events.push(v);
                }
            }
        }
        Ok((meta, Content::of_events(&events)))
    }

    fn delete(&self, name: &str) -> Result<bool, String> {
        let Some(d) = self.find(name) else {
            return Ok(false);
        };
        fs::remove_tree(&d).map_err(|fault| fault.message)?;
        Ok(true)
    }

    fn retire(&self, name: &str) -> Result<Option<String>, String> {
        let top = self.top_dir(name);
        if !top.join("meta.yaml").is_file() {
            return Ok(None);
        }
        let trash = self.dir.join(Self::TRASH);
        fs::ensure_dir(&trash).map_err(|fault| fault.message)?;
        // 条目名带时间戳；同刻度撞名再追加序号。句柄只是一段目录名，不含分隔符。
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut handle = format!("{name}--{stamp}");
        let mut bump = 0u32;
        while trash.join(&handle).exists() {
            bump += 1;
            handle = format!("{name}--{stamp}-{bump}");
        }
        fs::move_file(&top, &trash.join(&handle)).map_err(|fault| fault.message)?;
        Ok(Some(handle))
    }

    fn drop_retired(&self, handle: &str) -> Result<bool, String> {
        if handle.is_empty() || handle.contains(['/', '\\']) || handle == "." || handle == ".." {
            return Err(format!("回收区句柄非法：{}", handle));
        }
        let p = self.dir.join(Self::TRASH).join(handle);
        if !p.exists() {
            return Ok(false);
        }
        fs::remove_tree(&p).map_err(|fault| fault.message)?;
        let _ = fs::remove_tree(&self.dir.join(Self::TRASH).join(format!("{handle}.json")));
        Ok(true)
    }

    fn retired(&self) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(self.dir.join(Self::TRASH)) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.to_string()),
        };
        for entry in entries.flatten() {
            if entry.path().is_dir()
                && let Some(name) = entry.file_name().to_str()
            {
                out.push(name.to_string());
            }
        }
        out.sort();
        Ok(out)
    }

    fn lineage(&self) -> Result<Vec<(String, Option<String>)>, String> {
        // 只读 meta.yaml 拿名字与父子关系：不碰 transcript（那是 list 的 done 判定才需要的）。
        fn walk(dir: &std::path::Path, out: &mut Vec<(String, Option<String>)>) {
            if let Ok(text) = std::fs::read_to_string(dir.join("meta.yaml"))
                && let Ok(m) = yaml_serde::from_str::<SessionMeta>(&text)
            {
                out.push((m.name, m.parent));
            }
            if let Ok(kids) = std::fs::read_dir(dir.join(FsHistory::CHILDREN)) {
                for kid in kids.flatten() {
                    if kid.path().is_dir() {
                        walk(&kid.path(), out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.to_string()),
        };
        for entry in entries.flatten() {
            if entry.file_name().to_str() == Some(Self::TRASH) {
                continue;
            }
            if entry.path().is_dir() {
                walk(&entry.path(), &mut out);
            }
        }
        Ok(out)
    }

    fn retired_note(&self, handle: &str) -> Result<Option<String>, String> {
        let p = self.dir.join(Self::TRASH).join(format!("{handle}.json"));
        match std::fs::read_to_string(&p) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set_retired_note(&self, handle: &str, note: &str) -> Result<(), String> {
        let p = self.dir.join(Self::TRASH).join(format!("{handle}.json"));
        fs::write(None, &p, note.as_bytes(), fs::Expect::Any)
            .map(|_| ())
            .map_err(|fault| fault.message)
    }
}
