//! 目的：内存工作区与版本库替身——目录布局与内容寻址对象树都不碰盘。
//! 管：共享区/私有区根、写入与清单、版本库的文件原语与提交记录。
//! 不管：文件系统替身（`io.rs`）、真实适配器（`src/units/business/workspace/detail/`）。
//! 联动：`src/units/business/workspace/ports.rs` 的 `WorkspaceStore` 与 `versions/ports.rs` 的 `WorkStore`。

use super::*;
use crate::units::business::workbench::api::{AreaUsage, WorkFiles, WorkRoots, WorkUsage};
use crate::units::business::workspace::api::{WorkSnip, WorkspaceTop};
use crate::units::business::workspace::ports::WorkspaceStore;

impl InMemoryWorkspace {
    pub(crate) fn new() -> InMemoryWorkspace {
        InMemoryWorkspace::default()
    }

    /// 目的：注入失败：除布尔查询（`exists` / `work_has`）外一律返回该原因。
    pub(crate) fn fail_with(mut self, msg: &str) -> InMemoryWorkspace {
        self.fail = Some(msg.to_string());
        self
    }

    /// 目的：直接放一个文件（模拟落盘），键与真实布局同构：`<工作区>/work/<名字>` 或
    ///   `<工作区>/trees/<树>/<agent>/<相对路径>`。
    /// 约束：测试里工作区与树同名（建会话时工作区按会话名现开），所以这里一个名字就能定位两边。
    pub(crate) fn seed(&self, name: &str, area: &str, rel: &str) {
        self.files
            .lock()
            .expect("锁")
            .insert(seed_key(name, area, rel), Vec::new());
    }

    /// 目的：本替身被 snapshot() 调用的次数。
    pub(crate) fn snapshot_calls(&self) -> usize {
        self.snapshots.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 目的：清零 snapshot() 调用计数（每请求计数断言前）。
    pub(crate) fn reset_snapshot_calls(&self) {
        self.snapshots.store(0, std::sync::atomic::Ordering::SeqCst);
    }

    /// 目的：在共享区放一份**有正文**的文件（约定文档注入要断言正文与整份指纹）。
    pub(crate) fn seed_text(&self, name: &str, rel: &str, text: &str) {
        self.files
            .lock()
            .expect("锁")
            .insert(format!("{}/work/{}", name, rel), text.as_bytes().to_vec());
    }
}

/// 目的：测试用上下文读取器：直接读 `InMemoryWorkspace` 的共享区文件（约定文档用例的盘面替身）。
struct WorkspaceContentReader {
    ws: Arc<InMemoryWorkspace>,
}

impl crate::units::business::context::ports::ContentReader for WorkspaceContentReader {
    fn read(
        &self,
        root: &std::path::Path,
        rel: &str,
        cap: u64,
    ) -> Result<Option<crate::units::business::context::ports::FileContent>, String> {
        let base = crate::kernel::api::path::slash(root);
        let mut keys = vec![format!("{base}/{rel}")];
        // 测试工作区的文件键是相对 `<工作区>/work/<rel>`；装配给到上下文的是绝对根时折回同一键。
        if root.file_name().and_then(|n| n.to_str()) == Some("work")
            && let Some(id) = root
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
        {
            keys.push(format!("{id}/work/{rel}"));
        }
        let files = self.ws.files.lock().expect("锁");
        let Some(bytes) = keys.iter().find_map(|k| files.get(k).cloned()) else {
            return Ok(None);
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let want = usize::try_from(cap).unwrap_or(usize::MAX);
        let truncated = text.len() > want;
        let body = if truncated {
            let mut end = want;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text[..end].to_string()
        } else {
            text
        };
        Ok(Some(crate::units::business::context::ports::FileContent {
            hash: crate::kernel::api::hash::content_hash(&bytes),
            size: bytes.len() as u64,
            text: (!body.contains('\0')).then_some(body),
            truncated,
        }))
    }
}

/// 目的：测试用上下文服务：按给定内存工作区造，读共享区正文。
pub(crate) fn test_context_workspace(
    ws: Arc<InMemoryWorkspace>,
) -> Arc<dyn crate::units::business::context::api::Context> {
    Arc::new(
        crate::units::business::context::service::ContextService::new(Arc::new(
            WorkspaceContentReader { ws },
        )),
    )
}

/// 目的：种子文件的键——与 `tree_files` / `tree_usage` 扫的前缀一致（共享区 `work` 是工作区的，其余是私有沙箱）。
fn seed_key(name: &str, area: &str, rel: &str) -> String {
    if area == "work" {
        format!("{}/work/{}", name, rel)
    } else {
        format!("{}/trees/{}/{}/{}", name, name, area, rel)
    }
}

impl WorkspaceStore for InMemoryWorkspace {
    fn list(&self) -> Result<Vec<WorkspaceTop>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self.tops.lock().expect("锁").values().cloned().collect())
    }

    fn snapshot(
        &self,
    ) -> Result<Arc<crate::units::business::workspace::api::WorkspaceSnapshot>, String> {
        self.snapshots
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let trees = self.trees.lock().expect("锁").clone();
        let records = self.tops.lock().expect("锁").clone();
        Ok(Arc::new(
            crate::units::business::workspace::api::WorkspaceSnapshot {
                version: self.version.load(std::sync::atomic::Ordering::Acquire),
                records,
                trees,
                root_missing: BTreeMap::new(),
                damaged: BTreeMap::new(),
                error: None,
            },
        ))
    }

    fn read(&self, workspace: &str) -> Result<WorkspaceTop, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.tops
            .lock()
            .expect("锁")
            .get(workspace)
            .cloned()
            .ok_or_else(|| format!("没有这个工作区：{}", workspace))
    }

    fn exists(&self, workspace: &str) -> bool {
        self.tops.lock().expect("锁").contains_key(workspace)
    }

    fn write(&self, top: &WorkspaceTop) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.tops
            .lock()
            .expect("锁")
            .insert(top.id.clone(), top.clone());
        self.version
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(())
    }

    fn prepare(&self, top: &WorkspaceTop, _store: bool) -> Result<(), String> {
        // 内存实现没有目录可铺：记录写下去就算准备好了。
        self.write(top)
    }

    fn remove(&self, workspace: &str) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.tops.lock().expect("锁").remove(workspace);
        self.trees.lock().expect("锁").remove(workspace);
        let prefix = format!("{}/", workspace);
        self.files
            .lock()
            .expect("锁")
            .retain(|k, _| !k.starts_with(&prefix));
        self.version
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(())
    }

    fn trees(&self, workspace: &str) -> Result<Vec<String>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .trees
            .lock()
            .expect("锁")
            .get(workspace)
            .cloned()
            .unwrap_or_default())
    }

    fn ensure_tree(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        _agents: &[String],
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        // 内存实现只有清单：树名进清单即算铺好，重复铺幂等。
        self.tops
            .lock()
            .expect("锁")
            .entry(top.id.clone())
            .or_insert_with(|| top.clone());
        let mut trees = self.trees.lock().expect("锁");
        let list = trees.entry(top.id.clone()).or_default();
        if !list.iter().any(|t| t == tree) {
            list.push(tree.to_string());
            list.sort();
        }
        self.version
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(())
    }

    fn discard_tree(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        _agents: &[String],
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        if let Some(list) = self.trees.lock().expect("锁").get_mut(&top.id) {
            list.retain(|t| t != tree);
        }
        let prefix = format!("{}/trees/{}/", top.id, tree);
        self.files
            .lock()
            .expect("锁")
            .retain(|k, _| !k.starts_with(&prefix));
        self.version
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(())
    }

    fn tree_roots(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkRoots, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        // 与 FsWorkspace 同构的**绝对**路径（以当前目录为锚；只读 env，不碰盘）。
        let mut map = BTreeMap::new();
        for a in agents {
            map.insert(
                a.clone(),
                abs(&[top.id.as_str(), "trees", tree, a.as_str()]),
            );
        }
        Ok(WorkRoots {
            shared: top
                .root
                .clone()
                .unwrap_or_else(|| abs(&[top.id.as_str(), "work"])),
            workspace_root: abs(&[top.id.as_str()]),
            tree_root: abs(&[top.id.as_str(), "trees", tree]),
            agents: map,
            store: abs(&[top.id.as_str(), ".work"]),
        })
    }

    fn tree_files(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkFiles, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        // 内存实现没有目录树，直接按前缀扫键（相对路径原样返回，/ 分隔）。
        let files = self.files.lock().expect("锁");
        let pick = |prefix: &str| -> Vec<String> {
            files
                .keys()
                .filter_map(|k| k.strip_prefix(prefix).map(|s| s.to_string()))
                .collect::<Vec<_>>()
        };
        let mut work = pick(&format!("{}/work/", top.id));
        work.sort();
        let mut map = BTreeMap::new();
        for a in agents {
            let mut got = pick(&format!("{}/trees/{}/{}/", top.id, tree, a));
            got.sort();
            map.insert(a.clone(), got);
        }
        Ok(WorkFiles { work, agents: map })
    }

    fn tree_usage(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkUsage, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let files = self.files.lock().expect("锁");
        let area = |prefix: &str| -> AreaUsage {
            let mut out = AreaUsage::default();
            for (k, v) in files.iter() {
                if k.starts_with(prefix) {
                    out.files += 1;
                    out.bytes += v.len() as u64;
                }
            }
            out
        };
        let work = area(&format!("{}/work/", top.id));
        let mut map = BTreeMap::new();
        for a in agents {
            map.insert(
                a.clone(),
                area(&format!("{}/trees/{}/{}/", top.id, tree, a)),
            );
        }
        Ok(WorkUsage::total(work, map))
    }

    fn write_work(&self, top: &WorkspaceTop, name: &str, bytes: &[u8]) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.files
            .lock()
            .expect("锁")
            .insert(format!("{}/work/{}", top.id, name), bytes.to_vec());
        Ok(())
    }

    fn work_has(&self, top: &WorkspaceTop, name: &str) -> bool {
        self.files
            .lock()
            .expect("锁")
            .contains_key(&format!("{}/work/{}", top.id, name))
    }

    fn write_work_from(
        &self,
        top: &WorkspaceTop,
        name: &str,
        source: &std::path::Path,
    ) -> Result<(), String> {
        let bytes = std::fs::read(source)
            .map_err(|e| format!("读上传暂存文件失败 {}：{e}", source.display()))?;
        self.write_work(top, name, &bytes)
    }

    fn read_work(
        &self,
        top: &WorkspaceTop,
        rel: &str,
        cap: u64,
    ) -> Result<Option<WorkSnip>, String> {
        // 键与 write_work 同一套；路径写法的判据与真实实现一致，替身不能比真的宽松。
        for c in rel.split('/') {
            if c.is_empty() || c == "." || c == ".." {
                return Err(format!("共享区路径写法不合法：{rel}"));
            }
        }
        let all = match self
            .files
            .lock()
            .expect("锁")
            .get(&format!("{}/work/{}", top.id, rel))
        {
            Some(v) => v.clone(),
            None => return Ok(None),
        };
        let take = (cap as usize).min(all.len());
        Ok(Some(WorkSnip {
            truncated: take < all.len(),
            size: all.len() as u64,
            sha256: crate::kernel::api::hash::content_hash(&all),
            bytes: all[..take].to_vec(),
        }))
    }

    fn shared_lock_path(&self, _top: &WorkspaceTop) -> Result<Option<std::path::PathBuf>, String> {
        // 内存实现不落锁文件；要观察外部共享区那把锁的用例走真实 FsWorkspace。
        Ok(None)
    }

    fn root_missing(&self, _workspace: &str) -> bool {
        // 失联是宿主事实（目录在不在），内存替身不碰盘：恒报不失联；要观察失联态的用例走真实 FsWorkspace。
        false
    }

    fn shared_root(&self, top: &WorkspaceTop) -> Result<std::path::PathBuf, String> {
        // 寻址形状与 topology::shared 一致；存在性是宿主事实，替身不判（要观察失联报错的用例走真实 FsWorkspace）。
        Ok(top
            .root
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from(format!("{}/work", top.id))))
    }
}
