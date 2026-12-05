//! 目的：会话侧的**工作区归属**——会话只说自己在哪个工作区里干活，工作区自己是什么由工作区的记录说了算。
//! 管：`WorkspaceDecl`（工作区 id + 不透明参数）。
//! 不管：工作区是哪个策略、共享区落在哪（在 `workspace.yaml`）、版本库怎么提交（在 `versions` 单元）；
//!   权限档位与网络（在 `permission`）。
//! 联动：`SessionMeta.workspace` 落盘它；`work` 单元开会话时按 id 取工作区记录，与围栏档对账后铺这棵会话树；
//!   工作区的策略按 `params` 解释自己的参数。

use serde::{Deserialize, Serialize};

/// 目的：会话属于哪个工作区，以及工作区策略自己的参数。
/// 约束：`params` 是**不透明**的 JSON——会话不认里面的字段，写进去什么由工作区策略自己解释；
///   策略与共享区根是工作区的事实，会话不重复落盘（避免两份会漂移的真相）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDecl {
    /// 目的：工作区 id（`data/workspaces/<id>/` 的目录名）。
    /// 约束：必填——「没自选」由创建链路按会话名解析成一个工作区再落盘，落盘后不再有隐含缺省。
    pub id: String,
    /// 目的：工作区策略自己的参数（今天装共享区归属的会话覆盖）。
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

impl WorkspaceDecl {
    /// 目的：只带工作区 id 的声明（参数留空）。
    pub fn of(id: impl Into<String>) -> WorkspaceDecl {
        WorkspaceDecl {
            id: id.into(),
            params: serde_json::Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：工作区 id 是落盘事实——解析时缺了它就该拒绝，不再悄悄落成某个隐含工作区。
    #[test]
    fn a_declaration_needs_an_explicit_workspace() {
        assert!(
            serde_json::from_str::<WorkspaceDecl>("{}").is_err(),
            "没有工作区 id 的声明应拒绝"
        );
        let decl: WorkspaceDecl =
            serde_json::from_str(r#"{"id":"plain"}"#).expect("带工作区 id 的声明应能解析");
        assert_eq!(decl.id, "plain");
        assert_eq!(decl.params, serde_json::Value::Null);
    }

    /// 目的：参数仍是不透明 JSON——只搬值，不认识里面的键；未知字段照旧拒绝。
    #[test]
    fn params_are_opaque_and_unknown_fields_are_rejected() {
        let decl: WorkspaceDecl =
            serde_json::from_str(r#"{"id":"versioned","params":{"read":"all"}}"#)
                .expect("参数原样收下");
        assert_eq!(decl.params["read"], "all");
        assert!(
            serde_json::from_str::<WorkspaceDecl>(r#"{"id":"plain","nope":1}"#).is_err(),
            "未知字段应拒绝"
        );
    }
}
