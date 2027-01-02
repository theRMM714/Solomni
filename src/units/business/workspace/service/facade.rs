//! 目的：`Workspace` 用例面的唯一 trait 实现——读记录后直接转发到端口。
//! 管：入站用例到端口调用（或 ops.rs 台账用例）的映射（create / ensure / by_root / rename / rebind_root / root_missing / shared_root /
//!   list / remove / top / policy / is_external / shared_lock_path / write_work / work_has / read_work / trees / ensure_layout /
//!   discard_layout / roots / files / usage）。
//! 不管：台账用例的规则（在 ops.rs）；版本化用例（在 `versions` 单元）；落盘机制（detail）。
//! 联动：`api::Workspace` 的唯一实现就是本文件；组合根注入 `FsWorkspace` 与策略表。

use super::*;
use crate::units::business::workbench::api::{WorkFiles, WorkRoots, WorkUsage};
use crate::units::business::workspace::api::{
    PlaceCtx, WorkSnip, Workspace, WorkspaceSpec, WorkspaceTop,
};
use std::path::PathBuf;

impl Workspace for WorkspaceService {
    fn create(&self, spec: &WorkspaceSpec, place: &PlaceCtx<'_>) -> Result<WorkspaceTop, String> {
        self.create_workspace(spec, place)
    }

    fn ensure(&self, spec: &WorkspaceSpec, place: &PlaceCtx<'_>) -> Result<WorkspaceTop, String> {
        self.ensure_workspace(spec, place)
    }

    fn ensure_default(&self) -> Result<WorkspaceTop, String> {
        self.ensure_default_workspace()
    }

    fn by_root(&self, root: &std::path::Path) -> Result<Option<WorkspaceTop>, String> {
        let snapshot = self.dirs.snapshot()?;
        let locus = crate::kernel::api::locus::locus_of(root)
            .ok()
            .map(|l| l.key());
        Ok(snapshot.by_root(root, locus.as_deref()))
    }

    fn fresh_by_root(&self, root: &std::path::Path) -> Result<Option<WorkspaceTop>, String> {
        self.by_root(root)
    }

    fn rename(&self, workspace: &str, name: &str) -> Result<WorkspaceTop, String> {
        self.rename_workspace(workspace, name)
    }

    fn rebind_root(
        &self,
        workspace: &str,
        root: &std::path::Path,
        place: &PlaceCtx<'_>,
        confirm: bool,
    ) -> Result<WorkspaceTop, String> {
        self.rebind_root(workspace, root, place, confirm)
    }

    fn shared_root(&self, workspace: &str) -> Result<PathBuf, String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.shared_root(&top)
    }

    fn layout_is_persistent(&self) -> bool {
        self.dirs.persistent()
    }

    fn list(&self) -> Result<Vec<WorkspaceTop>, String> {
        self.snapshot()?.list()
    }

    fn snapshot(
        &self,
    ) -> Result<std::sync::Arc<crate::units::business::workspace::api::WorkspaceSnapshot>, String>
    {
        self.dirs.snapshot()
    }

    fn fresh_top(&self, workspace: &str) -> Result<WorkspaceTop, String> {
        self.dirs.read(workspace)
    }

    fn remove(&self, workspace: &str) -> Result<(), String> {
        self.remove_workspace(workspace)
    }

    fn top(&self, workspace: &str) -> Result<WorkspaceTop, String> {
        self.snapshot()?.read(workspace)
    }

    fn record(&self, top: &WorkspaceTop) -> Result<(), String> {
        self.dirs.write(top)
    }

    fn tree_top(&self, tree: &str) -> Result<WorkspaceTop, String> {
        // 树名 = 根会话名，会话名全局唯一，所以这里最多命中一个工作区（不靠猜测、不取第一个）。
        for top in self.list_workspaces()? {
            if self.dirs.trees(&top.id)?.iter().any(|t| t == tree) {
                return Ok(top);
            }
        }
        Err(format!("没有工作区挂这棵会话树：{}", tree))
    }

    fn is_external(&self, workspace: &str) -> bool {
        match self.snapshot().and_then(|s| s.read(workspace)) {
            Ok(top) => top.external(),
            Err(_) => false,
        }
    }

    fn shared_lock_path(&self, workspace: &str) -> Result<Option<PathBuf>, String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.shared_lock_path(&top)
    }

    fn write_work(&self, workspace: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.write_work(&top, name, bytes)
    }

    fn write_work_from(
        &self,
        workspace: &str,
        name: &str,
        source: &std::path::Path,
    ) -> Result<(), String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.write_work_from(&top, name, source)
    }

    fn work_has(&self, workspace: &str, name: &str) -> bool {
        self.fresh_top(workspace)
            .map(|top| self.dirs.work_has(&top, name))
            .unwrap_or(false)
    }

    fn read_work(&self, workspace: &str, rel: &str, cap: u64) -> Result<Option<WorkSnip>, String> {
        let top = self.top(workspace)?;
        self.dirs.read_work(&top, rel, cap)
    }

    fn trees(&self, workspace: &str) -> Result<Vec<String>, String> {
        self.snapshot()?.trees_of(workspace)
    }

    fn ensure_layout(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<(), String> {
        let top = self.fresh_top(workspace)?;
        // 同一棵会话树不能同时挂在两个工作区下：树名就是根会话名，反查（tree_top）靠这条唯一性成立。
        if let Ok(owner) = self.tree_top(tree)
            && owner.id != top.id
        {
            return Err(format!(
                "会话树名「{}」已经被工作区「{}」占用：树名就是根会话名，请换一个会话名",
                tree, owner.id
            ));
        }
        self.dirs.ensure_tree(&top, tree, agents)
    }

    fn discard_layout(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<(), String> {
        // 工作区记录已经不在 = 没有东西可撤（失败的创建把记录一起回滚了）。
        let Ok(top) = self.fresh_top(workspace) else {
            return Ok(());
        };
        self.dirs.discard_tree(&top, tree, agents)
    }

    fn roots(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<WorkRoots, String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.tree_roots(&top, tree, agents)
    }

    fn files(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<WorkFiles, String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.tree_files(&top, tree, agents)
    }

    fn usage(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<WorkUsage, String> {
        let top = self.fresh_top(workspace)?;
        self.dirs.tree_usage(&top, tree, agents)
    }
}
