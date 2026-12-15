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

    /// 目的：在共享区放一份**有正文**的文件（约定文档注入要断言正文与整份指纹）。
    pub(crate) fn seed_text(&self, name: &str, rel: &str, text: &str) {
        self.files
            .lock()
            .expect("锁")
            .insert(format!("{}/work/{}", name, rel), text.as_bytes().to_vec());
    }

    /// 目的：放一个**指定大小**的文件（用量断言用）：键与真实布局同构。
    pub(crate) fn seed_bytes(&self, name: &str, area: &str, rel: &str, bytes: usize) {
        self.files
            .lock()
            .expect("锁")
            .insert(seed_key(name, area, rel), vec![0u8; bytes]);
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
        crate::units::business::context::service::ContextService::new(
            Arc::new(WorkspaceContentReader { ws }),
            Arc::new(crate::kernel::ports::NoopLog),
        ),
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

/// 目的：内存版本库：文件原语 + 内容寻址对象、提交记录、head 与各 agent 的拉取基线。键一律用「根路径字符串|相对键」，与真实适配器同一份语义，供端口契约测试与协调业务用例使用。
#[derive(Default)]
pub(crate) struct InMemoryWorkStore {
    pub(crate) files: Mutex<BTreeMap<String, Vec<u8>>>,
    pub(crate) objects: Mutex<BTreeMap<String, Vec<u8>>>,
    pub(crate) commits:
        Mutex<BTreeMap<String, crate::units::business::versions::domain::workstore::Commit>>,
    pub(crate) refs:
        Mutex<BTreeMap<String, crate::units::business::versions::domain::workstore::Ref>>,
    pub(crate) index:
        Mutex<BTreeMap<String, crate::units::business::versions::domain::workstore::Index>>,
    pub(crate) stages:
        Mutex<BTreeMap<String, crate::units::business::versions::domain::workstore::Stage>>,
    pub(crate) anchors: Mutex<
        BTreeMap<
            String,
            BTreeMap<u64, crate::units::business::versions::domain::workstore::Anchor>,
        >,
    >,
    pub(crate) pending:
        Mutex<BTreeMap<String, crate::units::business::versions::domain::workstore::Pending>>,
    pub(crate) next_ids: Mutex<BTreeMap<String, u64>>,
    pub(crate) fail: Option<String>,
    pub(crate) fail_times: Mutex<BTreeMap<String, usize>>,
    // 按方法 + 键子串注入失败（例如只让某一条路径的 copy 失败）。
    pub(crate) fail_on: Mutex<BTreeMap<String, (String, usize)>>,
}

fn ws_key(root: &std::path::Path, rel: &str) -> String {
    format!("{}|{}", root.to_string_lossy(), rel)
}

/// 版本库目录里的小文本文件（如 `.workignore`）在替身里的键：按「父目录 | 文件名」存，与其它文件同一张表。
fn text_key(path: &std::path::Path) -> String {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => ws_key(dir, &name.to_string_lossy()),
        _ => path.to_string_lossy().into_owned(),
    }
}

fn scan_bytes(bytes: &[u8], preview: Option<usize>) -> FileVersion {
    let mut scanner = AssetScanner::new(preview);
    scanner.feed(bytes);
    let scanned = scanner.finish();
    FileVersion {
        hash: scanned.hash,
        size: scanned.size,
        text: scanned.text,
        truncated: scanned.truncated,
        too_large: false,
    }
}

impl InMemoryWorkStore {
    pub(crate) fn new() -> InMemoryWorkStore {
        InMemoryWorkStore::default()
    }

    /// 目的：注入失败：任何端口调用都返回该原因（端口契约测试用）。
    pub(crate) fn fail_with(mut self, msg: &str) -> InMemoryWorkStore {
        self.fail = Some(msg.to_string());
        self
    }

    /// 目的：直接放一个文件（模拟主副本 / 沙箱里已有内容）。
    pub(crate) fn seed(&self, root: &std::path::Path, rel: &str, text: &str) {
        self.files
            .lock()
            .expect("锁")
            .insert(ws_key(root, rel), text.as_bytes().to_vec());
    }

    /// 目的：按方法名注入 N 次失败，用于把提交/恢复钉在指定一步。
    pub(crate) fn fail_times(&self, method: &str, times: usize) {
        self.fail_times
            .lock()
            .expect("锁")
            .insert(method.to_string(), times);
    }

    /// 目的：只在键包含 needle 的调用上注入失败（按次数递减）。
    pub(crate) fn fail_on(&self, method: &str, needle: &str, times: usize) {
        self.fail_on
            .lock()
            .expect("锁")
            .insert(method.to_string(), (needle.to_string(), times));
    }

    fn enter(&self, method: &str) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let mut counts = self.fail_times.lock().expect("锁");
        if let Some(n) = counts.get_mut(method)
            && *n > 0
        {
            *n -= 1;
            return Err(format!("注入失败：{}", method));
        }
        Ok(())
    }

    /// 目的：按方法 + 键子串注入失败；不匹配的调用不受影响。
    fn enter_key(&self, method: &str, key: &str) -> Result<(), String> {
        let mut map = self.fail_on.lock().expect("锁");
        if let Some((needle, left)) = map.get_mut(method)
            && *left > 0
            && key.contains(needle.as_str())
        {
            *left -= 1;
            return Err(format!("注入失败：{}（{}）", method, key));
        }
        Ok(())
    }

    /// 目的：测试直接查看/布置沙箱内容用；生产资产路径走 scan / ingest / copy。
    pub(crate) fn read_under(
        &self,
        root: &std::path::Path,
        rel: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        self.enter("read_under")?;
        Ok(self
            .files
            .lock()
            .expect("锁")
            .get(&ws_key(root, rel))
            .cloned())
    }

    /// 目的：测试直接布置沙箱内容用；生产写入走 ingest / copy。
    pub(crate) fn write_under(
        &self,
        root: &std::path::Path,
        rel: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.enter("write_under")?;
        self.files
            .lock()
            .expect("锁")
            .insert(ws_key(root, rel), bytes.to_vec());
        Ok(())
    }
}

impl WorkStore for InMemoryWorkStore {
    fn remove_under(&self, root: &std::path::Path, rel: &str) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let key = ws_key(root, rel);
        let prefix = format!("{}{}/", key, "");
        let mut files = self.files.lock().expect("锁");
        files.remove(&key);
        files.retain(|k, _| !k.starts_with(&prefix));
        Ok(())
    }

    fn list(&self, root: &std::path::Path) -> Result<Vec<String>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let prefix = format!("{}|", root.to_string_lossy());
        let files = self.files.lock().expect("锁");
        let mut out: Vec<String> = files
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix).map(|s| s.to_string()))
            .collect();
        out.sort();
        Ok(out)
    }

    fn list_visible(
        &self,
        root: &std::path::Path,
        rules: Option<&str>,
    ) -> Result<Vec<String>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let rules =
            crate::units::business::workbench::api::Rules::compile(root, rules.unwrap_or(""))?;
        let mut out = self.list(root)?;
        out.retain(|rel| !rules.is_ignored(rel, false));
        Ok(out)
    }

    fn read_text(&self, path: &std::path::Path) -> Result<Option<String>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .files
            .lock()
            .expect("锁")
            .get(&text_key(path))
            .map(|b| String::from_utf8_lossy(b).into_owned()))
    }

    fn write_text(&self, path: &std::path::Path, text: &str) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.files
            .lock()
            .expect("锁")
            .insert(text_key(path), text.as_bytes().to_vec());
        Ok(())
    }

    fn stat_under(&self, root: &std::path::Path, rel: &str) -> Result<Option<u64>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .files
            .lock()
            .expect("锁")
            .get(&ws_key(root, rel))
            .map(|v| v.len() as u64))
    }

    fn scan_under(
        &self,
        root: &std::path::Path,
        rel: &str,
        preview: Option<usize>,
    ) -> Result<Option<FileVersion>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let files = self.files.lock().expect("锁");
        Ok(files
            .get(&ws_key(root, rel))
            .map(|bytes| scan_bytes(bytes, preview)))
    }

    fn stat_object(&self, store: &std::path::Path, hash: &str) -> Result<u64, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.objects
            .lock()
            .expect("锁")
            .get(&ws_key(store, hash))
            .map(|v| v.len() as u64)
            .ok_or_else(|| format!("对象不存在：{}", hash))
    }

    fn scan_object(
        &self,
        store: &std::path::Path,
        hash: &str,
        preview: Option<usize>,
    ) -> Result<FileVersion, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.objects
            .lock()
            .expect("锁")
            .get(&ws_key(store, hash))
            .map(|bytes| scan_bytes(bytes, preview))
            .ok_or_else(|| format!("对象不存在：{}", hash))
    }

    fn ingest_under(
        &self,
        store: &std::path::Path,
        root: &std::path::Path,
        rel: &str,
        expected_hash: &str,
        max_bytes: u64,
    ) -> Result<u64, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("ingest_under")?;
        let bytes = self
            .files
            .lock()
            .expect("锁")
            .get(&ws_key(root, rel))
            .cloned()
            .ok_or_else(|| format!("沙箱里没有：{}", rel))?;
        if bytes.len() as u64 > max_bytes {
            return Err(format!(
                "文件超过单文件上限（{} 字节 > {} 字节）：{}",
                bytes.len(),
                max_bytes,
                rel
            ));
        }
        let scanned = scan_bytes(&bytes, None);
        if scanned.hash != expected_hash {
            return Err(format!("文件在提交过程中被改动，请重试：{}", rel));
        }
        self.objects
            .lock()
            .expect("锁")
            .entry(ws_key(store, expected_hash))
            .or_insert(bytes);
        Ok(scanned.size)
    }

    fn copy_object_to_under(
        &self,
        store: &std::path::Path,
        hash: &str,
        root: &std::path::Path,
        rel: &str,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("copy_object_to_under")?;
        self.enter_key(
            "copy_object_to_under",
            &format!("{}|{}", root.to_string_lossy(), rel),
        )?;
        let bytes = self
            .objects
            .lock()
            .expect("锁")
            .get(&ws_key(store, hash))
            .cloned()
            .ok_or_else(|| format!("对象不存在：{}", hash))?;
        self.files
            .lock()
            .expect("锁")
            .insert(ws_key(root, rel), bytes);
        Ok(())
    }

    fn copy_under_to_under(
        &self,
        from_root: &std::path::Path,
        from_rel: &str,
        to_root: &std::path::Path,
        to_rel: &str,
        expected_hash: &str,
    ) -> Result<u64, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("copy_under_to_under")?;
        self.enter_key(
            "copy_under_to_under",
            &format!("{}|{}", from_root.to_string_lossy(), from_rel),
        )?;
        let bytes = self
            .files
            .lock()
            .expect("锁")
            .get(&ws_key(from_root, from_rel))
            .cloned()
            .ok_or_else(|| format!("源文件不存在：{}", from_rel))?;
        let scanned = scan_bytes(&bytes, None);
        if scanned.hash != expected_hash {
            return Err(format!("源文件在复制过程中被改动，请重试：{}", from_rel));
        }
        self.files
            .lock()
            .expect("锁")
            .insert(ws_key(to_root, to_rel), bytes);
        Ok(scanned.size)
    }

    fn head(&self, store: &std::path::Path) -> Result<Option<u64>, String> {
        Ok(self.read_ref(store, "main")?.and_then(|r| r.target))
    }

    fn set_head(&self, store: &std::path::Path, id: u64) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("set_head")?;
        let mut r = self.read_ref(store, "main")?.unwrap_or(
            crate::units::business::versions::domain::workstore::Ref {
                kind: crate::units::business::versions::domain::workstore::RefKind::Main,
                target: None,
            },
        );
        r.target = Some(id);
        self.write_ref(store, "main", &r)
    }

    fn clear_head(&self, store: &std::path::Path) -> Result<(), String> {
        self.remove_ref(store, "main")
    }

    fn read_ref(
        &self,
        store: &std::path::Path,
        name: &str,
    ) -> Result<Option<crate::units::business::versions::domain::workstore::Ref>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .refs
            .lock()
            .expect("锁")
            .get(&ws_key(store, name))
            .cloned())
    }

    fn write_ref(
        &self,
        store: &std::path::Path,
        name: &str,
        r: &crate::units::business::versions::domain::workstore::Ref,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_ref")?;
        self.refs
            .lock()
            .expect("锁")
            .insert(ws_key(store, name), r.clone());
        Ok(())
    }

    fn list_refs(
        &self,
        store: &std::path::Path,
    ) -> Result<BTreeMap<String, crate::units::business::versions::domain::workstore::Ref>, String>
    {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let prefix = format!("{}|", store.to_string_lossy());
        let refs = self.refs.lock().expect("锁");
        let mut out = BTreeMap::new();
        for (k, v) in refs.iter() {
            if let Some(name) = k.strip_prefix(&prefix) {
                out.insert(name.to_string(), v.clone());
            }
        }
        Ok(out)
    }

    fn remove_ref(&self, store: &std::path::Path, name: &str) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.refs.lock().expect("锁").remove(&ws_key(store, name));
        Ok(())
    }

    fn read_commit(
        &self,
        store: &std::path::Path,
        id: u64,
    ) -> Result<Option<crate::units::business::versions::domain::workstore::Commit>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .commits
            .lock()
            .expect("锁")
            .get(&ws_key(store, &id.to_string()))
            .cloned())
    }

    fn write_commit(
        &self,
        store: &std::path::Path,
        commit: &crate::units::business::versions::domain::workstore::Commit,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_commit")?;
        self.commits
            .lock()
            .expect("锁")
            .insert(ws_key(store, &commit.id.to_string()), commit.clone());
        Ok(())
    }

    fn list_commits(&self, store: &std::path::Path) -> Result<Vec<u64>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        let prefix = format!("{}|", store.to_string_lossy());
        let commits = self.commits.lock().expect("锁");
        let mut ids: Vec<u64> = commits
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix)?.parse::<u64>().ok())
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }

    fn read_index(
        &self,
        store: &std::path::Path,
        agent: &str,
    ) -> Result<crate::units::business::versions::domain::workstore::Index, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .index
            .lock()
            .expect("锁")
            .get(&ws_key(store, agent))
            .cloned()
            .unwrap_or_default())
    }

    fn write_index(
        &self,
        store: &std::path::Path,
        agent: &str,
        index: &crate::units::business::versions::domain::workstore::Index,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_index")?;
        self.index
            .lock()
            .expect("锁")
            .insert(ws_key(store, agent), index.clone());
        Ok(())
    }

    fn read_stage(
        &self,
        store: &std::path::Path,
        key: &str,
    ) -> Result<Option<crate::units::business::versions::domain::workstore::Stage>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .stages
            .lock()
            .expect("锁")
            .get(&ws_key(store, key))
            .cloned())
    }

    fn write_stage(
        &self,
        store: &std::path::Path,
        key: &str,
        stage: &crate::units::business::versions::domain::workstore::Stage,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_stage")?;
        self.stages
            .lock()
            .expect("锁")
            .insert(ws_key(store, key), stage.clone());
        Ok(())
    }

    fn read_anchors(
        &self,
        store: &std::path::Path,
        session: &str,
    ) -> Result<BTreeMap<u64, crate::units::business::versions::domain::workstore::Anchor>, String>
    {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .anchors
            .lock()
            .expect("锁")
            .get(&ws_key(store, session))
            .cloned()
            .unwrap_or_default())
    }

    fn write_anchors(
        &self,
        store: &std::path::Path,
        session: &str,
        anchors: &BTreeMap<u64, crate::units::business::versions::domain::workstore::Anchor>,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_anchors")?;
        self.anchors
            .lock()
            .expect("锁")
            .insert(ws_key(store, session), anchors.clone());
        Ok(())
    }

    fn write_object(
        &self,
        store: &std::path::Path,
        hash: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_object")?;
        self.objects
            .lock()
            .expect("锁")
            .entry(ws_key(store, hash))
            .or_insert_with(|| bytes.to_vec());
        Ok(())
    }

    fn read_object(&self, store: &std::path::Path, hash: &str) -> Result<Vec<u8>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("read_object")?;
        self.objects
            .lock()
            .expect("锁")
            .get(&ws_key(store, hash))
            .cloned()
            .ok_or_else(|| format!("对象不存在：{}", hash))
    }

    fn lock(&self, _store: &std::path::Path) -> Result<Option<std::fs::File>, String> {
        self.enter("lock")?;
        Ok(None)
    }

    fn read_pending(
        &self,
        store: &std::path::Path,
    ) -> Result<Option<crate::units::business::versions::domain::workstore::Pending>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .pending
            .lock()
            .expect("锁")
            .get(&store.to_string_lossy().to_string())
            .cloned())
    }

    fn write_pending(
        &self,
        store: &std::path::Path,
        pending: &crate::units::business::versions::domain::workstore::Pending,
    ) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_pending")?;
        self.pending
            .lock()
            .expect("锁")
            .insert(store.to_string_lossy().to_string(), pending.clone());
        Ok(())
    }

    fn clear_pending(&self, store: &std::path::Path) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("clear_pending")?;
        self.pending
            .lock()
            .expect("锁")
            .remove(&store.to_string_lossy().to_string());
        Ok(())
    }

    fn read_next_id(&self, store: &std::path::Path) -> Result<Option<u64>, String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        Ok(self
            .next_ids
            .lock()
            .expect("锁")
            .get(&store.to_string_lossy().to_string())
            .copied())
    }

    fn write_next_id(&self, store: &std::path::Path, id: u64) -> Result<(), String> {
        if let Some(m) = &self.fail {
            return Err(m.clone());
        }
        self.enter("write_next_id")?;
        self.next_ids
            .lock()
            .expect("锁")
            .insert(store.to_string_lossy().to_string(), id);
        Ok(())
    }
}

/// 目的：内存文件系统：内置文件工具的读写落在这里（测试可断言内容与越界拒绝）。
#[derive(Default)]
pub(crate) struct InMemorySysIo {
    pub(crate) files: Mutex<BTreeMap<String, String>>,
    pub(crate) fail: Option<String>,
    // 只在指定路径上失败：事务用例据此让"第 2 个文件"失败，验证前面的不会被留下。
    pub(crate) fail_paths: Mutex<BTreeSet<String>>,
    // 读取标注：模拟"超过单次上限"与"含非法 UTF-8"的文件（工具必须如实标注，而不是照改）。
    pub(crate) lossy: bool,
    pub(crate) cut: bool,
    // 并发观测：**同时在读**的调用数与其峰值——并发用例据此断言"真的并发"（串行绝不会重叠）。
    pub(crate) active: AtomicUsize,
    pub(crate) peak: AtomicUsize,
    // 每次读取的固定耗时（毫秒）：给并发留出可观测的窗口。
    pub(crate) delay_ms: u64,
    // 指定文件的额外耗时：用来构造"后发的先完成"，验结果仍按原始顺序回填。
    pub(crate) extra: Mutex<BTreeMap<String, u64>>,
    // 卷余量 (总, 剩余)：work_clone 磁盘守卫用例据此设值；None = 取不到（跳过守卫）。
    pub(crate) volume: Option<(u64, u64)>,
}
