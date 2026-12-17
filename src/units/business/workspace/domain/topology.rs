//! 目的：一个工作区目录的内部布局——元数据、共享区、版本库与会话树，路径只在这里拼。
//! 管：`workspace.yaml` 的位置、`work/`、`.work/`、`trees/<树>/<agent>/`，以及共享区的落点解析。
//! 不管：这些目录谁在什么时机建（`service` 与端口）；版本库里的内容（在 `versions`）。
//! 联动：`detail/fs_workspace.rs` 按这里拼路径；`docs/session/session-model.md` 画同一份布局。

use crate::units::business::workspace::domain::entity::WorkspaceTop;
use std::path::{Path, PathBuf};

/// 目的：工作区元数据文件名（相对工作区目录）。
pub const META: &str = "workspace.yaml";

/// 目的：产品内共享区目录名（相对工作区目录）。
pub const WORK: &str = "work";

/// 目的：版本库目录名（相对工作区目录）：提交记录与内容寻址对象。
pub const STORE: &str = ".work";

/// 目的：上传暂存目录名（相对工作区目录）：可续传上传的分片与元数据，不属于共享区内容。
pub const UPLOADS: &str = ".uploads";

/// 目的：会话级 work 实例目录（每棵树每个 agent 一份；根目录是各自沙箱）。
pub const WORKS: &str = ".works";

/// 目的：消息锚点与 fork 来源索引目录（产品状态，不放进 work 实例）。
pub const ANCHORS: &str = ".anchors";

/// 目的：会话树目录名（相对工作区目录）。
pub const TREES: &str = "trees";

/// 目的：工作区元数据文件路径。
pub fn meta_file(dir: &Path) -> PathBuf {
    dir.join(META)
}

/// 目的：产品内共享区目录路径。
pub fn work(dir: &Path) -> PathBuf {
    dir.join(WORK)
}

/// 目的：版本库目录路径。
pub fn store(dir: &Path) -> PathBuf {
    dir.join(STORE)
}

/// 目的：上传暂存目录路径。
pub fn uploads(dir: &Path) -> PathBuf {
    dir.join(UPLOADS)
}

/// 目的：某棵会话树某 agent 的 work 实例目录。
pub fn works(dir: &Path) -> PathBuf {
    dir.join(WORKS)
}

/// 目的：某棵会话树某 agent 的 work 实例目录。
pub fn session_work(dir: &Path, tree: &str, agent: &str) -> PathBuf {
    dir.join(WORKS).join(tree).join(agent).join(STORE)
}

/// 目的：锚点索引目录。
pub fn anchors(dir: &Path) -> PathBuf {
    dir.join(ANCHORS)
}

/// 目的：会话树目录的父目录路径。
pub fn trees(dir: &Path) -> PathBuf {
    dir.join(TREES)
}

/// 目的：一棵会话树的主目录（各 agent 私沙与围栏挂载的稳定根）。
pub fn tree(dir: &Path, tree: &str) -> PathBuf {
    trees(dir).join(tree)
}

/// 目的：共享区落点：绑了外部根就是它，否则是产品内的 `work/`。
/// 约束：只看记录，不判存在——外部根失效由调用方按需如实报错。
pub fn shared(top: &WorkspaceTop, dir: &Path) -> PathBuf {
    top.root.clone().unwrap_or_else(|| work(dir))
}
