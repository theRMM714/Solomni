//! 目的：内存会话历史替身与模型目录替身——供用例断言落盘与回放。
//! 管：会话元数据、事件追加与替换、列出与删除；模型名回放。
//! 不管：登记处（`registry.rs`）、提示词来源（`chat.rs`）。
//! 联动：`src/units/session/ports.rs` 的 `HistoryStore` 与 `src/units/business/llm/ports.rs`。

use super::*;
use crate::units::business::transcript::api::Content;

impl InMemoryHistory {
    pub(crate) fn new() -> InMemoryHistory {
        InMemoryHistory {
            metas: Mutex::new(BTreeMap::new()),
            events: Mutex::new(BTreeMap::new()),
            fail: None,
            hide_meta: std::sync::atomic::AtomicBool::new(false),
            retired: Mutex::new(std::collections::BTreeSet::new()),
            notes: Mutex::new(BTreeMap::new()),
            snapshot_reads: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// 目的：读取 `snapshot()` 累计调用次数（测试断言同一请求只取一次快照）。
    pub(crate) fn snapshot_reads(&self) -> u64 {
        self.snapshot_reads
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 目的：注入失败：全部 HistoryStore 方法一律返回该原因（端口契约测试用）。
    pub(crate) fn fail_with(mut self, msg: &str) -> InMemoryHistory {
        self.fail = Some(msg.to_string());
        self
    }

    /// 目的：让 `meta()` 拒绝回答（`snapshot()` 仍从内存映射产出记录），验证视图不绕过快照重读元信息。
    pub(crate) fn hide_meta_reads(&self) {
        self.hide_meta
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// 目的：直接改掉某条会话已落盘的执行环境（测试夹具）：用来构造"记录已经在 guest 侧、而本机现在不提供 guest 侧"的情形——**已存在的**guest 侧会话必须还能打开并改自己的那几项（记录是用户的）。
    /// 约束：声明与事实一起改，不造「声明说 guest、事实说本机」这种生产路径给不出的组合。
    pub(crate) fn force_sandbox(
        &self,
        name: &str,
        spec: &crate::units::pure::exec_model::api::TargetSpec,
    ) {
        let mut metas = self.metas.lock().expect("锁");
        if let Some(m) = metas.get_mut(name) {
            let (sandbox, facts) = crate::tests::builders::sandbox_of(spec);
            m.sandbox = sandbox;
            m.facts = facts;
        }
    }

    /// 目的：失败注入的入口判定：Ok = 未注入。
    fn guard(&self) -> Result<(), String> {
        match &self.fail {
            Some(m) => Err(m.clone()),
            None => Ok(()),
        }
    }
}

impl HistoryStore for InMemoryHistory {
    fn create(&self, meta: &SessionMeta) -> Result<(), String> {
        self.guard()?;
        self.metas
            .lock()
            .expect("锁")
            .insert(meta.name.clone(), meta.clone());
        Ok(())
    }
    fn save_meta(&self, meta: &SessionMeta) -> Result<(), String> {
        self.guard()?;
        self.metas
            .lock()
            .expect("锁")
            .insert(meta.name.clone(), meta.clone());
        Ok(())
    }
    fn append(&self, name: &str, content: &Content) -> Result<(), String> {
        self.guard()?;
        self.events
            .lock()
            .expect("锁")
            .entry(name.to_string())
            .or_default()
            .extend_from_slice(&content.to_events());
        Ok(())
    }
    fn replace(&self, name: &str, content: &Content) -> Result<(), String> {
        self.guard()?;
        self.events
            .lock()
            .expect("锁")
            .insert(name.to_string(), content.to_events());
        Ok(())
    }
    fn list(&self) -> Result<Vec<HistoryView>, String> {
        self.guard()?;
        let metas = self.metas.lock().expect("锁");
        let events = self.events.lock().expect("锁");
        Ok(metas
            .values()
            .map(|m| HistoryView {
                name: m.name.clone(),
                agent: m.agents.first().map(|a| a.name.clone()).unwrap_or_default(),
                ts: m.ts,
                done: events
                    .get(&m.name)
                    .map(|v| {
                        v.iter()
                            .any(|e| e.get("type").and_then(|t| t.as_str()) == Some("ended"))
                    })
                    .unwrap_or(false),
                sandbox: m.sandbox.clone(),
                facts: m.facts.clone(),
                access: m.access.clone(),
                parent: m.parent.clone(),
                workspace: Some(m.workspace.id.clone()),
                // 详情层不查工作区记录：外部根是否还在由 work 视图按记录判定。
                workspace_missing: false,
                run: m.run,
            })
            .collect())
    }
    fn snapshot(&self) -> Result<Arc<HistorySnapshot>, String> {
        self.snapshot_reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let list = self.list()?;
        let damaged = Vec::new();
        let metas = self.metas.lock().expect("锁");
        let mut records = BTreeMap::new();
        for view in &list {
            if let Some(meta) = metas.get(&view.name) {
                records.insert(
                    view.name.clone(),
                    SessionRecord {
                        meta: Arc::new(meta.clone()),
                        view: view.clone(),
                    },
                );
            }
        }
        Ok(Arc::new(HistorySnapshot {
            version: 0,
            catalog_version: 0,
            list,
            damaged,
            records,
        }))
    }
    fn meta(&self, name: &str) -> Result<SessionMeta, String> {
        self.guard()?;
        if self.hide_meta.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("meta 读取不应在视图里发生".to_string());
        }
        self.metas
            .lock()
            .expect("锁")
            .get(name)
            .cloned()
            .ok_or_else(|| format!("无此会话：{}", name))
    }
    fn load(&self, name: &str) -> Result<(SessionMeta, Content), String> {
        self.guard()?;
        let meta = self
            .metas
            .lock()
            .expect("锁")
            .get(name)
            .cloned()
            .ok_or_else(|| format!("无此会话：{}", name))?;
        let events = self
            .events
            .lock()
            .expect("锁")
            .get(name)
            .cloned()
            .unwrap_or_default();
        Ok((meta, Content::of_events(&events)))
    }
    fn delete(&self, name: &str) -> Result<bool, String> {
        self.guard()?;
        let removed = self.metas.lock().expect("锁").remove(name).is_some();
        self.events.lock().expect("锁").remove(name);
        Ok(removed)
    }
    fn retire(&self, name: &str) -> Result<Option<String>, String> {
        self.guard()?;
        let mut metas = self.metas.lock().expect("锁");
        if !metas.contains_key(name) {
            return Ok(None);
        }
        // 内存替身没有目录：按 meta.parent 收整棵子树（盘上靠改名整个顶层目录）。
        let mut subtree = vec![name.to_string()];
        loop {
            let next: Vec<String> = metas
                .iter()
                .filter(|(k, m)| {
                    m.parent
                        .as_deref()
                        .is_some_and(|p| subtree.iter().any(|s| s == p))
                        && !subtree.iter().any(|s| s == k.as_str())
                })
                .map(|(k, _)| k.clone())
                .collect();
            if next.is_empty() {
                break;
            }
            subtree.extend(next);
        }
        let mut retired = self.retired.lock().expect("锁");
        let mut n = retired.len();
        let mut handle = format!("{name}--retired-{n}");
        while retired.contains(&handle) {
            n += 1;
            handle = format!("{name}--retired-{n}");
        }
        retired.insert(handle.clone());
        for sid in &subtree {
            metas.remove(sid);
            self.events.lock().expect("锁").remove(sid);
        }
        Ok(Some(handle))
    }
    fn drop_retired(&self, handle: &str) -> Result<bool, String> {
        self.guard()?;
        self.notes.lock().expect("锁").remove(handle);
        Ok(self.retired.lock().expect("锁").remove(handle))
    }
    fn retired(&self) -> Result<Vec<String>, String> {
        self.guard()?;
        Ok(self.retired.lock().expect("锁").iter().cloned().collect())
    }
    fn lineage(&self) -> Result<Vec<(String, Option<String>)>, String> {
        self.guard()?;
        Ok(self
            .metas
            .lock()
            .expect("锁")
            .values()
            .map(|m| (m.name.clone(), m.parent.clone()))
            .collect())
    }
    fn retired_note(&self, handle: &str) -> Result<Option<String>, String> {
        self.guard()?;
        Ok(self.notes.lock().expect("锁").get(handle).cloned())
    }
    fn set_retired_note(&self, handle: &str, note: &str) -> Result<(), String> {
        self.guard()?;
        self.notes
            .lock()
            .expect("锁")
            .insert(handle.to_string(), note.to_string());
        Ok(())
    }
}

/// 目的：内存模型目录：回放固定模型名，并记录收到的 Provider（断言编辑期密钥复用）。
pub(crate) struct FakeCatalog {
    pub(crate) models: Vec<String>,
    pub(crate) seen: Mutex<Vec<String>>,
    pub(crate) fail: Option<String>,
}

impl FakeCatalog {
    pub(crate) fn new(models: Vec<String>) -> FakeCatalog {
        FakeCatalog {
            models,
            seen: Mutex::new(Vec::new()),
            fail: None,
        }
    }

    /// 目的：注入失败：list_models 返回该原因（失败注入不记录调用——错误路径没走到"用哪个通道"）。
    pub(crate) fn fail_with(mut self, msg: &str) -> FakeCatalog {
        self.fail = Some(msg.to_string());
        self
    }
}

impl ModelCatalog for FakeCatalog {
    fn list_models(&self, base_url: &str, _api_key: &str) -> Result<Vec<String>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.seen.lock().expect("锁").push(base_url.to_string());
        Ok(self.models.clone())
    }
}

pub(crate) struct VecSource(pub(crate) Vec<Module>);

impl ModuleSource for VecSource {
    fn scan(&self) -> crate::units::business::catalog::modules::api::Roster {
        crate::units::business::catalog::modules::api::Roster {
            modules: self.0.clone(),
            pending: Vec::new(),
            rejected: Vec::new(),
        }
    }

    fn stamp(&self) -> crate::units::business::catalog::modules::ports::SourceStamp {
        // 内存来源没有目录：戳按模块 id 算，内容不可变所以戳恒等。
        crate::units::business::catalog::modules::ports::SourceStamp::of(
            self.0
                .iter()
                .map(
                    |m| crate::units::business::catalog::modules::ports::StampEntry {
                        name: m.manifest.id.clone(),
                        dir: true,
                        manifest: None,
                    },
                )
                .collect(),
        )
    }
}

/// 目的：无声围栏端口：测试里不碰任何 ACL（真实实现在 crates/kernel/src/kernel/detail/confine）。
pub(crate) struct NoFenceHost;
impl crate::kernel::ports::FenceHost for NoFenceHost {
    fn release_call(&self, _spec: &crate::kernel::api::fence::FencePlan) -> Result<(), String> {
        Ok(())
    }
}
