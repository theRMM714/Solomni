//! 目的：工具声明面的值类型——线上名回译表、一次请求的工具表，与成员这次请求的声明面。
//! 管：`WireTools` / `Decls` / `ToolDecls` 三个纯值类型。
//! 不管：声明怎么发给供应商（`round.rs` 的 `assemble`）。
//! 联动：`round` 与 `tools` 各取同一份，避免两边互相引用。

use crate::units::business::agentloop::api::ToolFace;
use std::collections::BTreeMap;
/// 目的：线上名 → (模块 id, 工具名)：原生协议里没有 module 字段，跨模块同名工具靠它消歧。
pub type WireTools = BTreeMap<String, (Option<String>, String)>;

/// 目的：一次请求要声明的工具表（给供应商的那一份）。
pub type Decls = Vec<crate::units::business::llm::api::ToolDecl>;

/// 目的：本成员这次请求的**工具声明面**（原生通道用）：发给供应商的声明 + 线上名回译表 + 可并发的线上名。
#[derive(Default)]
pub struct ToolDecls {
    pub list: Decls,
    /// 目的：线上名 → (模块 id, 工具名)：原生协议里没有 module 字段，跨模块同名工具靠它消歧。
    pub wire: WireTools,
}

/// 目的：本成员这次请求要声明的工具（原生通道用）：内置工具 + 模块工具。
///   原生协议里**没有 module 字段**，所以跨模块同名工具靠线上名消歧（{模块}_{工具}，撞名再加序号）；
///   返回的映射把线上名翻回（模块, 工具）。模块没声明参数的照旧声明（参数结构交回给工具自己解释）。
pub(crate) fn tool_decls(face: &ToolFace) -> ToolDecls {
    let mut decls = ToolDecls::default();
    let mut taken: Vec<String> = Vec::new();
    // **声明按声明面**：整场会话恒定的一份，换席不改一个字节——声明处在请求体最前面，动一下就作废整段
    // 历史的前缀。「这一席调不动」由授权层拒并在回执里说明（`domain::policy::verdict_of`）。
    for (name, schema) in &face.builtin_tools {
        if !face.declared.iter().any(|t| t == name) {
            continue;
        }
        // patch 是自由格式：它的声明单独写（参数是 body 字符串，不是 JSON 信封的 args）
        if crate::units::pure::tool_names::api::is_freeform(name) {
            continue;
        }
        decls
            .list
            .push(crate::units::business::tools::api::llm_tool_decl(
                schema, name,
            ));
        taken.push(name.clone());
        decls.wire.insert(name.clone(), (None, name.clone()));
    }
    if face
        .declared
        .iter()
        .any(|t| t == crate::units::pure::tool_names::api::PATCH)
    {
        let patch = crate::units::business::tools::api::patch_decl();
        taken.push(patch.name.clone());
        decls.wire.insert(
            patch.name.clone(),
            (None, crate::units::pure::tool_names::api::PATCH.to_string()),
        );
        decls.list.push(patch);
    }
    // 模块工具按**开放配置与已装模块**进入面：面里没有 `<模块>.<工具>` 就不声明它们。
    for (id, mt) in &face.modules {
        for tool in mt.commands.keys() {
            if !face
                .declared
                .iter()
                .any(|t| t == &format!("{}.{}", id, tool))
            {
                continue;
            }
            let mut wire_name = format!("{}_{}", id, tool);
            let mut n = 2;
            while taken.contains(&wire_name) {
                wire_name = format!("{}_{}_{}", id, tool, n);
                n += 1;
            }
            taken.push(wire_name.clone());
            decls
                .wire
                .insert(wire_name.clone(), (Some(id.clone()), tool.clone()));
            // canonical id 也认：native 的线上名只是传输编码；模型偶尔写点号也能落回同一工具。
            decls
                .wire
                .insert(format!("{}.{}", id, tool), (Some(id.clone()), tool.clone()));
            let decl = match mt.books.get(tool) {
                Some(schema) => {
                    crate::units::business::tools::api::llm_tool_decl(schema, &wire_name)
                }
                // 没声明参数：如实说明参数由工具自己解释（不编 schema）
                None => crate::units::business::llm::api::ToolDecl {
                    name: wire_name.clone(),
                    description: format!("模块 {} 的外部工具 {}（参数由工具自己解释）", id, tool),
                    parameters: serde_json::json!({ "type": "object", "additionalProperties": true }),
                },
            };
            decls.list.push(decl);
        }
        // 已启动常驻服务的操作：与外部工具同一条声明路径（线上名里的点换成下划线，供应商函数名不收点）。
        for tool in mt.services.keys() {
            if !face
                .declared
                .iter()
                .any(|t| t == &format!("{}.{}", id, tool))
            {
                continue;
            }
            let flat = tool.replace('.', "_");
            let mut wire_name = format!("{}_{}", id, flat);
            let mut n = 2;
            while taken.contains(&wire_name) {
                wire_name = format!("{}_{}_{}", id, flat, n);
                n += 1;
            }
            taken.push(wire_name.clone());
            decls
                .wire
                .insert(wire_name.clone(), (Some(id.clone()), tool.clone()));
            decls
                .wire
                .insert(format!("{}.{}", id, tool), (Some(id.clone()), tool.clone()));
            let op = &mt.services[tool];
            decls.list.push(crate::units::business::llm::api::ToolDecl {
                name: wire_name.clone(),
                description: if op.description.is_empty() {
                    format!("模块 {} 的常驻服务 {} 操作 {}", id, op.service, op.op)
                } else {
                    op.description.clone()
                },
                // 参数契约原样声明（服务给的 JSON Schema）：没有就退回"任意对象"，不编造。
                parameters: op.parameters.clone().unwrap_or_else(
                    || serde_json::json!({ "type": "object", "additionalProperties": true }),
                ),
            });
        }
    }
    decls
}
