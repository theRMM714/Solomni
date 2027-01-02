//! 目的：会话历史落盘适配器——`session/<名字>/meta.yaml` + `transcript.jsonl`，实现本单元的 `HistoryStore` 端口。
//! 管：目录布局（顶层 `session/<名字>/`，子会话嵌在 `children/<名字>/`，任意深度）与文件格式；流水只追加；
//!   目录定位与权威读（`meta()` / `load()` / `lineage()` 直接读盘）；写路径提交成功后把增量效果交给 `HistoryModel`；
//!   查询（`list()` / `snapshot()`，后者含损坏条目与按名记录）走 `HistoryModel` 的共享不可变快照。
//! 不管：名字校验与队列调度（在 `runtime`）；会话状态派生（在 `domain/`）；读模型的对账、防抖与版本（在 `detail/history_model.rs`）。
//! 联动：组合根构造后经 `ports::HistoryStore` 注入 `service.rs`；变更提示来自 `kernel::api::watch`。
use crate::kernel::api::fs;
use crate::kernel::api::hash::content_hash;
pub use crate::units::business::conversation::session::detail::history_model::HistoryTiming;
#[cfg(test)]
pub(crate) use crate::units::business::conversation::session::detail::history_model::{
    HistoryIo, fs_history_io,
};
use crate::units::business::conversation::session::detail::history_model::{
    HistoryModel, WriteEffect, content_ended,
};
use crate::units::business::conversation::session::ports::HistoryStore;
use crate::units::business::session_model::api::{HistorySnapshot, HistoryView, SessionMeta};
use crate::units::business::transcript::api::Content;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct FsHistory {
    dir: PathBuf,
    /// 名字 → 目录 的路径提示：只用于权威定位，命中前先核对 `meta.yaml` 还在，没命中就重扫；不承载任何解析结果。
    index: Mutex<HashMap<String, PathBuf>>,
    /// 会话域的共享不可变读模型（list / snapshot 同源，损坏条目也在快照里）。
    model: HistoryModel,
    /// 写路径串行化：磁盘提交与读模型增量更新保持同一顺序。
    write_lock: Mutex<()>,
}

impl FsHistory {
    /// 目的：组合根与测试的默认构造：使用默认防抖、稳定窗口与对账节拍。
    pub fn new(dir: PathBuf) -> FsHistory {
        Self::with_timing(dir, HistoryTiming::default())
    }

    /// 目的：指定时序配置构造（测试与需要更短对账间隔的装配使用）。
    pub fn with_timing(dir: PathBuf, timing: HistoryTiming) -> FsHistory {
        FsHistory {
            model: HistoryModel::new(dir.clone(), timing),
            dir,
            index: Mutex::new(HashMap::new()),
            write_lock: Mutex::new(()),
        }
    }

    /// 目的：测试注入可计数只读 IO 面（生产走真实文件）。
    #[cfg(test)]
    pub(crate) fn with_timing_and_io(
        dir: PathBuf,
        timing: HistoryTiming,
        io: Arc<dyn HistoryIo>,
    ) -> FsHistory {
        FsHistory {
            model: HistoryModel::with_io(dir.clone(), timing, io),
            dir,
            index: Mutex::new(HashMap::new()),
            write_lock: Mutex::new(()),
        }
    }

    /// 目的：测试观察提示队列 epoch（确定性等待原生订阅启动或新 hint 到达）。
    #[cfg(test)]
    pub(crate) fn hint_epoch(&self) -> u64 {
        self.model.hint_epoch()
    }

    /// 目的：测试判断当前提示 epoch 已对账且无构建在途。
    #[cfg(test)]
    pub(crate) fn hints_settled(&self) -> bool {
        self.model.hints_settled()
    }

    /// 顶层会话目录里专放子会话的那一层。
    const CHILDREN: &'static str = "children";

    /// 墓碑区：要删的顶层会话先原子改名进来——列表与按名读取都不再看得到它。
    const TRASH: &'static str = ".trash";

    /// 顶层会话目录。
    fn top_dir(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// 一个会话（顶层或子会话）的落点：`meta.parent` 有值就落在父会话目录的 children/ 下。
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

    /// 只按名字定位（动作前提与写路径用）：命中路径提示先核对 `meta.yaml` 还在，没命中就扫一遍全树。
    /// 目录名就是会话名，所以不需要从名字里猜父会话；墓碑区里的目录不算会话。
    fn find(&self, name: &str) -> Option<PathBuf> {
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
        let fresh = self.scan_index();
        let out = fresh.get(name).cloned();
        let mut index = self.index.lock().unwrap_or_else(|e| e.into_inner());
        index.extend(fresh);
        out
    }

    /// 目的：整棵会话目录树的「名字 → 目录」表（只 stat meta.yaml，不读转录）。
    fn scan_index(&self) -> HashMap<String, PathBuf> {
        fn walk(dir: &Path, out: &mut HashMap<String, PathBuf>) {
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

    /// 只读一个会话的 meta.yaml（权威新鲜读取，不回放流水）：拿不到就如实报"无此会话"。
    fn read_meta(dir: &Path, name: &str) -> Result<SessionMeta, String> {
        let text = std::fs::read_to_string(dir.join("meta.yaml"))
            .map_err(|_| format!("无此会话：{}", name))?;
        yaml_serde::from_str(&text).map_err(|e| format!("会话数据非法：{}", e))
    }

    fn forget_index_subtree(&self, dir: &Path) {
        self.index
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, p| !(p == dir || p.starts_with(dir)));
    }
}

impl HistoryStore for FsHistory {
    fn create(&self, meta: &SessionMeta) -> Result<(), String> {
        let _write = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let d = self.dir_of(meta);
        fs::ensure_dir(&d).map_err(|fault| fault.message)?;
        let text = yaml_serde::to_string(meta).map_err(|e| e.to_string())?;
        fs::write(None, &d.join("meta.yaml"), text.as_bytes(), fs::Expect::Any)
            .map_err(|fault| fault.message)?;
        let meta_hash = content_hash(text.as_bytes());
        if let Some(name) = d.file_name().and_then(|n| n.to_str()) {
            self.index
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(name.to_string(), d.clone());
        }
        self.model.apply(WriteEffect::Upsert {
            dir: d,
            meta: Box::new(meta.clone()),
            meta_hash,
        });
        Ok(())
    }

    fn save_meta(&self, meta: &SessionMeta) -> Result<(), String> {
        // 与 create 同一落点：meta.parent 是位置的唯一判据。
        self.create(meta)
    }

    fn append(&self, name: &str, content: &Content) -> Result<(), String> {
        let _write = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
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
            .map_err(|fault| fault.message)?;
        let ended = content_ended(&events);
        self.model.apply(WriteEffect::Append { dir: d, ended });
        Ok(())
    }

    fn replace(&self, name: &str, content: &Content) -> Result<(), String> {
        let _write = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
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
        .map_err(|fault| fault.message)?;
        let done = content_ended(&events);
        self.model.apply(WriteEffect::Replace { dir: d, done });
        Ok(())
    }

    fn snapshot(&self) -> Result<Arc<HistorySnapshot>, String> {
        self.model.snapshot()
    }

    fn list(&self) -> Result<Vec<HistoryView>, String> {
        Ok(self.model.snapshot()?.list.clone())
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
        let _write = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(d) = self.find(name) else {
            return Ok(false);
        };
        fs::remove_tree(&d).map_err(|fault| fault.message)?;
        self.forget_index_subtree(&d);
        self.model.apply(WriteEffect::RemoveSubtree { dir: d });
        Ok(true)
    }

    fn retire(&self, name: &str) -> Result<Option<String>, String> {
        let _write = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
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
        self.forget_index_subtree(&top);
        self.model.apply(WriteEffect::RemoveSubtree { dir: top });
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
        // 权威轻清单：动作（列子树 / 删计划 / 改配）直接用盘上的名字与父子关系，不碰转录。
        fn walk(dir: &Path, out: &mut Vec<(String, Option<String>)>) {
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
