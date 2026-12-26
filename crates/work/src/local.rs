//! 目的：内置本地后端——把 `.work` 实例目录（配置 + 单分支对象库）落到文件系统。
//! 管：初始化/打开、根占用登记、暂存、提交、推送/拉取、历史、差异、恢复、过滤、自动提交与导入。
//! 不管：产品会话与工作区；CLI 渲染；未来 Git 后端的实现。
//! 联动：api.rs 的 DTO、backend.rs 的契约、asset 的分块资产、util/merge/rules 的纯逻辑与 `solomni-diff` 的差异渲染。

use crate::api::*;
use crate::asset::*;
use crate::backend::Backend;
use crate::merge::{Tree, merge_attempt, plan_merge};
use crate::rules::{self, Rules, WORKIGNORE, WORKIGNORE_SEED};
use crate::util::*;
use serde::{Deserialize, Serialize};
use solomni_diff::{diff_text, render_hunks};
use solomni_kernel::kernel::api::hash::content_hash;
use solomni_kernel::kernel::api::lock::lock_within;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const CONFIG: &str = "config.yaml";
const HEAD: &str = "head";
const STAGE: &str = "stage.json";
const REPLAY: &str = "replay.json";
const SYNC_BASE: &str = "sync-base";
const OBJECTS: &str = "objects";
const COMMITS: &str = "commits";
const LOCK: &str = "lock";
const REGISTRY_WAIT_SECS: u64 = 10;
const MAX_IMPORT_FILES: usize = 2000;
const MAX_IMPORT_BYTES: u64 = 256 * 1024 * 1024;

/// 目的：暂停中的重放方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Push,
    Pull,
}

impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Direction::Push => "push",
            Direction::Pull => "pull",
        }
    }
}

/// 目的：暂停中的逐提交重放状态——前缀新头、剩余提交、当前冲突树与手工解决记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReplayState {
    direction: Direction,
    remaining: Vec<u64>,
    new_head: Option<u64>,
    current_tree: Tree,
    base_tree: Tree,
    mine_tree: Tree,
    theirs_tree: Tree,
    conflicts: Vec<String>,
    resolved: BTreeSet<String>,
    initial_up_head: Option<u64>,
    old_up_tree: Tree,
    worktree_tree: Tree,
    replayed: usize,
}

struct ReplayOutcome {
    new_head: Option<u64>,
    new_tree: Tree,
    changes: Vec<Change>,
    replayed: usize,
    old_up_tree: Tree,
    worktree_tree: Tree,
}

/// 目的：内置本地后端；op_gate 让本进程内的写用例串行，跨进程写由每个实例的 lock 文件保护。
pub struct LocalBackend {
    max_asset_bytes: u64,
    chunk_threshold: u64,
    chunk_bytes: u64,
    op_gate: Mutex<()>,
    /// 目的：跨进程根占用登记目录；None = 用户状态目录（CLI 默认），产品可注入项目内目录。
    state_root: Option<PathBuf>,
}

impl Default for LocalBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalBackend {
    pub fn new() -> Self {
        LocalBackend {
            max_asset_bytes: MAX_ASSET_BYTES,
            chunk_threshold: CHUNK_THRESHOLD_BYTES,
            chunk_bytes: CHUNK_BYTES,
            op_gate: Mutex::new(()),
            state_root: None,
        }
    }

    pub fn with_max_asset_bytes(max: u64) -> Self {
        LocalBackend {
            max_asset_bytes: max,
            chunk_threshold: CHUNK_THRESHOLD_BYTES,
            chunk_bytes: CHUNK_BYTES,
            op_gate: Mutex::new(()),
            state_root: None,
        }
    }

    /// 目的：把根占用登记固定到调用方指定的目录（产品把运行状态收在项目内时用）。
    pub fn with_state_root(state_root: PathBuf) -> Self {
        LocalBackend {
            max_asset_bytes: MAX_ASSET_BYTES,
            chunk_threshold: CHUNK_THRESHOLD_BYTES,
            chunk_bytes: CHUNK_BYTES,
            op_gate: Mutex::new(()),
            state_root: Some(state_root),
        }
    }

    /// 目的：产品/测试同时指定单文件上限与根登记目录。
    pub fn with_max_asset_bytes_and_state(max: u64, state_root: PathBuf) -> Self {
        LocalBackend {
            max_asset_bytes: max,
            chunk_threshold: CHUNK_THRESHOLD_BYTES,
            chunk_bytes: CHUNK_BYTES,
            op_gate: Mutex::new(()),
            state_root: Some(state_root),
        }
    }

    /// 目的：测试可以缩小分块阈值与块大小，让普通小样本也走分块清单路径。
    pub fn with_chunk_limits(mut self, threshold: u64, chunk_bytes: u64) -> Self {
        self.chunk_threshold = threshold;
        self.chunk_bytes = chunk_bytes;
        self
    }

    /// 目的：测试同时缩小单文件上限、分块阈值与块大小（覆盖超限拒绝与分块路径）。
    pub fn with_asset_limits(mut self, max: u64, threshold: u64, chunk_bytes: u64) -> Self {
        self.max_asset_bytes = max;
        self.chunk_threshold = threshold;
        self.chunk_bytes = chunk_bytes;
        self
    }

    /// 目的：给一组实例按路径排序取跨进程文件锁；同一进程内先过 op_gate。
    fn lock_homes<'a>(
        &'a self,
        homes: &[PathBuf],
    ) -> Result<(std::sync::MutexGuard<'a, ()>, Vec<fs::File>), String> {
        let gate = self.op_gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut unique: Vec<PathBuf> = homes.to_vec();
        unique.sort();
        unique.dedup();
        let mut files = Vec::new();
        for home in unique {
            fs::create_dir_all(&home)
                .map_err(|e| format!("建 work 目录失败 {}：{}", home.display(), e))?;
            let file = lock_within(
                &home.join(LOCK),
                Duration::from_secs(REGISTRY_WAIT_SECS),
                "work",
            )?;
            files.push(file);
        }
        Ok((gate, files))
    }

    fn read_meta(home: &Path) -> Result<WorkMeta, String> {
        let path = home.join(CONFIG);
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("不是 work 实例（读不到 {}）：{}", path.display(), e))?;
        let meta: WorkMeta = yaml_serde::from_str(&text)
            .map_err(|e| format!("work 配置非法（{}）：{}", path.display(), e))?;
        if meta.version != 1 {
            return Err(format!("不支持的 work 配置版本：{}", meta.version));
        }
        if meta.root.trim().is_empty() {
            return Err("work 配置缺少本分支根目录（root）".to_string());
        }
        Ok(meta)
    }

    fn write_meta(&self, home: &Path, meta: &WorkMeta) -> Result<(), String> {
        let text = yaml_serde::to_string(meta).map_err(|e| format!("写 work 配置失败：{}", e))?;
        atomic_write(&home.join(CONFIG), text.as_bytes())
    }

    fn root_of(meta: &WorkMeta) -> PathBuf {
        PathBuf::from(&meta.root)
    }

    fn ensure_root_exists(root: &Path) -> Result<PathBuf, String> {
        if root.exists() {
            if !root.is_dir() {
                return Err(format!("本分支根目录不是目录：{}", root.display()));
            }
        } else {
            fs::create_dir_all(root)
                .map_err(|e| format!("建本分支根目录失败 {}：{}", root.display(), e))?;
        }
        absolute(root)
    }

    fn head(home: &Path) -> Result<Option<u64>, String> {
        let path = home.join(HEAD);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let t = text.trim();
                if t.is_empty() {
                    Ok(None)
                } else {
                    t.parse::<u64>()
                        .map(Some)
                        .map_err(|_| format!("提交头文件非法：{}", path.display()))
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读提交头失败：{}", e)),
        }
    }

    fn set_head(home: &Path, head: Option<u64>) -> Result<(), String> {
        let path = home.join(HEAD);
        match head {
            Some(id) => atomic_write(&path, format!("{id}\n").as_bytes()),
            None => match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("清提交头失败：{}", e)),
            },
        }
    }

    fn sync_base(home: &Path) -> Result<Option<u64>, String> {
        let path = home.join(SYNC_BASE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let t = text.trim();
                if t.is_empty() {
                    Ok(None)
                } else {
                    t.parse::<u64>()
                        .map(Some)
                        .map_err(|_| format!("同步基线文件非法：{}", path.display()))
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读同步基线失败：{e}")),
        }
    }

    fn set_sync_base(home: &Path, base: Option<u64>) -> Result<(), String> {
        let path = home.join(SYNC_BASE);
        match base {
            Some(id) => atomic_write(&path, format!("{id}\n").as_bytes()),
            None => match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("清同步基线失败：{e}")),
            },
        }
    }

    fn local_only(home: &Path, head: Option<u64>) -> Result<(Vec<u64>, Option<u64>), String> {
        let chain = Self::chain(home, head)?;
        let base = Self::sync_base(home)?;
        let end = match base {
            Some(id) => chain
                .iter()
                .position(|c| *c == id)
                .ok_or_else(|| format!("同步基线提交 {id} 不在本分支历史中：先执行 work pull"))?,
            None => chain.len(),
        };
        let mut local = chain[..end].to_vec();
        local.reverse();
        Ok((local, base))
    }

    fn prune_history(home: &Path, head: Option<u64>) -> Result<(), String> {
        let keep = Self::ancestors(home, head)?;
        let dir = home.join(COMMITS);
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("读提交目录失败：{e}")),
        };
        for entry in entries {
            let entry = entry.map_err(|e| format!("读提交目录项失败：{e}"))?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(id) = u64::from_str_radix(stem, 16) else {
                continue;
            };
            if keep.contains(&id) {
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("清理旧提交 {id} 失败：{e}")),
            }
        }
        Ok(())
    }

    fn commit_path(home: &Path, id: u64) -> PathBuf {
        home.join(COMMITS).join(format!("{id:016x}.json"))
    }

    fn read_commit(home: &Path, id: u64) -> Result<Option<Commit>, String> {
        let path = Self::commit_path(home, id);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let c: Commit = serde_json::from_str(&text)
                    .map_err(|e| format!("提交记录非法（{}）：{}", path.display(), e))?;
                Ok(Some(c))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读提交记录失败：{}", e)),
        }
    }

    fn write_commit(home: &Path, commit: &Commit) -> Result<(), String> {
        let dir = home.join(COMMITS);
        fs::create_dir_all(&dir).map_err(|e| format!("建提交目录失败：{}", e))?;
        let path = Self::commit_path(home, commit.id);
        if path.exists() {
            return Ok(());
        }
        let text = serde_json::to_vec(commit).map_err(|e| format!("序列化提交失败：{}", e))?;
        atomic_write(&path, &text)
    }

    fn all_commits(home: &Path) -> Result<Vec<Commit>, String> {
        let dir = home.join(COMMITS);
        let mut out = Vec::new();
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(format!("读提交目录失败：{}", e)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| format!("读提交目录项失败：{}", e))?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("读提交记录失败 {}：{}", path.display(), e))?;
            let c: Commit = serde_json::from_str(&text)
                .map_err(|e| format!("提交记录非法（{}）：{}", path.display(), e))?;
            out.push(c);
        }
        Ok(out)
    }

    fn tree(home: &Path, head: Option<u64>) -> Result<Tree, String> {
        match head {
            Some(id) => {
                let c = Self::read_commit(home, id)?.ok_or_else(|| format!("没有提交点 {id}"))?;
                Ok(c.tree)
            }
            None => Ok(BTreeMap::new()),
        }
    }

    fn chain(home: &Path, head: Option<u64>) -> Result<Vec<u64>, String> {
        let mut out = Vec::new();
        let mut cur = head;
        let mut seen = BTreeSet::new();
        while let Some(id) = cur {
            if !seen.insert(id) {
                return Err(format!("提交历史成环（{id}）"));
            }
            let c = Self::read_commit(home, id)?
                .ok_or_else(|| format!("提交历史断链：没有提交点 {id}"))?;
            out.push(id);
            cur = c.parent;
            if out.len() > 100_000 {
                return Err("提交历史过深".to_string());
            }
        }
        Ok(out)
    }

    fn ancestors(home: &Path, head: Option<u64>) -> Result<BTreeSet<u64>, String> {
        Ok(Self::chain(home, head)?.into_iter().collect())
    }

    fn stage_path(home: &Path) -> PathBuf {
        home.join(STAGE)
    }

    fn read_stage(home: &Path) -> Result<Option<Stage>, String> {
        let path = Self::stage_path(home);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let stage: Stage = serde_json::from_str(&text)
                    .map_err(|e| format!("暂存区非法（{}）：{}", path.display(), e))?;
                Ok(Some(stage))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读暂存区失败：{}", e)),
        }
    }

    fn write_stage(home: &Path, stage: &Stage) -> Result<(), String> {
        let text = serde_json::to_vec(stage).map_err(|e| format!("序列化暂存区失败：{}", e))?;
        atomic_write(&Self::stage_path(home), &text)
    }

    fn clear_stage(home: &Path) -> Result<(), String> {
        match fs::remove_file(Self::stage_path(home)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("清暂存区失败：{}", e)),
        }
    }

    fn stage_for_head(home: &Path, head: Option<u64>) -> Result<Option<Stage>, String> {
        Ok(Self::read_stage(home)?.filter(|s| s.base == head))
    }

    fn replay_path(home: &Path) -> PathBuf {
        home.join(REPLAY)
    }

    fn read_replay(home: &Path) -> Result<Option<ReplayState>, String> {
        let path = Self::replay_path(home);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let state: ReplayState = serde_json::from_str(&text)
                    .map_err(|e| format!("冲突状态非法（{}）：{}", path.display(), e))?;
                Ok(Some(state))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读冲突状态失败：{}", e)),
        }
    }

    fn write_replay(home: &Path, state: &ReplayState) -> Result<(), String> {
        let text = serde_json::to_vec(state).map_err(|e| format!("序列化冲突状态失败：{}", e))?;
        atomic_write(&Self::replay_path(home), &text)
    }

    fn clear_replay(home: &Path) -> Result<(), String> {
        match fs::remove_file(Self::replay_path(home)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("清冲突状态失败：{}", e)),
        }
    }

    /// 目的：推送/拉取开始前要求受管文件没有未提交改动；untracked 不受影响。
    fn ensure_clean_tracked(
        &self,
        home: &Path,
        root: &Path,
        head: Option<u64>,
    ) -> Result<(), String> {
        let head_tree = Self::tree(home, head)?;
        if let Some(st) = Self::stage_for_head(home, head)?
            && !tree_changes(&head_tree, &st.tree).is_empty()
        {
            return Err("暂存区还有未提交改动：先提交或恢复，再推送/拉取".to_string());
        }
        let mut dirty = Vec::new();
        for rel in head_tree.keys() {
            let disk = self.scan_at(root, rel)?.map(|s| s.hash);
            if disk.as_deref() != head_tree.get(rel).map(String::as_str) {
                dirty.push(rel.clone());
            }
        }
        if !dirty.is_empty() {
            return Err(format!(
                "工作树还有未提交改动：{}——先提交或 restore，再推送/拉取",
                dirty.join("、")
            ));
        }
        Ok(())
    }

    /// 目的：把冲突路径的当前工作树内容写进 resolution 树；不存在的路径 = 解决为删除。
    fn write_markers(home: &Path, root: &Path, state: &ReplayState) -> Result<(), String> {
        let objects = home.join(OBJECTS);
        for rel in &state.conflicts {
            let base = state.base_tree.get(rel).cloned();
            let mine = state.mine_tree.get(rel).cloned();
            let theirs = state.theirs_tree.get(rel).cloned();
            let text = |hash: &Option<String>| -> Result<Option<Option<String>>, String> {
                match hash {
                    None => Ok(Some(None)),
                    Some(asset) => {
                        let (size, bytes) = asset_head(&objects, asset, MAX_DIFF_TEXT_BYTES)?;
                        if size > MAX_DIFF_TEXT_BYTES as u64 || bytes.contains(&0) {
                            return Ok(None);
                        }
                        match String::from_utf8(bytes) {
                            Ok(t) => Ok(Some(Some(t))),
                            Err(_) => Ok(None),
                        }
                    }
                }
            };
            let b = text(&base)?;
            let m = text(&mine)?;
            let t = text(&theirs)?;
            if b.is_none() || m.is_none() || t.is_none() {
                // 二进制或超过文本上限：只按 mine 侧流式落盘；用户自行决定保留哪一版。
                if let Some(asset) = mine.as_deref() {
                    materialize(&objects, asset, root, rel)?;
                }
                continue;
            }
            let s = |v: &Option<Option<String>>| -> String {
                v.as_ref()
                    .and_then(|x| x.as_ref())
                    .map(|x| x.trim_end_matches('\n').to_string())
                    .unwrap_or_default()
            };
            let marker = format!(
                "<<<<<<< local\n{}\n=======\n{}\n>>>>>>> upstream\n",
                s(&m),
                s(&t)
            );
            let _ = s(&b);
            write_bytes_under(root, rel, marker.as_bytes())?;
        }
        Ok(())
    }

    fn ingest(&self, objects: &Path, path: &Path) -> Result<(String, u64), String> {
        ingest_path(
            objects,
            path,
            self.max_asset_bytes,
            self.chunk_threshold,
            self.chunk_bytes,
        )
    }

    fn rules(root: &Path, home: &Path) -> Result<Rules, String> {
        let mut text = match fs::read_to_string(home.join(WORKIGNORE)) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => WORKIGNORE_SEED.to_string(),
            Err(e) => return Err(format!("读 {} 失败：{}", WORKIGNORE, e)),
        };
        if let Ok(rel) = home.strip_prefix(root)
            && !rel.as_os_str().is_empty()
        {
            text.push_str(&format!("\n/{}/\n", slash(rel)));
        }
        Rules::compile(root, &text)
    }

    fn visible(root: &Path, home: &Path) -> Result<Vec<String>, String> {
        let r = Self::rules(root, home)?;
        walk_visible(root, &r)
    }

    fn scan_at(&self, root: &Path, rel: &str) -> Result<Option<Scan>, String> {
        let path = safe_under(root, rel)?;
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_file() => {
                scan_path(&path, None, self.chunk_threshold, self.chunk_bytes).map(Some)
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                Err(format!("路径是符号链接，拒绝读写：{rel}"))
            }
            Ok(_) => Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("读路径失败 {}：{}", path.display(), e)),
        }
    }

    fn changes_count(home: &Path, c: &Commit) -> Result<usize, String> {
        let parent = match c.parent {
            Some(p) => Self::read_commit(home, p)?
                .map(|x| x.tree)
                .unwrap_or_default(),
            None => BTreeMap::new(),
        };
        Ok(tree_changes(&parent, &c.tree).len())
    }

    /// 目的：把源实例的全部提交与对象幂等复制到目标实例（跨 work 推送/拉取前先对齐）。
    fn sync_store(src: &Path, dst: &Path) -> Result<(), String> {
        let commits = LocalBackend::all_commits(src)?;
        let src_objects = src.join(OBJECTS);
        let dst_objects = dst.join(OBJECTS);
        fs::create_dir_all(&dst_objects).map_err(|e| format!("建对象目录失败：{}", e))?;
        for c in &commits {
            LocalBackend::write_commit(dst, c)?;
            for asset in c.tree.values() {
                copy_asset_objects(&src_objects, &dst_objects, asset)?;
            }
        }
        Ok(())
    }

    /// 目的：确保一棵树引用的对象在目标实例存在（从源实例补拷，内容寻址幂等）。
    fn copy_tree_objects(src: &Path, dst: &Path, tree: &Tree) -> Result<(), String> {
        let src_objects = src.join(OBJECTS);
        let dst_objects = dst.join(OBJECTS);
        for asset in tree.values() {
            copy_asset_objects(&src_objects, &dst_objects, asset)?;
        }
        Ok(())
    }

    fn upstream_home(meta: &WorkMeta) -> Result<Option<PathBuf>, String> {
        match &meta.upstream {
            None => Ok(None),
            Some(addr) => {
                let p = PathBuf::from(addr);
                let p = if p.is_absolute() {
                    p
                } else {
                    std::path::absolute(&p).map_err(|e| format!("解析上游地址失败：{e}"))?
                };
                Ok(Some(p))
            }
        }
    }

    fn resolve_upstream_address(address: &str) -> Result<PathBuf, String> {
        let raw = PathBuf::from(address);
        let absolute_raw = absolute(&raw)?;
        let looks_home = absolute_raw.join(CONFIG).is_file();
        if looks_home {
            return Ok(absolute_raw);
        }
        let candidate = absolute_raw.join(".work");
        if candidate.join(CONFIG).is_file() {
            return Ok(candidate);
        }
        Err(format!(
            "找不到上游分支：{}（需要上游 .work 目录，或包含 .work 的工作根）",
            address
        ))
    }

    fn update_worktree(
        &self,
        home: &Path,
        root: &Path,
        old_tree: &Tree,
        new_tree: &Tree,
        preserve_dirty: bool,
    ) -> Result<(), String> {
        let objects = home.join(OBJECTS);
        let mut paths: BTreeSet<String> = BTreeSet::new();
        paths.extend(old_tree.keys().cloned());
        paths.extend(new_tree.keys().cloned());
        for rel in paths {
            let old = old_tree.get(&rel).cloned();
            let new = new_tree.get(&rel).cloned();
            if old == new {
                continue;
            }
            if preserve_dirty {
                let disk = self.scan_at(root, &rel)?;
                let disk_hash = disk.map(|s| s.hash);
                let matches_old = match (&old, &disk_hash) {
                    (None, None) => true,
                    (Some(o), Some(d)) => o == d,
                    _ => false,
                };
                if (old.is_some() || disk_hash.is_some()) && !matches_old {
                    continue;
                }
            }
            match new {
                Some(hash) => materialize(&objects, &hash, root, &rel)?,
                None => remove_under(root, &rel)?,
            }
        }
        Ok(())
    }

    /// 目的：检查上游工作区里会被本次推送覆盖的路径是否被外部改动。
    fn dirty_against(
        &self,
        root: &Path,
        old_tree: &Tree,
        new_tree: &Tree,
    ) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut paths: BTreeSet<String> = BTreeSet::new();
        paths.extend(old_tree.keys().cloned());
        paths.extend(new_tree.keys().cloned());
        for rel in paths {
            let disk = self.scan_at(root, &rel)?.map(|s| s.hash);
            let old = old_tree.get(&rel).cloned();
            let new = new_tree.get(&rel).cloned();
            if old == new {
                continue;
            }
            let matches_old = match (&old, &disk) {
                (None, None) => true,
                (Some(o), Some(d)) => o == d,
                _ => false,
            };
            if !matches_old {
                out.push(rel);
            }
        }
        Ok(out)
    }

    /// 目的：把本地领先上游的提交重放到上游头（push）或上游头之上（pull）；冲突暂停并写 replay 状态。
    fn replay(
        &self,
        ctx: &Ctx,
        upstream: &Path,
        direction: Direction,
        _accept_loss: &[String],
    ) -> Result<ReplayOutcome, String> {
        let local = &ctx.home;
        let local_head = Self::head(local)?;
        let upstream_head = Self::head(upstream)?;
        let old_up_tree = Self::tree(upstream, upstream_head)?;
        let mut state = match Self::read_replay(local)? {
            Some(st) => {
                if st.direction != direction {
                    return Err(format!(
                        "有未完成的 {} 冲突：先完成它，再执行 {}",
                        st.direction.as_str(),
                        direction.as_str()
                    ));
                }
                if st.initial_up_head != upstream_head {
                    return Err("上游在冲突解决期间有变化：先同步上游，再重新发起".to_string());
                }
                let missing: Vec<String> = st
                    .conflicts
                    .iter()
                    .filter(|p| !st.resolved.contains(*p))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    return Err(format!("还有冲突路径没有 work add：{}", missing.join("、")));
                }
                for rel in &st.conflicts {
                    check_no_markers(&ctx.root, rel)?;
                }
                st
            }
            None => {
                if direction == Direction::Push && local_head.is_none() {
                    return Ok(ReplayOutcome {
                        new_head: upstream_head,
                        new_tree: old_up_tree.clone(),
                        changes: Vec::new(),
                        replayed: 0,
                        old_up_tree,
                        worktree_tree: Tree::new(),
                    });
                }
                let (local_only, _) = Self::local_only(local, local_head)?;
                let worktree_tree = Self::tree(local, local_head)?;
                if local_only.is_empty() {
                    return Ok(ReplayOutcome {
                        new_head: upstream_head,
                        new_tree: old_up_tree.clone(),
                        changes: Vec::new(),
                        replayed: 0,
                        old_up_tree,
                        worktree_tree,
                    });
                }
                ReplayState {
                    direction,
                    remaining: local_only,
                    new_head: upstream_head,
                    current_tree: old_up_tree.clone(),
                    base_tree: Tree::new(),
                    mine_tree: Tree::new(),
                    theirs_tree: old_up_tree.clone(),
                    conflicts: Vec::new(),
                    resolved: BTreeSet::new(),
                    initial_up_head: upstream_head,
                    old_up_tree: old_up_tree.clone(),
                    worktree_tree,
                    replayed: 0,
                }
            }
        };

        // 续做：先把已解决的当前冲突提交成重放后的新提交。
        if !state.conflicts.is_empty() {
            let id = state.remaining[0];
            let c = Self::read_commit(local, id)?.ok_or_else(|| format!("缺少本地提交 {id}"))?;
            let tree = state.current_tree.clone();
            let new_id = derive_commit_id(state.new_head, &tree, &c.author, c.time, &c.message);
            let nc = Commit {
                id: new_id,
                parent: state.new_head,
                author: c.author,
                time: c.time,
                message: c.message,
                tree: tree.clone(),
            };
            Self::copy_tree_objects(local, upstream, &nc.tree)?;
            Self::write_commit(upstream, &nc)?;
            Self::write_commit(local, &nc)?;
            state.new_head = Some(new_id);
            state.replayed += 1;
            state.remaining.remove(0);
            state.conflicts.clear();
            state.resolved.clear();
            state.worktree_tree = tree.clone();
            state.current_tree = tree;
            Self::write_replay(local, &state)?;
        }

        loop {
            if state.remaining.is_empty() {
                let outcome = ReplayOutcome {
                    new_head: state.new_head,
                    new_tree: state.current_tree.clone(),
                    changes: tree_changes(&state.old_up_tree, &state.current_tree),
                    replayed: state.replayed,
                    old_up_tree: state.old_up_tree.clone(),
                    worktree_tree: state.worktree_tree.clone(),
                };
                Self::clear_replay(local)?;
                return Ok(outcome);
            }
            let id = state.remaining[0];
            let c = Self::read_commit(local, id)?.ok_or_else(|| format!("缺少本地提交 {id}"))?;
            let base_tree = match c.parent {
                Some(p) => Self::tree(local, Some(p))?,
                None => Tree::new(),
            };
            let mine_tree = c.tree.clone();
            let theirs_tree = state.current_tree.clone();
            match plan_merge(&base_tree, &mine_tree, &theirs_tree) {
                Ok(plan) => {
                    let new_id =
                        derive_commit_id(state.new_head, &plan.tree, &c.author, c.time, &c.message);
                    let nc = Commit {
                        id: new_id,
                        parent: state.new_head,
                        author: c.author,
                        time: c.time,
                        message: c.message,
                        tree: plan.tree.clone(),
                    };
                    Self::copy_tree_objects(local, upstream, &nc.tree)?;
                    Self::write_commit(upstream, &nc)?;
                    Self::write_commit(local, &nc)?;
                    state.new_head = Some(new_id);
                    state.replayed += 1;
                    state.remaining.remove(0);
                    state.current_tree = plan.tree;
                    Self::write_replay(local, &state)?;
                }
                Err(_) => {
                    let (merged, conflicts) = merge_attempt(&base_tree, &mine_tree, &theirs_tree);
                    state.base_tree = base_tree;
                    state.mine_tree = mine_tree;
                    state.theirs_tree = theirs_tree;
                    state.current_tree = merged.clone();
                    state.conflicts = conflicts.iter().map(|c| c.path.clone()).collect();
                    state.conflicts.sort();
                    state.conflicts.dedup();
                    state.resolved.clear();
                    self.update_worktree(local, &ctx.root, &state.worktree_tree, &merged, true)?;
                    Self::write_markers(local, &ctx.root, &state)?;
                    Self::write_replay(local, &state)?;
                    let lines: Vec<String> = conflicts
                        .iter()
                        .map(|c| format!("{}（{}）", c.path, c.kind.reason()))
                        .collect();
                    return Err(format!(
                        "{} 暂停：当前提交有 {} 个冲突路径，已写入冲突标记。解决后 work add 这些路径，再重新执行 {}：{}",
                        direction.as_str(),
                        state.conflicts.len(),
                        direction.as_str(),
                        lines.join("、")
                    ));
                }
            }
        }
    }

    fn load_messages(home: &Path, state: Option<&Path>) -> Result<WorkMeta, String> {
        let home = absolute(home)?;
        let meta = Self::read_meta(&home)?;
        let root = PathBuf::from(&meta.root);
        if !root.is_dir() {
            return Err(format!("本分支根目录不存在：{}", meta.root));
        }
        claim_root(&root, &home, state)?;
        Ok(meta)
    }
}

/// 目的：本地/上游两个实例的写用例公共入口：加锁、重读配置、准备根路径。
struct Ctx {
    home: PathBuf,
    meta: WorkMeta,
    root: PathBuf,
    upstream: Option<(PathBuf, WorkMeta)>,
}

impl LocalBackend {
    fn position(
        &self,
        ctx: &Ctx,
        head: Option<u64>,
    ) -> Result<(Option<u64>, usize, usize), String> {
        let mut ahead = 0usize;
        let mut behind = 0usize;
        let mut upstream_head = None;
        if let Some((up, _)) = &ctx.upstream {
            let up_head = Self::head(up)?;
            upstream_head = up_head;
            let local_anc = Self::ancestors(&ctx.home, head)?;
            let up_anc = Self::ancestors(up, up_head)?;
            ahead = match Self::sync_base(&ctx.home)? {
                Some(base) => Self::chain(&ctx.home, head)?
                    .iter()
                    .take_while(|id| **id != base)
                    .count(),
                None => local_anc.difference(&up_anc).count(),
            };
            behind = up_anc.difference(&local_anc).count();
        }
        Ok((upstream_head, ahead, behind))
    }

    fn ctx(
        &self,
        home: &Path,
        need_upstream: bool,
    ) -> Result<(Ctx, std::sync::MutexGuard<'_, ()>, Vec<fs::File>), String> {
        let home = absolute(home)?;
        let meta = Self::load_messages(&home, self.state_root.as_deref())?;
        let root = Self::root_of(&meta);
        let mut homes = vec![home.clone()];
        let mut up_home = None;
        if let Some(up) = Self::upstream_home(&meta)? {
            homes.push(up.clone());
            up_home = Some(up);
        } else if need_upstream {
            return Err("未设置上游：先运行 work set-upstream <地址>".to_string());
        }
        let (gate, files) = self.lock_homes(&homes)?;
        let meta = Self::read_meta(&home)?;
        let mut upstream = None;
        if let Some(up) = up_home {
            let up_meta = Self::read_meta(&up)?;
            let up_root = PathBuf::from(&up_meta.root);
            if !up_root.is_dir() {
                return Err(format!("上游根目录不存在：{}", up_meta.root));
            }
            upstream = Some((up, up_meta));
        } else if need_upstream {
            return Err("未设置上游：先运行 work set-upstream <地址>".to_string());
        }
        Ok((
            Ctx {
                home,
                meta,
                root,
                upstream,
            },
            gate,
            files,
        ))
    }
}

impl Backend for LocalBackend {
    fn init(&self, home: &Path, root: &Path) -> Result<WorkMeta, String> {
        let home = absolute(home)?;
        let root = Self::ensure_root_exists(root)?;
        let (gate, _files) = self.lock_homes(std::slice::from_ref(&home))?;
        let config = home.join(CONFIG);
        if config.is_file() {
            let meta = Self::read_meta(&home)?;
            let existing = PathBuf::from(&meta.root);
            if canonical(&existing)? != canonical(&root)? {
                return Err(format!(
                    "这个 work 实例已指向另一个根目录：{}（配置在 {}）",
                    meta.root,
                    home.display()
                ));
            }
            claim_root(&root, &home, self.state_root.as_deref())?;
            drop(gate);
            return Ok(meta);
        }
        fs::create_dir_all(home.join(OBJECTS)).map_err(|e| format!("建对象目录失败：{}", e))?;
        fs::create_dir_all(home.join(COMMITS)).map_err(|e| format!("建提交目录失败：{}", e))?;
        claim_root(&root, &home, self.state_root.as_deref())?;
        let seed = home.join(WORKIGNORE);
        if !seed.exists() {
            fs::write(&seed, WORKIGNORE_SEED)
                .map_err(|e| format!("播种 {WORKIGNORE} 失败：{e}"))?;
        }
        let digest =
            content_hash(format!("{}|{}|{}", slash(&root), std::process::id(), nanos()).as_bytes());
        let id = digest[..16].to_string();
        let meta = WorkMeta {
            version: 1,
            id,
            root: slash(&root),
            upstream: None,
        };
        self.write_meta(&home, &meta)?;
        drop(gate);
        Ok(meta)
    }

    fn load(&self, home: &Path) -> Result<WorkMeta, String> {
        let home = absolute(home)?;
        let meta = Self::load_messages(&home, self.state_root.as_deref())?;
        let root = Self::root_of(&meta);
        claim_root(&root, &home, self.state_root.as_deref())?;
        Ok(meta)
    }

    fn set_upstream(&self, home: &Path, upstream: Option<&str>) -> Result<WorkMeta, String> {
        let home = absolute(home)?;
        let _meta = Self::load_messages(&home, self.state_root.as_deref())?;
        let (_gate, _files) = self.lock_homes(std::slice::from_ref(&home))?;
        let mut meta = Self::read_meta(&home)?;
        let previous = meta.upstream.clone();
        meta.upstream = match upstream {
            None => None,
            Some(addr) => {
                let resolved = Self::resolve_upstream_address(addr)?;
                if canonical(&resolved)? == canonical(&home)? {
                    return Err("上游不能是当前 work 自己".to_string());
                }
                let up_meta = Self::read_meta(&resolved)?;
                let up_root = PathBuf::from(&up_meta.root);
                if !up_root.is_dir() {
                    return Err(format!("上游根目录不存在：{}", up_meta.root));
                }
                claim_root(&up_root, &resolved, self.state_root.as_deref())?;
                Some(slash(&resolved))
            }
        };
        self.write_meta(&home, &meta)?;
        if previous != meta.upstream {
            Self::set_sync_base(&home, None)?;
        }
        Ok(meta)
    }

    fn info(&self, home: &Path) -> Result<WorkInfo, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?;
        let up_head = match &ctx.upstream {
            Some((up, _)) => Self::head(up)?,
            None => None,
        };
        Ok(WorkInfo {
            home: slash(&ctx.home),
            id: ctx.meta.id.clone(),
            root: ctx.meta.root.clone(),
            upstream: ctx.meta.upstream.clone(),
            head,
            upstream_head: up_head,
        })
    }

    fn status(&self, home: &Path) -> Result<WorkStatus, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?;
        let head_tree = Self::tree(&ctx.home, head)?;
        let active_replay = Self::read_replay(&ctx.home)?;
        if let Some(st) = &active_replay {
            let visible = Self::visible(&ctx.root, &ctx.home)?;
            let mut disk: BTreeMap<String, String> = BTreeMap::new();
            for rel in &visible {
                if let Some(scan) = self.scan_at(&ctx.root, rel)? {
                    disk.insert(rel.clone(), scan.hash);
                }
            }
            for rel in st.current_tree.keys() {
                if disk.contains_key(rel) {
                    continue;
                }
                if let Some(scan) = self.scan_at(&ctx.root, rel)? {
                    disk.insert(rel.clone(), scan.hash);
                }
            }
            let staged = tree_changes(&head_tree, &st.current_tree);
            let unstaged = working_changes(&st.current_tree, &disk);
            let untracked = visible
                .iter()
                .filter(|p| !st.current_tree.contains_key(*p))
                .cloned()
                .collect();
            let (upstream_head, ahead, behind) = self.position(&ctx, head)?;
            let mut resolved: Vec<String> = st.resolved.iter().cloned().collect();
            resolved.sort();
            return Ok(WorkStatus {
                local_head: head,
                upstream_head,
                ahead,
                behind,
                staged,
                unstaged,
                untracked,
                external_dirty: Vec::new(),
                replay: Some(ReplayView {
                    direction: st.direction.as_str().to_string(),
                    conflicts: st.conflicts.clone(),
                    resolved,
                    remaining: st.remaining.len(),
                }),
            });
        }
        let stage = Self::stage_for_head(&ctx.home, head)?;
        let stage_tree = stage.as_ref().map(|s| &s.tree);
        let visible = Self::visible(&ctx.root, &ctx.home)?;
        let mut disk: BTreeMap<String, String> = BTreeMap::new();
        for rel in &visible {
            if let Some(scan) = self.scan_at(&ctx.root, rel)? {
                disk.insert(rel.clone(), scan.hash);
            }
        }
        let mut tracked: BTreeSet<String> = head_tree.keys().cloned().collect();
        if let Some(t) = stage_tree {
            tracked.extend(t.keys().cloned());
        }
        for rel in tracked {
            if disk.contains_key(&rel) {
                continue;
            }
            if let Some(scan) = self.scan_at(&ctx.root, &rel)? {
                disk.insert(rel, scan.hash);
            }
        }
        let visible_set: BTreeSet<String> = visible.iter().cloned().collect();
        let (staged, unstaged, untracked) =
            status_parts(&head_tree, stage_tree, &disk, &visible_set);
        let (upstream_head, ahead, behind) = self.position(&ctx, head)?;
        Ok(WorkStatus {
            local_head: head,
            upstream_head,
            ahead,
            behind,
            staged,
            unstaged,
            untracked,
            external_dirty: Vec::new(),
            replay: None,
        })
    }

    fn add(&self, home: &Path, paths: &[String]) -> Result<AddReport, String> {
        if paths.is_empty() {
            return Err("add 要给至少一条路径".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        if let Some(mut st) = Self::read_replay(&ctx.home)? {
            if st.conflicts.is_empty() {
                return Err("有未完成的重放但没有待解决冲突：重新执行 work push / pull".to_string());
            }
            let objects = ctx.home.join(OBJECTS);
            let mut staged: BTreeSet<String> = BTreeSet::new();
            let mut deleted: BTreeSet<String> = BTreeSet::new();
            let mut unchanged = 0usize;
            for raw in paths {
                let rel = clean_rel(raw)?;
                if !st.conflicts.iter().any(|p| p == &rel) {
                    return Err(format!(
                        "冲突解决只接受当前冲突路径：{}（当前冲突：{}）",
                        rel,
                        st.conflicts.join("、")
                    ));
                }
                let target = safe_under(&ctx.root, &rel)?;
                match fs::symlink_metadata(&target).ok() {
                    Some(m) if m.file_type().is_symlink() => {
                        return Err(format!("路径是符号链接，拒绝暂存：{rel}"));
                    }
                    Some(m) if m.is_file() => {
                        let (hash, _) = self.ingest(&objects, &target)?;
                        let old = st.current_tree.get(&rel).cloned();
                        if old.as_deref() == Some(hash.as_str()) {
                            unchanged += 1;
                        } else {
                            st.current_tree.insert(rel.clone(), hash);
                            staged.insert(rel.clone());
                        }
                    }
                    None => {
                        if st.current_tree.remove(&rel).is_some() {
                            deleted.insert(rel.clone());
                        } else {
                            unchanged += 1;
                        }
                    }
                    Some(_) => {
                        return Err(format!(
                            "冲突路径必须是普通文件或不存在（删除即解决）：{rel}"
                        ));
                    }
                }
                st.resolved.insert(rel);
            }
            Self::write_replay(&ctx.home, &st)?;
            return Ok(AddReport {
                staged: staged.into_iter().collect(),
                deleted: deleted.into_iter().collect(),
                unchanged,
            });
        }
        let head = Self::head(&ctx.home)?;
        let head_tree = Self::tree(&ctx.home, head)?;
        let mut stage = Self::stage_for_head(&ctx.home, head)?.unwrap_or(Stage {
            base: head,
            tree: head_tree.clone(),
        });
        let reference = stage.tree.clone();
        let visible = Self::visible(&ctx.root, &ctx.home)?;
        let rules = Self::rules(&ctx.root, &ctx.home)?;
        let objects = ctx.home.join(OBJECTS);
        let mut staged: BTreeSet<String> = BTreeSet::new();
        let mut deleted: BTreeSet<String> = BTreeSet::new();
        let mut unchanged = 0usize;
        let mut update: BTreeMap<String, Option<String>> = BTreeMap::new();
        for raw in paths {
            let rel = clean_rel(raw)?;
            let target = safe_under(&ctx.root, &rel)?;
            let meta = fs::symlink_metadata(&target).ok();
            if let Some(m) = &meta {
                if m.file_type().is_symlink() {
                    return Err(format!("路径是符号链接，拒绝暂存：{rel}"));
                }
                if m.is_dir() {
                    let prefix = format!("{rel}/");
                    let mut hits: Vec<String> = visible
                        .iter()
                        .filter(|p| p.starts_with(&prefix))
                        .cloned()
                        .collect();
                    if hits.is_empty() {
                        return Err(format!("目录里没有可见文件：{rel}"));
                    }
                    for h in hits.drain(..) {
                        let (hash, _size) = self.ingest(&objects, &safe_under(&ctx.root, &h)?)?;
                        update.insert(h, Some(hash));
                    }
                } else if m.is_file() {
                    let (hash, _size) = self.ingest(&objects, &target)?;
                    update.insert(rel, Some(hash));
                } else {
                    return Err(format!("不是普通文件或目录：{rel}"));
                }
            } else {
                // 不存在的路径：暂存删除（单文件；或它在参照树里有后代路径时按前缀展开）。
                let prefix = format!("{rel}/");
                let descendants: Vec<String> = reference
                    .keys()
                    .filter(|p| *p == &rel || p.starts_with(&prefix))
                    .cloned()
                    .collect();
                if descendants.is_empty() {
                    return Err(format!("工作根里没有这个路径：{rel}"));
                }
                for d in descendants {
                    update.insert(d, None);
                }
            }
        }
        let _ = rules;
        for (rel, value) in update {
            let old = reference.get(&rel).cloned();
            let new = value.clone();
            if old == new {
                unchanged += 1;
                continue;
            }
            match &new {
                Some(hash) => {
                    stage.tree.insert(rel.clone(), hash.clone());
                    staged.insert(rel);
                }
                None => {
                    stage.tree.remove(&rel);
                    if head_tree.contains_key(&rel) || old.is_some() {
                        deleted.insert(rel);
                    }
                }
            }
        }
        if stage.tree == head_tree {
            Self::clear_stage(&ctx.home)?;
        } else {
            Self::write_stage(&ctx.home, &stage)?;
        }
        Ok(AddReport {
            staged: staged.into_iter().collect(),
            deleted: deleted.into_iter().collect(),
            unchanged,
        })
    }

    fn commit(&self, home: &Path, req: &CommitRequest) -> Result<CommitReport, String> {
        if req.message.trim().is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        if Self::read_replay(&ctx.home)?.is_some() {
            return Err("有未完成的冲突：解决冲突并重新 push / pull，再继续提交".to_string());
        }
        let head = Self::head(&ctx.home)?;
        let head_tree = Self::tree(&ctx.home, head)?;
        let stage = Self::stage_for_head(&ctx.home, head)?
            .ok_or_else(|| "没有暂存的改动：先用 work add 暂存路径".to_string())?;
        let changes = tree_changes(&head_tree, &stage.tree);
        if changes.is_empty() {
            return Err("没有暂存的改动".to_string());
        }
        let author = if req.author.trim().is_empty() {
            "user".to_string()
        } else {
            req.author.clone()
        };
        let id = derive_commit_id(head, &stage.tree, &author, req.time, &req.message);
        let commit = Commit {
            id,
            parent: head,
            author,
            time: req.time,
            message: req.message.clone(),
            tree: stage.tree,
        };
        Self::write_commit(&ctx.home, &commit)?;
        Self::set_head(&ctx.home, Some(id))?;
        Self::clear_stage(&ctx.home)?;
        Ok(CommitReport { id, changes })
    }

    fn snapshot(&self, home: &Path, req: &CommitRequest) -> Result<CommitReport, String> {
        if req.message.trim().is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?;
        let head_tree = Self::tree(&ctx.home, head)?;
        let objects = ctx.home.join(OBJECTS);
        let visible = Self::visible(&ctx.root, &ctx.home)?;
        let visible_set: BTreeSet<String> = visible.iter().cloned().collect();
        let mut tree = head_tree.clone();
        for rel in &visible {
            let (hash, _) = self.ingest(&objects, &safe_under(&ctx.root, rel)?)?;
            tree.insert(rel.clone(), hash);
        }
        for rel in head_tree.keys() {
            if visible_set.contains(rel) {
                continue;
            }
            if self.scan_at(&ctx.root, rel)?.is_some() {
                let (hash, _) = self.ingest(&objects, &safe_under(&ctx.root, rel)?)?;
                tree.insert(rel.clone(), hash);
            } else {
                tree.remove(rel);
            }
        }
        let changes = tree_changes(&head_tree, &tree);
        let author = if req.author.trim().is_empty() {
            "user".to_string()
        } else {
            req.author.clone()
        };
        let id = derive_commit_id(head, &tree, &author, req.time, &req.message);
        let commit = Commit {
            id,
            parent: head,
            author,
            time: req.time,
            message: req.message.clone(),
            tree,
        };
        Self::write_commit(&ctx.home, &commit)?;
        Ok(CommitReport { id, changes })
    }

    fn fork_from(
        &self,
        source_home: &Path,
        dest_home: &Path,
        dest_root: &Path,
        commit: u64,
    ) -> Result<(), String> {
        let source = absolute(source_home)?;
        let dest = absolute(dest_home)?;
        Self::load_messages(&source, self.state_root.as_deref())?;
        let c = Self::read_commit(&source, commit)?
            .ok_or_else(|| format!("源 work 没有提交点 {commit}"))?;
        self.init(&dest, dest_root)?;
        let (_gate, _files) = self.lock_homes(&[source.clone(), dest.clone()])?;
        if Self::head(&dest)?.is_some() {
            return Err("目标 work 已有提交，不能 fork".to_string());
        }
        Self::sync_store(&source, &dest)?;
        let dest_meta = Self::read_meta(&dest)?;
        let dest_root_abs = PathBuf::from(&dest_meta.root);
        self.update_worktree(&dest, &dest_root_abs, &Tree::new(), &c.tree, false)?;
        Self::set_head(&dest, Some(commit))?;
        Ok(())
    }

    fn commit_working(
        &self,
        home: &Path,
        paths: &[String],
        deletes: &[String],
        req: &CommitRequest,
    ) -> Result<SyncReport, String> {
        if req.message.trim().is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        if Self::read_replay(&ctx.home)?.is_some() {
            return Err("有未完成的冲突：解决冲突并重新 push / pull，再继续同步".to_string());
        }
        let head = Self::head(&ctx.home)?;
        let head_tree = Self::tree(&ctx.home, head)?;
        let mut new_tree = head_tree.clone();
        let objects = ctx.home.join(OBJECTS);
        let visible = Self::visible(&ctx.root, &ctx.home)?;
        if paths.is_empty() && deletes.is_empty() {
            let visible_set: BTreeSet<String> = visible.iter().cloned().collect();
            for rel in &visible {
                let (hash, _size) = self.ingest(&objects, &safe_under(&ctx.root, rel)?)?;
                new_tree.insert(rel.clone(), hash);
            }
            for rel in head_tree.keys() {
                if !visible_set.contains(rel) && self.scan_at(&ctx.root, rel)?.is_none() {
                    new_tree.remove(rel);
                }
            }
        } else {
            for raw in paths {
                let rel = clean_rel(raw)?;
                let target = safe_under(&ctx.root, &rel)?;
                let meta = fs::symlink_metadata(&target).ok();
                match meta {
                    Some(m) if m.is_file() => {
                        let (hash, _) = self.ingest(&objects, &target)?;
                        new_tree.insert(rel, hash);
                    }
                    Some(m) if m.is_dir() => {
                        let prefix = format!("{rel}/");
                        for rel2 in visible.iter().filter(|p| p.starts_with(&prefix)) {
                            let (hash, _) = self.ingest(&objects, &safe_under(&ctx.root, rel2)?)?;
                            new_tree.insert(rel2.clone(), hash);
                        }
                    }
                    _ => {
                        let prefix = format!("{rel}/");
                        let hits: Vec<String> = new_tree
                            .keys()
                            .filter(|p| *p == &rel || p.starts_with(&prefix))
                            .cloned()
                            .collect();
                        for h in hits {
                            new_tree.remove(&h);
                        }
                    }
                }
            }
            for raw in deletes {
                let rel = clean_rel(raw)?;
                new_tree.remove(&rel);
            }
        }
        let changes = tree_changes(&head_tree, &new_tree);
        if changes.is_empty() {
            return Ok(SyncReport {
                commit: None,
                changes,
                unchanged: Vec::new(),
                missing: Vec::new(),
            });
        }
        let author = if req.author.trim().is_empty() {
            "user".to_string()
        } else {
            req.author.clone()
        };
        let id = derive_commit_id(head, &new_tree, &author, req.time, &req.message);
        let commit = Commit {
            id,
            parent: head,
            author,
            time: req.time,
            message: req.message.clone(),
            tree: new_tree,
        };
        Self::write_commit(&ctx.home, &commit)?;
        Self::set_head(&ctx.home, Some(id))?;
        Ok(SyncReport {
            commit: Some(id),
            changes,
            unchanged: Vec::new(),
            missing: Vec::new(),
        })
    }

    fn import_root(&self, home: &Path, time: i64) -> Result<SyncReport, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        if Self::read_replay(&ctx.home)?.is_some() {
            return Err("有未完成的冲突：解决冲突并重新 push / pull，再继续导入".to_string());
        }
        if Self::head(&ctx.home)?.is_some() {
            return Ok(SyncReport {
                commit: None,
                changes: Vec::new(),
                unchanged: Vec::new(),
                missing: Vec::new(),
            });
        }
        let visible = Self::visible(&ctx.root, &ctx.home)?;
        let mut tree = BTreeMap::new();
        let objects = ctx.home.join(OBJECTS);
        let mut bytes = 0u64;
        let mut missing = Vec::new();
        for (i, rel) in visible.iter().enumerate() {
            if i >= MAX_IMPORT_FILES {
                missing.push(rel.clone());
                continue;
            }
            let path = safe_under(&ctx.root, rel)?;
            let size = fs::metadata(&path)
                .map_err(|e| format!("读文件信息失败 {}：{e}", path.display()))?
                .len();
            if bytes + size > MAX_IMPORT_BYTES {
                missing.push(rel.clone());
                continue;
            }
            bytes += size;
            let (hash, _) = self.ingest(&objects, &path)?;
            tree.insert(rel.clone(), hash);
        }
        if tree.is_empty() {
            return Ok(SyncReport {
                commit: None,
                changes: Vec::new(),
                unchanged: Vec::new(),
                missing,
            });
        }
        let id = derive_commit_id(None, &tree, "user", time, "导入工作区初始内容");
        let commit = Commit {
            id,
            parent: None,
            author: "user".to_string(),
            time,
            message: "导入工作区初始内容".to_string(),
            tree: tree.clone(),
        };
        Self::write_commit(&ctx.home, &commit)?;
        Self::set_head(&ctx.home, Some(id))?;
        Ok(SyncReport {
            commit: Some(id),
            changes: tree_changes(&BTreeMap::new(), &tree),
            unchanged: Vec::new(),
            missing,
        })
    }

    fn push(&self, home: &Path, req: &PushRequest) -> Result<PushReport, String> {
        let (ctx, _gate, _files) = self.ctx(home, true)?;
        let Some((up, up_meta)) = &ctx.upstream else {
            return Err("未设置上游".to_string());
        };
        let up_root = PathBuf::from(&up_meta.root);
        let local_head = Self::head(&ctx.home)?;
        let up_head = Self::head(up)?;
        let existing = Self::read_replay(&ctx.home)?;
        if existing.is_none() {
            self.ensure_clean_tracked(&ctx.home, &ctx.root, local_head)?;
            if local_head.is_none() {
                return Ok(PushReport {
                    upstream_head: up_head,
                    replayed: 0,
                    changes: Vec::new(),
                    unpushed: 0,
                });
            }
        }
        Self::sync_store(up, &ctx.home)?;
        let outcome = self.replay(&ctx, up, Direction::Push, &req.accept_upstream_loss)?;
        if outcome.replayed > 0 {
            let dirty = self.dirty_against(&up_root, &outcome.old_up_tree, &outcome.new_tree)?;
            if !dirty.is_empty() {
                return Err(format!(
                    "上游工作区有未提交改动，推送已拒绝：{}——先把上游工作区当前内容同步成提交，再重试",
                    dirty.join("、")
                ));
            }
            if let Some(id) = outcome.new_head {
                self.update_worktree(up, &up_root, &outcome.old_up_tree, &outcome.new_tree, false)?;
                Self::set_head(up, Some(id))?;
            }
            self.update_worktree(
                &ctx.home,
                &ctx.root,
                &outcome.worktree_tree,
                &outcome.new_tree,
                true,
            )?;
            Self::set_head(&ctx.home, outcome.new_head)?;
            Self::clear_stage(&ctx.home)?;
        }
        let new_up_head = Self::head(up)?;
        let local_now = Self::head(&ctx.home)?;
        if local_now.is_some() && local_now == new_up_head {
            Self::set_sync_base(&ctx.home, new_up_head)?;
        }
        let unpushed = match local_now {
            Some(_) => {
                let local_anc = Self::ancestors(&ctx.home, local_now)?;
                let up_anc = Self::ancestors(up, new_up_head)?;
                local_anc.difference(&up_anc).count()
            }
            None => 0,
        };
        Ok(PushReport {
            upstream_head: new_up_head,
            replayed: outcome.replayed,
            changes: outcome.changes,
            unpushed,
        })
    }

    fn pull(&self, home: &Path) -> Result<PullReport, String> {
        let (ctx, _gate, _files) = self.ctx(home, true)?;
        let Some((up, _up_meta)) = &ctx.upstream else {
            return Err("未设置上游".to_string());
        };
        let up_head = Self::head(up)?;
        Self::sync_store(up, &ctx.home)?;
        let existing = Self::read_replay(&ctx.home)?;
        if existing.is_some() {
            let outcome = self.replay(&ctx, up, Direction::Pull, &[])?;
            if outcome.replayed > 0 {
                self.update_worktree(
                    &ctx.home,
                    &ctx.root,
                    &outcome.worktree_tree,
                    &outcome.new_tree,
                    true,
                )?;
                Self::set_head(&ctx.home, outcome.new_head)?;
                Self::clear_stage(&ctx.home)?;
            }
            Self::set_sync_base(&ctx.home, up_head)?;
            let final_head = Self::head(&ctx.home)?;
            return Ok(PullReport {
                local_head: final_head,
                upstream_head: up_head,
                replayed: outcome.replayed,
                aligned: outcome.replayed == 0,
            });
        }
        let local_head = Self::head(&ctx.home)?;
        if local_head == up_head {
            Self::set_sync_base(&ctx.home, up_head)?;
            return Ok(PullReport {
                local_head,
                upstream_head: up_head,
                replayed: 0,
                aligned: true,
            });
        }
        self.ensure_clean_tracked(&ctx.home, &ctx.root, local_head)?;
        let old_local_tree = Self::tree(&ctx.home, local_head)?;
        let Some(local_id) = local_head else {
            let new_tree = Self::tree(&ctx.home, up_head)?;
            self.update_worktree(&ctx.home, &ctx.root, &old_local_tree, &new_tree, true)?;
            Self::set_head(&ctx.home, up_head)?;
            Self::set_sync_base(&ctx.home, up_head)?;
            return Ok(PullReport {
                local_head: up_head,
                upstream_head: up_head,
                replayed: 0,
                aligned: true,
            });
        };
        let (local_only, _) = Self::local_only(&ctx.home, Some(local_id))?;
        if local_only.is_empty() {
            if let Some(up_id) = up_head {
                let new_tree = Self::tree(&ctx.home, Some(up_id))?;
                self.update_worktree(&ctx.home, &ctx.root, &old_local_tree, &new_tree, true)?;
                Self::set_head(&ctx.home, Some(up_id))?;
                Self::set_sync_base(&ctx.home, up_head)?;
                return Ok(PullReport {
                    local_head: Some(up_id),
                    upstream_head: up_head,
                    replayed: 0,
                    aligned: true,
                });
            }
            return Ok(PullReport {
                local_head: Some(local_id),
                upstream_head: up_head,
                replayed: 0,
                aligned: true,
            });
        }
        let outcome = self.replay(&ctx, up, Direction::Pull, &[])?;
        if outcome.replayed > 0 {
            self.update_worktree(
                &ctx.home,
                &ctx.root,
                &outcome.worktree_tree,
                &outcome.new_tree,
                true,
            )?;
            Self::set_head(&ctx.home, outcome.new_head)?;
            Self::clear_stage(&ctx.home)?;
        }
        Self::set_sync_base(&ctx.home, up_head)?;
        let final_head = Self::head(&ctx.home)?;
        Ok(PullReport {
            local_head: final_head,
            upstream_head: up_head,
            replayed: outcome.replayed,
            aligned: outcome.replayed == 0,
        })
    }

    fn push_squash(
        &self,
        home: &Path,
        req: &SquashPushRequest,
    ) -> Result<SquashPushReport, String> {
        if req.message.trim().is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, true)?;
        let Some((up, up_meta)) = &ctx.upstream else {
            return Err("未设置上游".to_string());
        };
        let up_root = PathBuf::from(&up_meta.root);
        if Self::read_replay(&ctx.home)?.is_some() {
            return Err("还有未完成的重放：先处理冲突，再执行 squash 推送".to_string());
        }
        let local_head = Self::head(&ctx.home)?;
        let up_head = Self::head(up)?;
        self.ensure_clean_tracked(&ctx.home, &ctx.root, local_head)?;
        let old_local_tree = Self::tree(&ctx.home, local_head)?;
        let (local_only, base) = Self::local_only(&ctx.home, local_head)?;
        let folded = local_only.len();
        Self::sync_store(up, &ctx.home)?;
        let base_tree = Self::tree(&ctx.home, base)?;
        let up_tree = Self::tree(up, up_head)?;
        let merged = if folded == 0 {
            up_tree.clone()
        } else {
            match plan_merge(&base_tree, &old_local_tree, &up_tree) {
                Ok(plan) => plan.tree,
                Err(conflicts) => {
                    let paths: Vec<&str> = conflicts.iter().map(|c| c.path.as_str()).collect();
                    return Err(format!(
                        "squash 推送冲突：{}。先处理冲突（可 work_pull），再重试；主线未改动",
                        paths.join("、")
                    ));
                }
            }
        };
        let changes = tree_changes(&up_tree, &merged);
        let final_head = if merged == up_tree {
            up_head
        } else {
            let dirty = self.dirty_against(&up_root, &up_tree, &merged)?;
            if !dirty.is_empty() {
                return Err(format!(
                    "上游工作区有未提交改动，squash 推送已拒绝：{}——先把上游工作区当前内容同步成提交，再重试",
                    dirty.join("、")
                ));
            }
            let parent = up_head;
            let id = derive_commit_id(parent, &merged, &req.author, req.time, &req.message);
            let commit = Commit {
                id,
                parent,
                author: req.author.clone(),
                time: req.time,
                message: req.message.clone(),
                tree: merged.clone(),
            };
            Self::copy_tree_objects(&ctx.home, up, &merged)?;
            Self::write_commit(up, &commit)?;
            self.update_worktree(up, &up_root, &up_tree, &merged, false)?;
            Self::set_head(up, Some(id))?;
            Self::write_commit(&ctx.home, &commit)?;
            Some(id)
        };
        self.update_worktree(&ctx.home, &ctx.root, &old_local_tree, &merged, true)?;
        Self::set_head(&ctx.home, final_head)?;
        Self::clear_stage(&ctx.home)?;
        Self::set_sync_base(&ctx.home, final_head)?;
        Self::prune_history(&ctx.home, final_head)?;
        Ok(SquashPushReport {
            upstream_head: final_head,
            folded,
            changes,
        })
    }

    fn squash_history(
        &self,
        home: &Path,
        req: &HistorySquashRequest,
    ) -> Result<HistorySquashReport, String> {
        if req.message.trim().is_empty() {
            return Err("提交说明不能为空".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?.ok_or_else(|| "还没有提交，不能重建历史".to_string())?;
        if Self::read_replay(&ctx.home)?.is_some() {
            return Err("有未完成的重放冲突：先解决冲突，再重建历史".to_string());
        }
        let head_tree = Self::tree(&ctx.home, Some(head))?;
        if let Some(stage) = Self::read_stage(&ctx.home)?
            && !tree_changes(&head_tree, &stage.tree).is_empty()
        {
            return Err("暂存区还有未提交改动：先提交或恢复，再重建历史".to_string());
        }
        let chain = Self::chain(&ctx.home, Some(head))?;
        let (folded, boundary) = match &req.range {
            HistorySquashRange::All => (chain.len(), None),
            HistorySquashRange::Last(n) => {
                if *n < 2 {
                    return Err("--last 至少为 2".to_string());
                }
                if *n > chain.len() {
                    return Err(format!("--last {n} 超过当前历史长度 {}", chain.len()));
                }
                (*n, chain.get(*n).copied())
            }
            HistorySquashRange::Range { base, tip } => {
                if *tip != head {
                    return Err("range 的 tip 必须等于当前 HEAD".to_string());
                }
                let Some(pos) = chain.iter().position(|id| id == base) else {
                    return Err(format!("range 的 base #{base} 不在当前 HEAD 的祖先链上"));
                };
                if pos < 2 {
                    return Err("range 至少包含两个提交（排除 base、包含 tip）".to_string());
                }
                (pos, Some(*base))
            }
        };
        if folded < 2 {
            return Err("至少需要两个提交才能重建历史".to_string());
        }
        if let Some((up, _)) = &ctx.upstream {
            let up_anc = Self::ancestors(up, Self::head(up)?)?;
            if chain[..folded].iter().any(|id| up_anc.contains(id)) {
                return Err(
                    "选择的提交已进入上游历史，不能在上游之外改写；可只合并尚未进入上游的本地提交"
                        .to_string(),
                );
            }
        }
        let id = derive_commit_id(boundary, &head_tree, &req.author, req.time, &req.message);
        let commit = Commit {
            id,
            parent: boundary,
            author: req.author.clone(),
            time: req.time,
            message: req.message.clone(),
            tree: head_tree,
        };
        Self::write_commit(&ctx.home, &commit)?;
        Self::set_head(&ctx.home, Some(id))?;
        Self::clear_stage(&ctx.home)?;
        Self::prune_history(&ctx.home, Some(id))?;
        Ok(HistorySquashReport {
            previous_head: head,
            head: id,
            parent: boundary,
            folded,
        })
    }

    fn log(&self, home: &Path, limit: usize, before: Option<u64>) -> Result<WorkLog, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?;
        let head_anc = Self::ancestors(&ctx.home, head)?;
        let up_anc = match &ctx.upstream {
            Some((up, _)) => Self::ancestors(up, Self::head(up)?)?,
            None => BTreeSet::new(),
        };
        let mut commits = Self::all_commits(&ctx.home)?;
        commits.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.id.cmp(&a.id)));
        if let Some(cursor) = before {
            if let Some(pos) = commits.iter().position(|c| c.id == cursor) {
                commits = commits.split_off(pos + 1);
            } else {
                commits.retain(|c| c.id != cursor);
            }
        }
        let total = commits.len();
        let cap = limit.clamp(1, MAX_LOG_LIMIT);
        let truncated = total > cap;
        let mut entries = Vec::new();
        for c in commits.into_iter().take(cap) {
            let changes = Self::changes_count(&ctx.home, &c)?;
            entries.push(WorkLogEntry {
                id: c.id,
                parent: c.parent,
                author: c.author.clone(),
                time: c.time,
                message: c.message.clone(),
                changes,
                on_head: head_anc.contains(&c.id),
                in_upstream: up_anc.contains(&c.id),
            });
        }
        let summary = match head {
            Some(id) => Self::read_commit(&ctx.home, id)?
                .as_ref()
                .map(CommitSummary::from),
            None => None,
        };
        Ok(WorkLog {
            head: summary,
            commits: entries,
            total,
            truncated,
        })
    }

    fn log_full(&self, home: &Path) -> Result<WorkLog, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?;
        let head_anc = Self::ancestors(&ctx.home, head)?;
        let up_anc = match &ctx.upstream {
            Some((up, _)) => Self::ancestors(up, Self::head(up)?)?,
            None => BTreeSet::new(),
        };
        let mut commits = Self::all_commits(&ctx.home)?;
        commits.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.id.cmp(&a.id)));
        let total = commits.len();
        let mut entries = Vec::new();
        for c in commits {
            let changes = Self::changes_count(&ctx.home, &c)?;
            entries.push(WorkLogEntry {
                id: c.id,
                parent: c.parent,
                author: c.author.clone(),
                time: c.time,
                message: c.message.clone(),
                changes,
                on_head: head_anc.contains(&c.id),
                in_upstream: up_anc.contains(&c.id),
            });
        }
        let summary = match head {
            Some(id) => Self::read_commit(&ctx.home, id)?
                .as_ref()
                .map(CommitSummary::from),
            None => None,
        };
        Ok(WorkLog {
            head: summary,
            commits: entries,
            total,
            truncated: false,
        })
    }

    fn commit_view(&self, home: &Path, id: u64) -> Result<CommitDetail, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let c = Self::read_commit(&ctx.home, id)?.ok_or_else(|| format!("没有提交点 {id}"))?;
        let parent_tree = match c.parent {
            Some(p) => Self::tree(&ctx.home, Some(p))?,
            None => BTreeMap::new(),
        };
        let mut changes = Vec::new();
        for ch in tree_changes(&parent_tree, &c.tree) {
            let size = if ch.kind == ChangeKind::Delete {
                0
            } else {
                asset_size(&ctx.home.join(OBJECTS), &ch.hash).unwrap_or(0)
            };
            let media = media_hint(&ch.path).map(|(m, _)| m.to_string());
            changes.push(ChangeView {
                path: ch.path,
                kind: ch.kind,
                hash: ch.hash,
                size,
                media_type: media,
            });
        }
        let truncated = changes.len() > MAX_COMMIT_CHANGES;
        changes.truncate(MAX_COMMIT_CHANGES);
        Ok(CommitDetail {
            id: c.id,
            parent: c.parent,
            author: c.author,
            time: c.time,
            message: c.message,
            changes,
            changes_truncated: truncated,
        })
    }

    fn commit_file(&self, home: &Path, id: u64, path: &str) -> Result<CommitFileView, String> {
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let rel = clean_rel(path)?;
        let c = Self::read_commit(&ctx.home, id)?.ok_or_else(|| format!("没有提交点 {id}"))?;
        let hash = c
            .tree
            .get(&rel)
            .cloned()
            .ok_or_else(|| format!("提交 {id} 里没有路径 {rel}"))?;
        let (size, bytes) = asset_head(&ctx.home.join(OBJECTS), &hash, VERSION_TEXT_LIMIT)?;
        let media = media_hint(&rel);
        let binary = media.map(|(_, b)| b).unwrap_or(false);
        let (text, truncated, too_large) = if binary {
            (None, false, size > VERSION_TEXT_LIMIT as u64)
        } else {
            let take = VERSION_TEXT_LIMIT.min(bytes.len());
            match std::str::from_utf8(&bytes[..take]) {
                Ok(t) if !bytes[..take].contains(&0) => (
                    Some(t.to_string()),
                    size > take as u64,
                    size > VERSION_TEXT_LIMIT as u64,
                ),
                _ => (None, false, false),
            }
        };
        Ok(CommitFileView {
            path: rel,
            hash,
            size,
            media_type: media.map(|(m, _)| m.to_string()),
            text,
            truncated,
            too_large,
        })
    }

    fn diff(&self, home: &Path, req: &DiffRequest) -> Result<DiffReport, String> {
        if !req.paths.is_empty() {
            validate_paths(&req.paths)?;
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        let head = Self::head(&ctx.home)?;
        let head_tree = Self::tree(&ctx.home, head)?;
        let stage = Self::stage_for_head(&ctx.home, head)?;
        let (changes, old, new) = match req.scope {
            DiffScope::Working => {
                let reference = stage
                    .as_ref()
                    .map(|s| s.tree.clone())
                    .unwrap_or_else(|| head_tree.clone());
                let visible = Self::visible(&ctx.root, &ctx.home)?;
                let mut disk: BTreeMap<String, String> = BTreeMap::new();
                for rel in &visible {
                    if let Some(scan) = self.scan_at(&ctx.root, rel)? {
                        disk.insert(rel.clone(), scan.hash);
                    }
                }
                for rel in reference.keys() {
                    if disk.contains_key(rel) {
                        continue;
                    }
                    if let Some(scan) = self.scan_at(&ctx.root, rel)? {
                        disk.insert(rel.clone(), scan.hash);
                    }
                }
                (
                    working_changes(&reference, &disk),
                    Side::Tree(reference),
                    Side::Disk,
                )
            }
            DiffScope::Staged => {
                let s = stage.as_ref().ok_or_else(|| {
                    "没有暂存区：先用 work add 暂存路径，再看 staged 差异".to_string()
                })?;
                (
                    tree_changes(&head_tree, &s.tree),
                    Side::Tree(head_tree.clone()),
                    Side::Tree(s.tree.clone()),
                )
            }
            DiffScope::Branch => {
                let Some((up, _)) = &ctx.upstream else {
                    return Err("未设置上游：不能比较本分支与上游".to_string());
                };
                let up_tree = Self::tree(up, Self::head(up)?)?;
                (
                    tree_changes(&up_tree, &head_tree),
                    Side::Tree(up_tree),
                    Side::Tree(head_tree.clone()),
                )
            }
            DiffScope::Commit => {
                let id = req
                    .commit
                    .ok_or_else(|| "work diff scope=commit 要给 commit（提交号）".to_string())?;
                let c =
                    Self::read_commit(&ctx.home, id)?.ok_or_else(|| format!("没有提交点 {id}"))?;
                let parent_tree = match c.parent {
                    Some(p) => Self::tree(&ctx.home, Some(p))?,
                    None => BTreeMap::new(),
                };
                (
                    tree_changes(&parent_tree, &c.tree),
                    Side::Tree(parent_tree),
                    Side::Tree(c.tree),
                )
            }
        };
        let filtered: Vec<Change> = if req.paths.is_empty() {
            changes
        } else {
            changes
                .into_iter()
                .filter(|c| {
                    req.paths
                        .iter()
                        .any(|p| c.path == *p || c.path.starts_with(&format!("{p}/")))
                })
                .collect()
        };
        let total = filtered.len();
        let truncated = total > MAX_DIFF_FILES;
        let mut entries = Vec::new();
        for ch in filtered.into_iter().take(MAX_DIFF_FILES) {
            entries.push(self.diff_entry(&ctx, &ch, &old, &new)?);
        }
        Ok(DiffReport {
            scope: req.scope,
            entries,
            total,
            truncated,
        })
    }

    fn restore(&self, home: &Path, paths: &[String]) -> Result<RestoreReport, String> {
        if paths.is_empty() {
            return Err("restore 要给至少一条路径".to_string());
        }
        let (ctx, _gate, _files) = self.ctx(home, false)?;
        if Self::read_replay(&ctx.home)?.is_some() {
            return Err("有未完成的冲突：冲突期间请编辑后用 work add 解决".to_string());
        }
        let head_tree = Self::tree(&ctx.home, Self::head(&ctx.home)?)?;
        let mut targets: BTreeSet<String> = BTreeSet::new();
        for raw in paths {
            let rel = clean_rel(raw)?;
            if head_tree.contains_key(&rel) {
                targets.insert(rel);
                continue;
            }
            let prefix = format!("{rel}/");
            let hits: Vec<String> = head_tree
                .keys()
                .filter(|p| p.starts_with(&prefix))
                .cloned()
                .collect();
            if hits.is_empty() {
                return Err(format!("路径不在当前分支头里，无法恢复：{rel}"));
            }
            targets.extend(hits);
        }
        let objects = ctx.home.join(OBJECTS);
        let mut restored = Vec::new();
        let mut unchanged = 0usize;
        for rel in targets {
            let hash = head_tree.get(&rel).cloned().unwrap_or_default();
            let disk = self.scan_at(&ctx.root, &rel)?.map(|s| s.hash);
            if disk.as_deref() == Some(hash.as_str()) {
                unchanged += 1;
                continue;
            }
            materialize(&objects, &hash, &ctx.root, &rel)?;
            restored.push(rel);
        }
        Ok(RestoreReport {
            restored,
            unchanged,
        })
    }

    fn ignore(&self, home: &Path, op: &str, patterns: &[String]) -> Result<IgnoreReport, String> {
        let home = absolute(home)?;
        let meta = Self::load_messages(&home, self.state_root.as_deref())?;
        let (_gate, _files) = self.lock_homes(std::slice::from_ref(&home))?;
        let root = Self::root_of(&meta);
        let path = home.join(WORKIGNORE);
        let mut lines: Vec<String> = match fs::read_to_string(&path) {
            Ok(t) => t.lines().map(|l| l.to_string()).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                WORKIGNORE_SEED.lines().map(|l| l.to_string()).collect()
            }
            Err(e) => return Err(format!("读 {WORKIGNORE} 失败：{e}")),
        };
        match op {
            "list" => {
                if !patterns.is_empty() {
                    return Err("list 不收 patterns（要改规则用 add / remove）".to_string());
                }
            }
            "add" => {
                if patterns.is_empty() {
                    return Err("add 要给至少一条规则（patterns）".to_string());
                }
                for p in patterns {
                    rules::check_rule(p)?;
                    let rule = p.trim();
                    if lines.iter().any(|line| line.trim() == rule) {
                        continue;
                    }
                    lines.push(rule.to_string());
                }
            }
            "remove" => {
                if patterns.is_empty() {
                    return Err("remove 要给至少一条规则（patterns）".to_string());
                }
                for p in patterns {
                    let rule = p.trim();
                    if rule.is_empty() {
                        return Err("remove 的规则不能是空行".to_string());
                    }
                    lines.retain(|line| line.trim() != rule);
                }
            }
            other => return Err(format!("op 只认 list / add / remove，收到：{other}")),
        }
        if op != "list" {
            let text = rules::join_rules(&lines);
            if text.len() > rules::MAX_RULE_BYTES {
                return Err(format!(
                    "过滤名单太长（{} 字节，上限 {}）",
                    text.len(),
                    rules::MAX_RULE_BYTES
                ));
            }
            if lines.len() > rules::MAX_RULE_LINES {
                return Err(format!(
                    "过滤名单行数太多（{} 行，上限 {}）",
                    lines.len(),
                    rules::MAX_RULE_LINES
                ));
            }
            Rules::compile(&root, &text)?;
            atomic_write(&path, text.as_bytes())?;
        }
        Ok(IgnoreReport { rules: lines })
    }

    fn recover(&self, home: &Path) -> Result<(), String> {
        let home = absolute(home)?;
        let _meta = Self::load_messages(&home, self.state_root.as_deref())?;
        Ok(())
    }
}

enum Side {
    Tree(Tree),
    Disk,
}

enum SideText {
    Absent,
    Binary,
    Text(String),
}

impl LocalBackend {
    fn side_size(&self, ctx: &Ctx, side: &Side, rel: &str) -> Result<u64, String> {
        match side {
            Side::Tree(t) => match t.get(rel) {
                Some(h) => asset_size(&ctx.home.join(OBJECTS), h),
                None => Ok(0),
            },
            Side::Disk => Ok(self.scan_at(&ctx.root, rel)?.map(|s| s.size).unwrap_or(0)),
        }
    }

    fn side_text(&self, ctx: &Ctx, side: &Side, rel: &str) -> Result<SideText, String> {
        match side {
            Side::Tree(t) => match t.get(rel) {
                None => Ok(SideText::Absent),
                Some(h) => {
                    let (size, bytes) =
                        asset_head(&ctx.home.join(OBJECTS), h, MAX_DIFF_TEXT_BYTES)?;
                    if size > MAX_DIFF_TEXT_BYTES as u64 {
                        return Ok(SideText::Binary);
                    }
                    match String::from_utf8(bytes) {
                        Ok(t) if !t.contains('\0') => Ok(SideText::Text(t)),
                        _ => Ok(SideText::Binary),
                    }
                }
            },
            Side::Disk => match self.scan_at(&ctx.root, rel)? {
                None => Ok(SideText::Absent),
                Some(_) => {
                    let path = safe_under(&ctx.root, rel)?;
                    let scan = scan_path(
                        &path,
                        Some(MAX_DIFF_TEXT_BYTES),
                        self.chunk_threshold,
                        self.chunk_bytes,
                    )?;
                    match scan.text {
                        Some(t) => Ok(SideText::Text(t)),
                        None => Ok(SideText::Binary),
                    }
                }
            },
        }
    }

    fn diff_entry(
        &self,
        ctx: &Ctx,
        ch: &Change,
        old: &Side,
        new: &Side,
    ) -> Result<DiffEntry, String> {
        let binary_hint = media_hint(&ch.path).map(|(_, b)| b).unwrap_or(false);
        let new_size = match ch.kind {
            ChangeKind::Delete => 0,
            _ => self.side_size(ctx, new, &ch.path)?,
        };
        let old_size = self.side_size(ctx, old, &ch.path)?;
        let too_large =
            new_size > MAX_DIFF_TEXT_BYTES as u64 || old_size > MAX_DIFF_TEXT_BYTES as u64;
        let mut entry = DiffEntry {
            path: ch.path.clone(),
            kind: ch.kind,
            size: new_size,
            binary: binary_hint,
            too_large,
            truncated: false,
            diff: None,
        };
        if binary_hint || too_large {
            return Ok(entry);
        }
        let text = |side: &Side| -> Result<String, String> {
            match self.side_text(ctx, side, &ch.path)? {
                SideText::Absent => Ok(String::new()),
                SideText::Text(t) => Ok(t),
                SideText::Binary => Err(String::new()),
            }
        };
        let (Ok(o), Ok(n)) = (text(old), text(new)) else {
            entry.binary = true;
            return Ok(entry);
        };
        let hunks = diff_text(&o, &n);
        let mut rendered = render_hunks(&ch.path, &hunks);
        if rendered.chars().count() > MAX_DIFF_RENDER_CHARS {
            rendered = rendered.chars().take(MAX_DIFF_RENDER_CHARS).collect();
            rendered.push_str("\n…（diff 已截断）");
            entry.truncated = true;
        }
        entry.diff = Some(rendered);
        Ok(entry)
    }
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|e| format!("解析路径失败 {}：{}", path.display(), e))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("建目录失败 {}：{}", parent.display(), e))?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}-{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("work"),
        std::process::id(),
        nanos()
    ));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("创建临时文件失败：{}", e))?;
        f.write_all(bytes)
            .map_err(|e| format!("写临时文件失败：{}", e))?;
        f.sync_all()
            .map_err(|e| format!("同步临时文件失败：{}", e))?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("原子替换失败 {}：{}", path.display(), e)
    })
}

fn check_no_markers(root: &Path, rel: &str) -> Result<(), String> {
    let path = safe_under(root, rel)?;
    let file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("读冲突文件失败 {}：{}", path.display(), e)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_DIFF_TEXT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读冲突文件失败 {}：{}", path.display(), e))?;
    if bytes.len() > MAX_DIFF_TEXT_BYTES || bytes.contains(&0) {
        return Ok(());
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(());
    };
    if text.lines().any(|line| {
        line.starts_with("<<<<<<< local")
            || line == "======="
            || line.starts_with(">>>>>>> upstream")
    }) {
        return Err(format!("冲突文件仍含冲突标记：{rel}——解决后再 work add"));
    }
    Ok(())
}

/// 根占用登记：一个可写根目录只能属于一个实例；状态目录可由 SOLOMNI_WORK_STATE 指定。
fn state_root() -> PathBuf {
    if let Some(v) = std::env::var_os("SOLOMNI_WORK_STATE")
        && !v.is_empty()
    {
        return PathBuf::from(v);
    }
    #[cfg(windows)]
    if let Some(v) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(v).join("Solomni").join("work");
    }
    if let Some(v) = std::env::var_os("XDG_STATE_HOME")
        && !v.is_empty()
    {
        return PathBuf::from(v).join("solomni-work");
    }
    if let Some(v) = std::env::var_os("HOME")
        && !v.is_empty()
    {
        return PathBuf::from(v)
            .join(".local")
            .join("state")
            .join("solomni-work");
    }
    std::env::temp_dir().join("solomni-work")
}

fn claim_root(root: &Path, home: &Path, configured: Option<&Path>) -> Result<(), String> {
    let root_canon = canonical(root)?;
    let home_canon = canonical(home).unwrap_or_else(|_| home.to_path_buf());
    let state = configured.map(Path::to_path_buf).unwrap_or_else(state_root);
    let dir = state.join("roots");
    fs::create_dir_all(&dir).map_err(|e| format!("建 work 根登记目录失败：{e}"))?;
    let _lock = lock_within(
        &state.join("registry.lock"),
        Duration::from_secs(REGISTRY_WAIT_SECS),
        "work 根登记",
    )?;
    let key = content_hash(slash(&root_canon).as_bytes());
    let path = dir.join(format!("{key}.json"));
    if let Ok(text) = fs::read_to_string(&path)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(owner) = value.get("home").and_then(|v| v.as_str())
    {
        let owner_path = PathBuf::from(owner);
        let owner_alive = owner_path.join(CONFIG).is_file();
        if owner_alive && slash(&owner_path) != slash(&home_canon) {
            return Err(format!(
                "本分支根目录已被另一个 work 占用：{}（当前实例：{}）",
                owner,
                slash(&home_canon)
            ));
        }
    }
    let body = serde_json::json!({ "home": slash(&home_canon) }).to_string();
    atomic_write(&path, body.as_bytes())?;
    Ok(())
}
