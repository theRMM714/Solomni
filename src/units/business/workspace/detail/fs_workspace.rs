//! 目的：工作区落盘——`data/workspaces/<工作区>/` 下的记录、共享区、版本库与会话树。
//! 管：`workspace.yaml` 的读写与清点、目录骨架、每棵树的沙箱目录、共享区文件的读取、文件清单与用量。
//! 不管：版本库提交语义（在 versions 单元）与会话 meta 的读写（在 session）；策略语义（在 workbench）。
//! 联动：由 workspace 的 service.rs 持有（R12）；布局见 docs/session/session-model.md；写盘一律经内核的文件事务。

use super::workspace_model::{WorkspaceModel, WorkspaceTiming, read_record};
use crate::kernel::api::fs::{self, Expect};
use crate::units::business::workbench::api::{AreaUsage, WorkFiles, WorkRoots, WorkUsage};
use crate::units::business::workspace::domain::entity::{
    WorkSnip, WorkspaceSnapshot, WorkspaceTop,
};
use crate::units::business::workspace::domain::topology;
use crate::units::business::workspace::ports::WorkspaceStore;
use crate::units::pure::layout::api as layout;
use solomni_work::{LocalBackend, WorkService};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 每个根最多列这么多条（超出即截断；@ 菜单不需要无限长，也避免大目录拖慢前端）。
const MAX_LISTED: usize = 300;

/// 用量结果的内存缓存时长：前端在 `@` 菜单与删除确认里取用量，短时间重复取不必重走整棵树。
/// 写路径不做逐写失效——陈旧上界就是这个 TTL。
const USAGE_TTL: Duration = Duration::from_secs(2);

/// 目的：路径本身是不是链接 / 联接（不跟随）。用量统计只数它本身，不递归进去。
///   跟随会重复计数（链接与真身各算一次），自指链接还会成环；`symlink_metadata` 只看链接本身。
fn is_link(path: &Path) -> bool {
    crate::kernel::api::fs::is_link(path)
}

/// 递归累加一个区的文件数与字节（目录不计；链接按一个文件计、不跟随；单个文件 stat 失败按 0 计，不因此挡下整次统计）。
fn collect_usage(root: &Path, files: &mut usize, bytes: &mut u64) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if e.file_name() == std::ffi::OsStr::new(".work") {
            continue;
        }
        if is_link(&p) {
            *files += 1;
            *bytes += std::fs::symlink_metadata(&p).map(|m| m.len()).unwrap_or(0);
            continue;
        }
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            collect_usage(&p, files, bytes);
        } else {
            *files += 1;
            *bytes += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        }
    }
}

fn area_usage(root: &Path) -> AreaUsage {
    let mut files = 0usize;
    let mut bytes = 0u64;
    collect_usage(root, &mut files, &mut bytes);
    AreaUsage { files, bytes }
}

pub struct FsWorkspace {
    /// 工作区根（数据根的 workspaces/）。
    roots: PathBuf,
    /// 用量缓存：工作区 + 树 + agents → (取数时刻, 结果)。只读路径，过 TTL 重算。
    usage: Mutex<HashMap<String, (Instant, WorkUsage)>>,
    /// 缓存时长（测试可缩短；产品固定 `USAGE_TTL`）。
    usage_ttl: Duration,
    /// 工作区记录 / 树名目录索引的共享不可变快照读模型。
    model: WorkspaceModel,
}

impl FsWorkspace {
    pub fn new(workspaces: PathBuf) -> FsWorkspace {
        Self::with_timing(workspaces, WorkspaceTiming::default())
    }

    /// 目的：测试可缩短对账 / 防抖节拍的构造（产品走默认 `WorkspaceTiming`）。
    pub(crate) fn with_timing(workspaces: PathBuf, timing: WorkspaceTiming) -> FsWorkspace {
        FsWorkspace {
            roots: workspaces.clone(),
            usage: Mutex::new(HashMap::new()),
            usage_ttl: USAGE_TTL,
            model: WorkspaceModel::new(workspaces, timing),
        }
    }

    /// 目的：本适配器与版本服务共用的 work 根登记目录（放在产品 data 目录内）。
    pub fn work_state_dir(&self) -> PathBuf {
        self.roots
            .parent()
            .map(|p| p.join(".work-state"))
            .unwrap_or_else(|| self.roots.join(".work-state"))
    }

    fn work_service(&self) -> WorkService {
        WorkService::with_backend(Arc::new(LocalBackend::with_state_root(
            self.work_state_dir(),
        )))
    }

    fn dir(&self, workspace: &str) -> PathBuf {
        self.roots.join(workspace)
    }
}

/// 锁文件名的稳定摘要：只求同一文本得到同一名字，不承担版本库的内容寻址。
#[allow(dead_code)]
fn lock_key(text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}

impl WorkspaceStore for FsWorkspace {
    fn persistent(&self) -> bool {
        true
    }

    fn list(&self) -> Result<Vec<WorkspaceTop>, String> {
        let entries = match std::fs::read_dir(&self.roots) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(format!("清点工作区失败（{}）：{}", self.roots.display(), e));
            }
        };
        let mut list = Vec::new();
        for e in entries.flatten() {
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let Some(id) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !topology::meta_file(&e.path()).is_file() {
                continue;
            }
            list.push(self.read(&id)?);
        }
        list.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(list)
    }

    fn snapshot(&self) -> Result<Arc<WorkspaceSnapshot>, String> {
        self.model.snapshot()
    }

    fn read(&self, workspace: &str) -> Result<WorkspaceTop, String> {
        read_record(&self.dir(workspace), workspace)
    }

    fn exists(&self, workspace: &str) -> bool {
        topology::meta_file(&self.dir(workspace)).is_file()
    }

    fn write(&self, top: &WorkspaceTop) -> Result<(), String> {
        let dir = self.dir(&top.id);
        fs::ensure_dir(&dir).map_err(|fault| fault.message)?;
        let text =
            yaml_serde::to_string(top).map_err(|e| format!("工作区记录序列化失败：{}", e))?;
        let path = topology::meta_file(&dir);
        fs::write(None, &path, text.as_bytes(), Expect::Any).map_err(|fault| {
            format!("写工作区记录失败（{}）：{}", path.display(), fault.message)
        })?;
        self.model.apply_upsert(top);
        Ok(())
    }

    fn prepare(&self, top: &WorkspaceTop, store: bool) -> Result<(), String> {
        let dir = self.dir(&top.id);
        fs::ensure_dir(&dir).map_err(|fault| fault.message)?;
        // 绑了外部根时产品内不建空 work/：共享区就是用户那个目录。
        if !top.external() {
            fs::ensure_dir(&topology::work(&dir))
                .map_err(|fault| format!("建共享区失败：{}", fault.message))?;
        }
        fs::ensure_dir(&topology::trees(&dir))
            .map_err(|fault| format!("建会话树目录失败：{}", fault.message))?;
        // 过滤规则要早于首次导入落地：规则只有一处（版本库目录里），导入与检索面看到同一份名单。
        // 不版本化的工作区没有版本库目录，也就没有名单文件——检索面读不到即退回种子（见 tools 的 grep）。
        if store {
            let store_dir = topology::store(&dir);
            let shared = topology::shared(top, &dir);
            self.work_service()
                .init(&store_dir, &shared)
                .map_err(|e| format!("初始化工作区 work 失败：{e}"))?;
        }
        Ok(())
    }

    fn remove(&self, workspace: &str) -> Result<(), String> {
        // 只删产品自己建的目录；外部根是用户的，永远不碰。
        fs::remove_tree(&self.dir(workspace))
            .map_err(|fault| format!("删工作区目录失败（{}）：{}", workspace, fault.message))?;
        self.model.apply_remove(workspace);
        Ok(())
    }

    fn trees(&self, workspace: &str) -> Result<Vec<String>, String> {
        let dir = topology::trees(&self.dir(workspace));
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(format!("清点会话树失败（{}）：{}", dir.display(), e));
            }
        };
        let mut list: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        list.sort();
        Ok(list)
    }

    fn ensure_tree(&self, top: &WorkspaceTop, tree: &str, agents: &[String]) -> Result<(), String> {
        let dir = self.dir(&top.id);
        let base = topology::tree(&dir, tree);
        fs::ensure_dir(&base).map_err(|fault| format!("建会话树失败：{}", fault.message))?;
        for a in agents {
            fs::ensure_dir(&base.join(a))
                .map_err(|fault| format!("建 agent 沙箱失败：{}", fault.message))?;
        }
        let work = self.work_service();
        let primary = topology::store(&dir);
        let shared = topology::shared(top, &dir);
        work.init(&primary, &shared)
            .map_err(|e| format!("初始化工作区 work 失败：{e}"))?;
        let upstream = crate::kernel::api::path::slash(&primary);
        for a in agents {
            let home = topology::session_work(&dir, tree, a);
            let sandbox = base.join(a);
            work.init(&home, &sandbox)
                .map_err(|e| format!("初始化会话 work 失败：{e}"))?;
            work.set_upstream(&home, Some(&upstream))
                .map_err(|e| format!("设置会话 work 上游失败：{e}"))?;
            solomni_work::endpoint::install_shims(&sandbox)
                .map_err(|e| format!("安装会话 work 端点入口失败：{e}"))?;
        }
        self.model.apply_tree(&top.id, tree, true);
        Ok(())
    }

    fn discard_tree(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        _agents: &[String],
    ) -> Result<(), String> {
        // 删一棵会话树的全部落点：私沙树、所有 agent 的会话 work 实例、锚点索引。
        // 主 work、共享区（可能有用户文件）与工作区记录属于整个工作区，不在这里清。
        let dir = self.dir(&top.id);
        let targets = [
            ("私沙树", topology::tree(&dir, tree)),
            ("会话 work 实例", topology::works(&dir).join(tree)),
            (
                "锚点索引",
                topology::anchors(&dir).join(format!("{tree}.json")),
            ),
        ];
        let mut leftovers = Vec::new();
        for (label, path) in targets {
            if let Err(fault) = fs::remove_tree(&path) {
                leftovers.push(format!("{label}（{}）：{}", path.display(), fault.message));
            }
        }
        if leftovers.is_empty() {
            self.model.apply_tree(&top.id, tree, false);
            Ok(())
        } else {
            Err(format!("会话树 {tree} 未清干净：{}", leftovers.join("；")))
        }
    }

    fn tree_roots(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkRoots, String> {
        let dir = self.dir(&top.id);
        let base = topology::tree(&dir, tree);
        let mut map = BTreeMap::new();
        for a in agents {
            map.insert(a.clone(), base.join(a));
        }
        Ok(WorkRoots {
            shared: self.shared_root(top)?,
            workspace_root: dir.clone(),
            tree_root: base,
            agents: map,
            store: topology::store(&dir),
        })
    }

    fn tree_files(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkFiles, String> {
        let base = topology::tree(&self.dir(&top.id), tree);
        let mut work = Vec::new();
        super::walk::collect(&self.shared_root(top)?, &mut work, "", None, MAX_LISTED);
        let mut map = BTreeMap::new();
        for a in agents {
            let mut files = Vec::new();
            super::walk::collect(&base.join(a), &mut files, "", None, MAX_LISTED);
            map.insert(a.clone(), files);
        }
        Ok(WorkFiles { work, agents: map })
    }

    fn tree_usage(
        &self,
        top: &WorkspaceTop,
        tree: &str,
        agents: &[String],
    ) -> Result<WorkUsage, String> {
        // 同一工作区 + 同一棵树 + 同一 agent 清单在 TTL 内复用结果；前端可能同时开 `@` 菜单与删除确认。
        let key = format!("{}\u{0}{}\u{0}{}", top.id, tree, agents.join("\u{0}"));
        let cache = || self.usage.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, value)) = cache().get(&key)
            && at.elapsed() < self.usage_ttl
        {
            return Ok(value.clone());
        }
        let base = topology::tree(&self.dir(&top.id), tree);
        let work = area_usage(&self.shared_root(top)?);
        let mut map = BTreeMap::new();
        for a in agents {
            map.insert(a.clone(), area_usage(&base.join(a)));
        }
        let usage = WorkUsage::total(work, map);
        cache().insert(key, (Instant::now(), usage.clone()));
        Ok(usage)
    }

    fn write_work(&self, top: &WorkspaceTop, name: &str, bytes: &[u8]) -> Result<(), String> {
        // name 已由 runtime 净化（策略在 runtime）；这里只负责落盘。
        let shared = self.shared_root(top)?;
        if !top.external() {
            fs::ensure_dir(&shared).map_err(|fault| fault.message)?;
        }
        fs::write(None, &shared.join(name), bytes, Expect::Any)
            .map(|_| ())
            .map_err(|fault| format!("写入 work 失败：{}", fault.message))
    }

    fn work_has(&self, top: &WorkspaceTop, name: &str) -> bool {
        self.shared_root(top)
            .map(|shared| shared.join(name).exists())
            .unwrap_or(false)
    }

    fn write_work_from(&self, top: &WorkspaceTop, name: &str, source: &Path) -> Result<(), String> {
        let shared = self.shared_root(top)?;
        if !top.external() {
            fs::ensure_dir(&shared).map_err(|fault| fault.message)?;
        }
        let dest = shared.join(name);
        let mut src = std::fs::File::open(source)
            .map_err(|e| format!("读上传暂存文件失败 {}：{e}", source.display()))?;
        fs::stream_into(None, &dest, false, "写共享区", |sink| {
            std::io::copy(&mut src, sink)
                .map(|_| ())
                .map_err(|e| fs::Fault::new(fs::FS_IO, format!("写共享区失败：{e}")))
        })
        .map(|_| ())
        .map_err(|fault| format!("写入 work 失败：{}", fault.message))
    }

    fn read_work(
        &self,
        top: &WorkspaceTop,
        rel: &str,
        cap: u64,
    ) -> Result<Option<WorkSnip>, String> {
        let shared = self.shared_root(top)?;
        // 斜杠相对写法按**组件**拼（不把 `/` 写进字符串再拼），空组件 / `.` / `..` 一律拒。
        let mut path = shared.clone();
        for c in rel.split('/') {
            if c.is_empty() || c == "." || c == ".." {
                return Err(format!("共享区路径写法不合法：{rel}"));
            }
            path = path.join(c);
        }
        // 只认普通文件：符号链接与目录都当"没有"——不把越界的口子留在跟随链接上。
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => m,
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("读共享区文件失败（{}）：{}", path.display(), e)),
        };
        // 流式读：整份喂给 SHA-256，正文只留前 `cap` 字节——大文件不整个进内存，指纹又覆盖全文。
        let mut file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("读共享区文件失败（{}）：{}", path.display(), e)),
        };
        use std::io::Read;
        let mut digest = crate::kernel::api::hash::Sha256::new();
        let mut bytes: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let n = match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("读共享区文件失败（{}）：{}", path.display(), e)),
            };
            digest.update(&chunk[..n]);
            let room = (cap as usize).saturating_sub(bytes.len());
            bytes.extend_from_slice(&chunk[..room.min(n)]);
        }
        Ok(Some(WorkSnip {
            truncated: (bytes.len() as u64) < meta.len(),
            size: meta.len(),
            sha256: digest.finish_hex(),
            bytes,
        }))
    }

    fn shared_lock_path(&self, top: &WorkspaceTop) -> Result<Option<PathBuf>, String> {
        if !top.external() {
            return Ok(None);
        }
        let shared = self.shared_root(top)?;
        let canonical = shared
            .canonicalize()
            .map_err(|e| format!("工作区不可达：{}（{}）", shared.display(), e))?;
        // 锁放在产品侧（data/state/locks），不写用户目录；键按**落点身份**——同一物理目录的 UNC 写法、
        // 映射盘写法与盘符写法因此共用一把锁（取不到文件 id 时退回规范化文本）。
        let key = crate::kernel::api::locus::locus_of(&canonical)
            .map(|l| l.key())
            .unwrap_or_else(|_| canonical.to_string_lossy().into_owned());
        let product = self.roots.parent().unwrap_or(&self.roots);
        let dir = layout::locks(product);
        fs::ensure_dir(&dir).map_err(|fault| fault.message)?;
        Ok(Some(dir.join(format!("workspace-{}.lock", lock_key(&key)))))
    }

    fn root_missing(&self, workspace: &str) -> bool {
        let Ok(snapshot) = self.model.snapshot() else {
            return false;
        };
        let Ok(top) = snapshot.read(workspace) else {
            return false;
        };
        let Some(root) = top.root.as_ref() else {
            return false;
        };
        let native = crate::kernel::api::path::native(root);
        // 与 shared_root() 同一判据：元数据取不到或不是目录 = 失联（记录仍在，共享区操作会如实报错）。
        !std::fs::metadata(&native)
            .map(|m| m.is_dir())
            .unwrap_or(false)
    }

    fn shared_root(&self, top: &WorkspaceTop) -> Result<PathBuf, String> {
        let root = topology::shared(top, &self.dir(&top.id));
        let native = crate::kernel::api::path::native(&root);
        if !top.external() {
            return Ok(native);
        }
        // 外部根可能被用户移走 / 删除：工作区记录仍在，但一切共享区操作如实报错。
        let meta = std::fs::metadata(&native)
            .map_err(|e| format!("工作区已不存在：{}（{}）", native.display(), e))?;
        if !meta.is_dir() {
            return Err(format!("工作区已不是目录：{}", native.display()));
        }
        Ok(native)
    }
}
