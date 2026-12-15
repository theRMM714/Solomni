//! 目的：推送与拉取的三方合并——合并结果、改动与冲突都在这里判。
//! 管：`Conflict` / `ConflictAt` / `MergePlan`、`plan_merge` / `merge_attempt`。
//! 不管：状态展示与回执形状（`status.rs`）、落盘（`detail/`）。
//! 联动：`versions/service` 的推送与拉取调它算重放计划，`versions::api` 重导出这些契约类型。

use super::*;

/// 目的：冲突的四种形态（回执要能点名"哪种冲突"，不是笼统一句"冲突"）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Conflict {
    /// 两边都改了同一文件，结果不同。
    BothModified,
    /// 两边都新增了同一路径，内容不同。
    BothAdded,
    /// 上游删了、本地改了。
    ModifyVsDelete,
    /// 本地删了、上游改了。
    DeleteVsModify,
    /// 本地要删一个自己没拉取过的路径——没有基线，无法确认删的是哪一版。
    DeleteWithoutBase,
}

impl Conflict {
    pub fn reason(&self) -> &'static str {
        match self {
            Conflict::BothModified => "两边都改了",
            Conflict::BothAdded => "两边都新增了",
            Conflict::ModifyVsDelete => "上游删了、本地改了",
            Conflict::DeleteVsModify => "本地删了、上游改了",
            Conflict::DeleteWithoutBase => "没拉取过，无法确认删除的是哪一版",
        }
    }
}

/// 目的：冲突要能点名是**哪个路径**的哪种冲突（回执据此让 agent 逐条处理）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictAt {
    pub path: String,
    pub kind: Conflict,
}

/// 目的：一次推送三方合并的结果：合并后的整棵树 + 主线相对它自己这一版要落的改动。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    /// 目的：合并后的整棵树（= 主线这一版 + 我这边不冲突的改动）。
    pub tree: Tree,
    /// 目的：要写进主线的变化（相对主线当前树；空 = 与主线一致，没有可推送内容）。
    pub changes: Vec<Change>,
}

/// 目的：推送的三方合并（`base` = 基线树，`mine` = 我这一版，`theirs` = 主线这一版）。
///   逐路径按 git 的规则判：有一边没动就直接取另一边，两边都动且结果不同 = 冲突。
/// 返回：Ok(合并计划)；Err = 冲突清单（整次推送拒绝，逐条点名）。
pub fn plan_merge(base: &Tree, mine: &Tree, theirs: &Tree) -> Result<MergePlan, Vec<ConflictAt>> {
    let (tree, changes, conflicts) = merge_inner(base, mine, theirs);
    if conflicts.is_empty() {
        Ok(MergePlan { tree, changes })
    } else {
        Err(conflicts)
    }
}

/// 目的：做出合并结果与冲突清单，供 rebase 冲突暂停时把工作副本铺成「我方冲突内容 + 干净合并路径」。
/// 约束：冲突路径取 `mine`，不回写提交；是否接受结果由调用方按冲突清单决定。
pub fn merge_attempt(base: &Tree, mine: &Tree, theirs: &Tree) -> (Tree, Vec<ConflictAt>) {
    let (tree, _, conflicts) = merge_inner(base, mine, theirs);
    (tree, conflicts)
}

/// 目的：三方合并的内部实现：整棵树、相对主线的改动与冲突清单一次算完。
fn merge_inner(base: &Tree, mine: &Tree, theirs: &Tree) -> (Tree, Vec<Change>, Vec<ConflictAt>) {
    let mut paths: std::collections::BTreeSet<&String> = std::collections::BTreeSet::new();
    paths.extend(base.keys());
    paths.extend(mine.keys());
    paths.extend(theirs.keys());
    let mut tree = theirs.clone();
    let mut changes: Vec<Change> = Vec::new();
    let mut conflicts: Vec<ConflictAt> = Vec::new();
    for path in paths {
        let b = base.get(path).map(String::as_str);
        let m = mine.get(path).map(String::as_str);
        let t = theirs.get(path).map(String::as_str);
        // 合并结果：有一边没动就取另一边；两边一样就一样；都动且不同 = 冲突。
        let merged = if m == t {
            m
        } else if m == b {
            t
        } else if t == b {
            m
        } else {
            conflicts.push(ConflictAt {
                path: path.clone(),
                kind: match (b, m, t) {
                    (None, Some(_), Some(_)) => Conflict::BothAdded,
                    (Some(_), None, Some(_)) => Conflict::DeleteVsModify,
                    (Some(_), Some(_), None) => Conflict::ModifyVsDelete,
                    _ => Conflict::BothModified,
                },
            });
            match m {
                Some(hash) => {
                    tree.insert(path.clone(), hash.to_string());
                }
                None => {
                    tree.remove(path);
                }
            }
            continue;
        };
        match merged {
            Some(hash) => {
                if t != Some(hash) {
                    tree.insert(path.clone(), hash.to_string());
                    changes.push(Change {
                        path: path.clone(),
                        kind: if t.is_none() {
                            ChangeKind::Add
                        } else {
                            ChangeKind::Modify
                        },
                        hash: hash.to_string(),
                    });
                }
            }
            None => {
                if t.is_some() {
                    tree.remove(path);
                    changes.push(Change {
                        path: path.clone(),
                        kind: ChangeKind::Delete,
                        hash: String::new(),
                    });
                }
            }
        }
    }
    (tree, changes, conflicts)
}
