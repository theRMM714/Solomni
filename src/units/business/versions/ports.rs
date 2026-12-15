//! 目的：版本化适配层的出站端口——产品侧 work 辅助状态的读写（锚点索引与会话 work 清单），由 detail 实现。
//! 管：`WorkAux`（锚点索引读写、按树列出会话 work 目录）与锚点条目形状。
//! 不管：版本库语义（solomni-work）；目录在哪（workspace 的 topology）；锚点在会话里的语义（versions service）。
//! 联动：service.rs 持有 `WorkAux`；detail/anchors.rs 提供文件系统实现。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 目的：一条消息锚点的落盘形状：快照提交号 + 所在 work 实例目录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorEntry {
    pub commit: u64,
    pub home: String,
}

/// 目的：版本化适配层需要的产品文件面。
pub trait WorkAux: Send + Sync {
    /// 目的：读某个会话的锚点索引；没有文件 = 空表。
    fn read_anchors(
        &self,
        workspace_dir: &Path,
        session: &str,
    ) -> Result<BTreeMap<u64, AnchorEntry>, String>;
    /// 目的：写某个会话的锚点索引（整份覆盖）。
    fn write_anchors(
        &self,
        workspace_dir: &Path,
        session: &str,
        lines: &BTreeMap<u64, AnchorEntry>,
    ) -> Result<(), String>;
    /// 目的：列出某棵树已存在的会话 work 目录（`.works/<树>/<agent>/.work`）。
    fn session_works(&self, workspace_dir: &Path, tree: &str) -> Result<Vec<PathBuf>, String>;
}
