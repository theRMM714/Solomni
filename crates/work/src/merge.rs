//! 目的：提交重放的三方合并纯逻辑——合并结果、改动与冲突都在这里判。
//! 管：Conflict / ConflictAt / MergePlan、plan_merge / merge_attempt。
//! 不管：状态展示、回执渲染与落盘。
//! 联动：local.rs 的推送/拉取重放调用它；冲突类型供 CLI 回执点名。

use crate::api::{Change, ChangeKind};
use std::collections::{BTreeMap, BTreeSet};

pub type Tree = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    BothModified,
    BothAdded,
    ModifyVsDelete,
    DeleteVsModify,
}

impl Conflict {
    pub fn reason(self) -> &'static str {
        match self {
            Conflict::BothModified => "两边都改了",
            Conflict::BothAdded => "两边都新增了",
            Conflict::ModifyVsDelete => "上游删了、本地改了",
            Conflict::DeleteVsModify => "本地删了、上游改了",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictAt {
    pub path: String,
    pub kind: Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    pub tree: Tree,
    pub changes: Vec<Change>,
}

/// 目的：三方合并（base = 基线，mine = 本地，theirs = 上游）；两边都改且结果不同 = 冲突。
pub fn plan_merge(base: &Tree, mine: &Tree, theirs: &Tree) -> Result<MergePlan, Vec<ConflictAt>> {
    let (tree, changes, conflicts) = merge_inner(base, mine, theirs);
    if conflicts.is_empty() {
        Ok(MergePlan { tree, changes })
    } else {
        Err(conflicts)
    }
}

/// 目的：做出合并结果与冲突清单（冲突路径取 mine），供暂停冲突时铺工作树。
pub fn merge_attempt(base: &Tree, mine: &Tree, theirs: &Tree) -> (Tree, Vec<ConflictAt>) {
    let (tree, _, conflicts) = merge_inner(base, mine, theirs);
    (tree, conflicts)
}

fn merge_inner(base: &Tree, mine: &Tree, theirs: &Tree) -> (Tree, Vec<Change>, Vec<ConflictAt>) {
    let mut paths: BTreeSet<&String> = BTreeSet::new();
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
