//! 目的：会话侧的**工作台声明**——会话只说「要一个什么样的工作台」，不说它怎么实现。
//! 管：`WorkspaceDecl`（策略 id + 外部根 + 不透明参数）。
//! 不管：布局怎么铺与共享区归属怎么算（在 `workspace` 单元）、版本库怎么提交（在 `versions` 单元）；
//!   权限档位与网络（在 `permission`）。
//! 联动：`SessionMeta.workspace` 落盘它；`work` 单元开会话时按 `policy` 从 `workbench` 的策略表取实现，
//!   策略按 `params` 解释自己的参数。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 目的：会话要的工作台：用哪套策略、主副本落在哪、策略自己的参数是什么。
/// 约束：`params` 是**不透明**的 JSON——会话不认里面的字段，写进去什么由策略自己解释。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDecl {
    /// 目的：工作台策略 id（策略表在 `workbench` 单元，实现在 `workspace` 与 `versions`）。
    /// 约束：必填——「没自选」由创建链路按策略表解析成具体 id 再落盘，落盘后不再有隐含缺省。
    pub policy: String,
    /// 目的：共享区主副本绑定的**外部**根；`None` = 产品内的 `session/<名>/work`。
    /// 约束：只写在工作根上，子会话不写；创建后不可改。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
    /// 目的：策略自己的参数（今天装共享区归属的会话覆盖）。
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

impl WorkspaceDecl {
    /// 目的：只带策略 id 的声明（外部根与参数留空）。
    pub fn of(policy: impl Into<String>) -> WorkspaceDecl {
        WorkspaceDecl {
            policy: policy.into(),
            root: None,
            params: serde_json::Value::Null,
        }
    }

    /// 目的：带外部工作区根的声明。
    /// 参数：`root` = 已解析、已校验的绝对路径；`policy` = 策略 id。
    pub fn at(root: PathBuf, policy: impl Into<String>) -> WorkspaceDecl {
        WorkspaceDecl {
            root: Some(root),
            ..WorkspaceDecl::of(policy)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：策略 id 是落盘事实——解析时缺了它就该拒绝，不再悄悄落成某个内置策略。
    #[test]
    fn a_declaration_needs_an_explicit_policy() {
        assert!(
            serde_json::from_str::<WorkspaceDecl>("{}").is_err(),
            "没有策略 id 的声明应拒绝"
        );
        let decl: WorkspaceDecl =
            serde_json::from_str(r#"{"policy":"plain"}"#).expect("带策略 id 的声明应能解析");
        assert_eq!(decl.policy, "plain");
        assert_eq!(decl.root, None);
        assert_eq!(decl.params, serde_json::Value::Null);
    }

    /// 目的：参数仍是不透明 JSON——只搬值，不认识里面的键；未知字段照旧拒绝。
    #[test]
    fn params_are_opaque_and_unknown_fields_are_rejected() {
        let decl: WorkspaceDecl =
            serde_json::from_str(r#"{"policy":"versioned","params":{"read":"all"}}"#)
                .expect("参数原样收下");
        assert_eq!(decl.params["read"], "all");
        assert!(
            serde_json::from_str::<WorkspaceDecl>(r#"{"policy":"plain","nope":1}"#).is_err(),
            "未知字段应拒绝"
        );
    }
}
