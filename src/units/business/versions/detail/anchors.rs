//! 目的：`WorkAux` 的文件系统实现——产品工作区目录里的锚点索引与会话 work 清单。
//! 管：`.anchors/<session>.json` 的读写与 `.works/<树>` 下的 agent work 目录列出。
//! 不管：锚点语义、work 版本语义；路径拼法问 workspace::topology。
//! 联动：作为 `WorkAux` 在组合根注入 `VersionService`；路径来自 `workspace::api::topology`。

use crate::kernel::api::fs as kfs;
use crate::kernel::api::fs::Expect;
use crate::units::business::versions::ports::{AnchorEntry, WorkAux};
use crate::units::business::workspace::api::topology;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct FsWorkAux;

impl Default for FsWorkAux {
    fn default() -> Self {
        Self::new()
    }
}

impl FsWorkAux {
    pub fn new() -> FsWorkAux {
        FsWorkAux
    }

    fn anchor_file(workspace_dir: &Path, session: &str) -> PathBuf {
        topology::anchors(workspace_dir).join(format!("{session}.json"))
    }
}

impl WorkAux for FsWorkAux {
    fn read_anchors(
        &self,
        workspace_dir: &Path,
        session: &str,
    ) -> Result<BTreeMap<u64, AnchorEntry>, String> {
        let path = Self::anchor_file(workspace_dir, session);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let map: BTreeMap<u64, AnchorEntry> = serde_json::from_str(&text)
                    .map_err(|e| format!("锚点索引非法（{}）：{e}", path.display()))?;
                Ok(map)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(format!("读锚点索引失败（{}）：{e}", path.display())),
        }
    }

    fn write_anchors(
        &self,
        workspace_dir: &Path,
        session: &str,
        lines: &BTreeMap<u64, AnchorEntry>,
    ) -> Result<(), String> {
        let path = Self::anchor_file(workspace_dir, session);
        let dir = topology::anchors(workspace_dir);
        kfs::ensure_dir(&dir).map_err(|fault| format!("建锚点目录失败：{}", fault.message))?;
        let text =
            serde_json::to_string_pretty(lines).map_err(|e| format!("序列化锚点失败：{e}"))?;
        kfs::write(None, &path, text.as_bytes(), Expect::Any)
            .map_err(|fault| format!("写锚点索引失败（{}）：{}", path.display(), fault.message))?;
        Ok(())
    }

    fn session_works(&self, workspace_dir: &Path, tree: &str) -> Result<Vec<PathBuf>, String> {
        let dir = topology::works(workspace_dir).join(tree);
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("列会话 work 失败（{}）：{e}", dir.display())),
        };
        let mut out = Vec::new();
        for e in entries.flatten() {
            let p = e.path().join(".work");
            if p.is_dir() {
                out.push(p);
            }
        }
        out.sort();
        Ok(out)
    }
}
