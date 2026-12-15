//! 目的：work_diff 用例——四个范围的文件级差异（工作副本 / 暂存 / 分支对 main / 提交对父）。
//! 管：work_diff 与逐路径差异条目（文本渲染、二进制与过大的元信息）。
//! 不管：行级 diff 引擎（workbench::line_diff）、状态（status.rs）；回执渲染在 domain::work_tools。
//! 联动：service.rs 的底座与树重建；内容对象与沙箱扫描经 WorkStore 端口。

use super::*;
use crate::units::business::versions::api::{
    Change, ChangeKind, DiffEntry, DiffReport, DiffRequest, DiffScope, media_hint,
};
use crate::units::business::versions::domain::workstore::{tree_changes, working_changes};
use crate::units::business::workbench::api::{diff_text, render_hunks};

/// 目的：单文件 diff 输入文本上限（超过不做行级比较，只给元信息）。
const MAX_DIFF_TEXT_BYTES: usize = 256 * 1024;
/// 目的：单文件渲染后 diff 的字符上限（超出截断并注明）。
const MAX_DIFF_RENDER_CHARS: usize = 16 * 1024;
/// 目的：一次 diff 最多列出的路径数（其余只计数）。
const MAX_DIFF_FILES: usize = 50;

/// 目的：diff 一侧内容的来源：一棵树（内容对象）或沙箱磁盘。
enum Side {
    Tree(Tree),
    Disk,
}

/// 目的：一侧路径的文本判定：缺席（差异里按空文本算）/ 二进制 / 文本。
enum SideText {
    Absent,
    Binary,
    Text(String),
}

impl VersionService {
    /// 目的：按范围算差异清单，逐路径给渲染后的文本 diff；二进制 / 过大只给元信息。
    /// 约束：只读；paths 过滤按文件或文件夹前缀；条目超上限只计数（total / truncated）。
    pub(super) fn work_diff(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &DiffRequest,
    ) -> Result<DiffReport, String> {
        if !req.paths.is_empty() {
            validate_paths(&req.paths)?;
        }
        let gate = self.gate(work);
        let _g = gate.lock().unwrap_or_else(|e| e.into_inner());
        let _shared = self.shared_guard(work)?;
        let (shared, store, sandbox) = self.agent_roots(work, agent)?;
        let _lock = self.store.lock(&store)?;
        self.recover_locked(work, &shared, &store)?;
        let (_head, main_tree) = self.head_tree(&store)?;
        let (branch_id, branch_tree) = self.branch_tree(&store, session)?;
        let stage = self.store.read_stage(&store, session)?;
        let (changes, old, new) = match req.scope {
            DiffScope::Working => {
                let active = stage
                    .as_ref()
                    .filter(|s| s.base == branch_id || s.rebase.is_some());
                let reference = active
                    .map(|s| s.tree.clone())
                    .unwrap_or_else(|| branch_tree.clone());
                let mut disk: BTreeMap<String, String> = BTreeMap::new();
                for rel in self.store.list(&sandbox)? {
                    if let Some(v) = self.store.scan_under(&sandbox, &rel, None)? {
                        disk.insert(rel, v.hash);
                    }
                }
                (
                    working_changes(&reference, &disk),
                    Side::Tree(reference),
                    Side::Disk,
                )
            }
            DiffScope::Staged => {
                let s = stage
                    .as_ref()
                    .filter(|s| s.base == branch_id && s.rebase.is_none())
                    .ok_or_else(|| {
                        "没有暂存区：先用 work_add 暂存路径，再看 staged 差异".to_string()
                    })?;
                (
                    tree_changes(&branch_tree, &s.tree),
                    Side::Tree(branch_tree.clone()),
                    Side::Tree(s.tree.clone()),
                )
            }
            DiffScope::Branch => (
                tree_changes(&main_tree, &branch_tree),
                Side::Tree(main_tree),
                Side::Tree(branch_tree),
            ),
            DiffScope::Commit => {
                let id = req
                    .commit
                    .ok_or_else(|| "work_diff scope=commit 要给 commit（提交号）".to_string())?;
                let c = self
                    .store
                    .read_commit(&store, id)?
                    .ok_or_else(|| format!("没有提交点 {}", id))?;
                let parent_tree = match c.parent {
                    Some(p) => Self::tree_of(self.store.as_ref(), &store, p)?,
                    None => Tree::new(),
                };
                let tree = Self::tree_of(self.store.as_ref(), &store, id)?;
                (
                    tree_changes(&parent_tree, &tree),
                    Side::Tree(parent_tree),
                    Side::Tree(tree),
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
                        .any(|p| c.path == *p || c.path.starts_with(&format!("{}/", p)))
                })
                .collect()
        };
        let total = filtered.len();
        let truncated = total > MAX_DIFF_FILES;
        let mut entries = Vec::new();
        for ch in filtered.into_iter().take(MAX_DIFF_FILES) {
            entries.push(self.diff_entry(&store, &sandbox, &ch, &old, &new)?);
        }
        Ok(DiffReport {
            scope: req.scope,
            entries,
            total,
            truncated,
        })
    }

    /// 目的：一条路径的差异：文本渲染 hunks；二进制 / 过大 / 非 UTF-8 只给元信息。
    fn diff_entry(
        &self,
        store: &Path,
        sandbox: &Path,
        ch: &Change,
        old: &Side,
        new: &Side,
    ) -> Result<DiffEntry, String> {
        let binary_hint = media_hint(&ch.path).map(|h| h.binary).unwrap_or(false);
        let new_size = match ch.kind {
            ChangeKind::Delete => 0,
            _ => self.side_size(store, sandbox, new, &ch.path)?,
        };
        let old_size = self.side_size(store, sandbox, old, &ch.path)?;
        let cap = MAX_DIFF_TEXT_BYTES as u64;
        let too_large = new_size > cap || old_size > cap;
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
            match self.side_text(store, sandbox, side, &ch.path)? {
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
            rendered.push_str("\n…（diff 已截断，用 read 看两侧全文）");
            entry.truncated = true;
        }
        entry.diff = Some(rendered);
        Ok(entry)
    }

    /// 目的：一侧路径的字节数（缺席 = 0）。
    fn side_size(
        &self,
        store: &Path,
        sandbox: &Path,
        side: &Side,
        rel: &str,
    ) -> Result<u64, String> {
        match side {
            Side::Tree(t) => match t.get(rel) {
                Some(h) => self.store.stat_object(store, h),
                None => Ok(0),
            },
            Side::Disk => Ok(self.store.stat_under(sandbox, rel)?.unwrap_or(0)),
        }
    }

    /// 目的：一侧路径的文本判定：缺席 / 二进制（非 UTF-8 或含 NUL）/ 文本；沙箱侧按上限读预览。
    fn side_text(
        &self,
        store: &Path,
        sandbox: &Path,
        side: &Side,
        rel: &str,
    ) -> Result<SideText, String> {
        match side {
            Side::Tree(t) => match t.get(rel) {
                None => Ok(SideText::Absent),
                Some(h) => {
                    let bytes = self.store.read_object(store, h)?;
                    match String::from_utf8(bytes) {
                        Ok(t) if !t.contains('\0') => Ok(SideText::Text(t)),
                        _ => Ok(SideText::Binary),
                    }
                }
            },
            Side::Disk => match self
                .store
                .scan_under(sandbox, rel, Some(MAX_DIFF_TEXT_BYTES))?
            {
                None => Ok(SideText::Absent),
                Some(v) => match v.text {
                    Some(t) if !t.contains('\0') => Ok(SideText::Text(t)),
                    _ => Ok(SideText::Binary),
                },
            },
        }
    }
}
