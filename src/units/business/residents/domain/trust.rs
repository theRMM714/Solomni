//! 目的：常驻服务操作定义的信任记录——用户确认的基线、已拒绝候选摘要，以及差异裁决卡与调用判定。
//! 管：`ServiceTrust` / `ServiceApproval` 的数据模型与 YAML 编解码、批准 / 保留旧清单 / 撤销模块记录；
//!   调用期判定（当前发现 ↔ 基线）与 Ask 差异卡文案、选项 id。
//! 不管：落盘文件机制（在 `home` 与 `detail/yaml_service_trust.rs`）；运行态刷新与提问（在 `service.rs`）。
//! 联动：`service.rs` 持久化并消费它；`api.rs` 的 DTO 是它的对外观察面；契约见 docs/residents/README.md。

use super::operations::{candidate_digest, diff, operation_digest, record, validate_unique};
use crate::kernel::api::types::Ask;
use crate::units::business::residents::api::{
    ApprovalState, ChangeKind, Operation, OperationChange, OperationRecord,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 目的：一个服务操作定义的裁决选项 id——确认当前发现为新基线。
pub const OPT_ACCEPT: &str = "accept";
/// 目的：一个服务操作定义的裁决选项 id——保留旧清单（受影响操作继续拒绝）。
pub const OPT_KEEP_OLD: &str = "keep_old";
/// 目的：服务操作定义裁决卡的机制类型（`Ask.kind` / 会话裁决队的 gate）。
pub const CARD_KIND: &str = "service_tools";

/// 目的：全部常驻服务与核心级 MCP 连接的信任记录（模块服务键 = 模块 id → 服务名；连接键 = 连接 id）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServiceTrust {
    #[serde(default)]
    services: BTreeMap<String, BTreeMap<String, ServiceApproval>>,
    #[serde(default)]
    connections: BTreeMap<String, ServiceApproval>,
}

/// 目的：一个服务的信任记录：已批准基线（操作名 → 完整定义 + 摘要）与已拒绝的候选摘要。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServiceApproval {
    /// 目的：用户是否已经显式确认过一份基线（包括确认一份空清单）；只有拒绝记录时仍为 false。
    #[serde(default)]
    confirmed: bool,
    #[serde(default)]
    operations: BTreeMap<String, OperationRecord>,
    #[serde(default)]
    rejected: BTreeSet<String>,
}

impl ServiceTrust {
    /// 目的：取一个服务当前的信任记录（没确认过 / 没拒绝过 = `None`）。
    pub fn approval(&self, module: &str, service: &str) -> Option<&ServiceApproval> {
        self.services.get(module).and_then(|m| m.get(service))
    }

    /// 目的：把当前发现的操作清单写成一个服务的新基线；已有基线被替换，已拒绝候选摘要保留。
    /// 错误：总清单为空名或重名（非法候选，不能成为基线）。
    pub fn approve(
        &mut self,
        module: &str,
        service: &str,
        ops: &[Operation],
    ) -> Result<(), String> {
        validate_unique(ops)?;
        let entry = self
            .services
            .entry(module.to_string())
            .or_default()
            .entry(service.to_string())
            .or_default();
        entry.confirmed = true;
        entry.operations = ops.iter().map(|op| (op.name.clone(), record(op))).collect();
        Ok(())
    }

    /// 目的：记下一个被用户明确保留旧清单的候选摘要（同一候选之后不再重复弹卡）。
    pub fn reject(&mut self, module: &str, service: &str, digest: &str) {
        self.services
            .entry(module.to_string())
            .or_default()
            .entry(service.to_string())
            .or_default()
            .rejected
            .insert(digest.to_string());
    }

    /// 目的：撤销一个模块的全部服务信任记录（模块信任被撤销时调用）。
    pub fn forget_module(&mut self, module: &str) {
        self.services.remove(module);
    }

    /// 目的：取一条核心级 MCP 连接当前的信任记录（没确认过 / 没拒绝过 = `None`）。
    pub fn connection_approval(&self, connection: &str) -> Option<&ServiceApproval> {
        self.connections.get(connection)
    }

    /// 目的：把连接当前发现的操作清单写成新基线；已有基线被替换，已拒绝候选摘要保留。
    #[allow(dead_code)]
    pub fn approve_connection(
        &mut self,
        connection: &str,
        ops: &[Operation],
    ) -> Result<(), String> {
        validate_unique(ops)?;
        let entry = self.connections.entry(connection.to_string()).or_default();
        entry.confirmed = true;
        entry.operations = ops.iter().map(|op| (op.name.clone(), record(op))).collect();
        Ok(())
    }

    /// 目的：记下一条连接被用户明确保留旧清单的候选摘要（同一候选之后不再重复弹卡）。
    #[allow(dead_code)]
    pub fn reject_connection(&mut self, connection: &str, digest: &str) {
        self.connections
            .entry(connection.to_string())
            .or_default()
            .rejected
            .insert(digest.to_string());
    }

    /// 目的：清掉一条连接的全部信任记录（删除连接时调用；幂等）。
    pub fn forget_connection(&mut self, connection: &str) {
        self.connections.remove(connection);
    }
}

impl ServiceApproval {
    /// 目的：用户是否已经显式确认过操作基线（没有基线的“仅拒绝记录”不算）。
    pub fn has_baseline(&self) -> bool {
        self.confirmed
    }

    /// 目的：已批准基线（操作名 → 完整定义 + 摘要）；空表 = 用户明确保留的旧清单为空。
    pub fn operations(&self) -> &BTreeMap<String, OperationRecord> {
        &self.operations
    }

    /// 目的：已拒绝的候选摘要集合。
    pub fn rejected(&self) -> &BTreeSet<String> {
        &self.rejected
    }

    /// 目的：当前发现是否与已批准基线完全一致（操作名、说明、参数与摘要都相同）。
    pub fn matches(&self, ops: &[Operation]) -> Result<bool, String> {
        validate_unique(ops)?;
        if self.operations.len() != ops.len() {
            return Ok(false);
        }
        Ok(ops.iter().all(|op| {
            self.operations
                .get(&op.name)
                .is_some_and(|rec| rec.digest == operation_digest(op))
        }))
    }
}

/// 目的：从 `services-trust.yaml` 的文本解出信任记录，并校验每条摘要与定义一致。
/// 错误：YAML 非法、操作名与定义不一致、摘要与定义不一致——损坏的文档 fail-closed 并如实报错。
pub fn decode(text: &str) -> Result<ServiceTrust, String> {
    let trust: ServiceTrust =
        yaml_serde::from_str(text).map_err(|e| format!("services-trust.yaml 非法：{}", e))?;
    for (module, services) in &trust.services {
        for (service, approval) in services {
            for (name, rec) in &approval.operations {
                if rec.operation.name != *name {
                    return Err(format!(
                        "services-trust.yaml 非法：{} / {} 的操作 {} 与定义里的名字 {} 不一致",
                        module, service, name, rec.operation.name
                    ));
                }
                let digest = operation_digest(&rec.operation);
                if digest != rec.digest {
                    return Err(format!(
                        "services-trust.yaml 非法：{} / {} 的操作 {} 的摘要与定义不一致（文档可能被改坏）",
                        module, service, name
                    ));
                }
            }
        }
    }
    for (connection, approval) in &trust.connections {
        for (name, rec) in &approval.operations {
            if rec.operation.name != *name {
                return Err(format!(
                    "services-trust.yaml 非法：连接 {} 的操作 {} 与定义里的名字 {} 不一致",
                    connection, name, rec.operation.name
                ));
            }
            let digest = operation_digest(&rec.operation);
            if digest != rec.digest {
                return Err(format!(
                    "services-trust.yaml 非法：连接 {} 的操作 {} 的摘要与定义不一致（文档可能被改坏）",
                    connection, name
                ));
            }
        }
    }
    Ok(trust)
}

/// 目的：把信任记录编码成 `services-trust.yaml` 的文本。
pub fn encode(state: &ServiceTrust) -> Result<String, String> {
    yaml_serde::to_string(state).map_err(|e| e.to_string())
}

/// 目的：一个服务此刻的批准状态（未运行 = 有基线即已确认；运行中按当前发现比对）。
/// 错误：当前发现含重复或空操作名。
pub fn approval_state(
    approval: Option<&ServiceApproval>,
    discovered: Option<&[Operation]>,
) -> Result<ApprovalState, String> {
    let Some(approval) = approval else {
        return Ok(ApprovalState::Unconfirmed);
    };
    let Some(discovered) = discovered else {
        return Ok(if approval.has_baseline() {
            ApprovalState::Confirmed
        } else {
            ApprovalState::Unconfirmed
        });
    };
    validate_unique(discovered)?;
    if !approval.has_baseline() {
        let digest = candidate_digest(discovered)?;
        return Ok(if approval.rejected().contains(&digest) {
            ApprovalState::KeptOld
        } else {
            ApprovalState::Unconfirmed
        });
    }
    if approval.matches(discovered)? {
        return Ok(ApprovalState::Confirmed);
    }
    let digest = candidate_digest(discovered)?;
    if approval.rejected().contains(&digest) {
        Ok(ApprovalState::KeptOld)
    } else {
        Ok(ApprovalState::Pending)
    }
}

/// 目的：一次调用对某个操作名的判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpVerdict {
    /// 操作在当前发现中且摘要与已批准基线一致，可以调用。
    Allowed,
    /// 拒绝调用；`affected` 为真表示该操作受当前未批准候选影响（可触发裁决）。
    Denied { affected: bool },
}

/// 目的：按已批准基线与当前发现判定一个操作能否调用。
/// 约束：没有基线时一切操作都待确认；有基线时只有「当前存在且摘要相等」放行；
///   新增、删除、说明或参数变更都拒绝；未受候选影响的操作不受其它操作变化影响。
/// 错误：当前发现含重复或空操作名（非法候选）。
pub fn judge(
    approval: Option<&ServiceApproval>,
    discovered: &[Operation],
    op: &str,
) -> Result<OpVerdict, String> {
    validate_unique(discovered)?;
    let current = discovered.iter().find(|o| o.name == op);
    let Some(approval) = approval else {
        return Ok(OpVerdict::Denied {
            affected: current.is_some(),
        });
    };
    if !approval.has_baseline() {
        return Ok(OpVerdict::Denied {
            affected: current.is_some(),
        });
    }
    let approved = approval.operations().get(op);
    match (approved, current) {
        (Some(rec), Some(cur)) => {
            if rec.digest == operation_digest(cur) {
                Ok(OpVerdict::Allowed)
            } else {
                Ok(OpVerdict::Denied { affected: true })
            }
        }
        (Some(_), None) => Ok(OpVerdict::Denied { affected: true }),
        (None, Some(_)) => Ok(OpVerdict::Denied { affected: true }),
        (None, None) => Ok(OpVerdict::Denied { affected: false }),
    }
}

fn describe_definition(op: &Operation) -> String {
    let desc = if op.description.trim().is_empty() {
        "（空）"
    } else {
        op.description.as_str()
    };
    let params = match &op.parameters {
        Some(v) => serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string()),
        None => "（未声明）".to_string(),
    };
    format!("说明：{}\n  参数：{}", desc, params)
}

fn describe_changes(changes: &[OperationChange]) -> String {
    let mut out: Vec<String> = Vec::new();
    for change in changes {
        match change.kind {
            ChangeKind::Added => {
                if let Some(after) = &change.after {
                    out.push(format!(
                        "[新增] {}\n  {}",
                        change.name,
                        describe_definition(&after.operation)
                    ));
                }
            }
            ChangeKind::Removed => {
                if let Some(before) = &change.before {
                    out.push(format!(
                        "[删除] {}\n  {}",
                        change.name,
                        describe_definition(&before.operation)
                    ));
                }
            }
            ChangeKind::Changed => {
                let mut why: Vec<&str> = Vec::new();
                if change.description_changed {
                    why.push("说明变了");
                }
                if change.parameters_changed {
                    why.push("参数变了");
                }
                let joined = why.join("、");
                let label = if why.is_empty() {
                    "定义变了".to_string()
                } else {
                    joined
                };
                let mut lines = vec![format!("[变更] {}（{}）", change.name, label)];
                if let Some(before) = &change.before {
                    if change.description_changed {
                        lines.push(format!("  旧说明：{}", before.operation.description));
                    }
                    if change.parameters_changed {
                        lines.push(format!(
                            "  旧参数：{}",
                            before
                                .operation
                                .parameters
                                .as_ref()
                                .map(|v| serde_json::to_string(v).unwrap_or_default())
                                .unwrap_or_else(|| "（未声明）".to_string())
                        ));
                    }
                }
                if let Some(after) = &change.after {
                    if change.description_changed {
                        lines.push(format!("  新说明：{}", after.operation.description));
                    }
                    if change.parameters_changed {
                        lines.push(format!(
                            "  新参数：{}",
                            after
                                .operation
                                .parameters
                                .as_ref()
                                .map(|v| serde_json::to_string(v).unwrap_or_default())
                                .unwrap_or_else(|| "（未声明）".to_string())
                        ));
                    }
                }
                out.push(lines.join("\n"));
            }
            ChangeKind::Unchanged => {}
        }
    }
    let unchanged: Vec<&str> = changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Unchanged)
        .map(|c| c.name.as_str())
        .collect();
    if !unchanged.is_empty() {
        out.push(format!("[未变] {}", unchanged.join("、")));
    }
    out.join("\n")
}

/// 目的：把「常驻服务操作定义与基线不一致」变成一张用户裁决卡（选项 id = accept / keep_old）。
/// 参数：`approval` = 已批准基线（`None` = 首次确认）；`discovered` = 当前发现；`candidate` = 当前候选摘要（写进 payload）。
/// 返回：带完整差异（新增 / 删除 / 变更的完整定义与参数）的 Ask；用户界面读它，模型读不到未批准定义。
/// 错误：当前发现含重复或空操作名。
pub fn service_ask(
    module: &str,
    service: &str,
    approval: Option<&ServiceApproval>,
    discovered: &[Operation],
    candidate: &str,
) -> Result<Ask, String> {
    let empty = BTreeMap::new();
    let baseline = match approval {
        Some(a) => a.operations(),
        None => &empty,
    };
    let changes = diff(baseline, discovered)?;
    let count = |kind: ChangeKind| changes.iter().filter(|c| c.kind == kind).count();
    let (added, removed, changed, unchanged) = (
        count(ChangeKind::Added),
        count(ChangeKind::Removed),
        count(ChangeKind::Changed),
        count(ChangeKind::Unchanged),
    );
    let header = if approval.is_none() {
        format!(
            "常驻服务 {}/{} 还没有确认过操作定义（首次确认）：当前发现 {} 项。",
            module,
            service,
            discovered.len()
        )
    } else {
        format!(
            "常驻服务 {}/{} 的操作定义与已批准基线不一致：新增 {}、删除 {}、变更 {}、未变 {}。",
            module, service, added, removed, changed, unchanged
        )
    };
    let detail = if changes.is_empty() {
        format!("{}当前没有发现任何操作。", header)
    } else {
        format!("{}\n{}", header, describe_changes(&changes))
    };
    Ok(Ask {
        role: "tools".to_string(),
        name: format!("resident/{}/{}", module, service),
        title: if approval.is_none() {
            format!("常驻服务 {}/{} 的操作定义待确认", module, service)
        } else {
            format!("常驻服务 {}/{} 的操作定义变了，怎么办？", module, service)
        },
        body: "服务的操作定义会进入模型提示词，变化不能悄悄生效。已建立的会话保留创建时的操作说明快照（本会话里已有同名工具在批准后即可调用，不要求重建；新说明在新会话或重建后生效）。「确认新定义」把当前发现写入基线；「保留旧清单」继续拒绝受影响的操作，并记住这个候选不再重复询问。".to_string(),
        detail,
        options: vec![
            (OPT_ACCEPT.to_string(), "确认新定义".to_string()),
            (OPT_KEEP_OLD.to_string(), "保留旧清单".to_string()),
        ],
        kind: CARD_KIND.to_string(),
        payload: serde_json::json!({
            "module": module,
            "service": service,
            "candidate": candidate,
        }),
        notes: Vec::new(),
    })
}

/// 目的：把「核心级 MCP 连接操作定义与基线不一致」变成用户裁决卡（选项 id 与常驻服务相同：accept / keep_old）。
/// 参数：`connection` = 连接 id；其余同 `service_ask`。
pub fn connection_ask(
    connection: &str,
    approval: Option<&ServiceApproval>,
    discovered: &[Operation],
    candidate: &str,
) -> Result<Ask, String> {
    let empty = BTreeMap::new();
    let baseline = match approval {
        Some(a) => a.operations(),
        None => &empty,
    };
    let changes = diff(baseline, discovered)?;
    let count = |kind: ChangeKind| changes.iter().filter(|c| c.kind == kind).count();
    let (added, removed, changed, unchanged) = (
        count(ChangeKind::Added),
        count(ChangeKind::Removed),
        count(ChangeKind::Changed),
        count(ChangeKind::Unchanged),
    );
    let header = if approval.is_none() {
        format!(
            "MCP 连接 {} 还没有确认过工具定义（首次确认）：当前发现 {} 项。",
            connection,
            discovered.len()
        )
    } else {
        format!(
            "MCP 连接 {} 的工具定义与已批准基线不一致：新增 {}、删除 {}、变更 {}、未变 {}。",
            connection, added, removed, changed, unchanged
        )
    };
    let detail = if changes.is_empty() {
        format!("{}当前没有发现任何工具。", header)
    } else {
        format!("{}\n{}", header, describe_changes(&changes))
    };
    Ok(Ask {
        role: "tools".to_string(),
        name: format!("mcp-connection/{connection}"),
        title: if approval.is_none() {
            format!("MCP 连接 {} 的工具定义待确认", connection)
        } else {
            format!("MCP 连接 {} 的工具定义变了，怎么办？", connection)
        },
        body: "MCP 连接的工具定义会进入模型提示词，变化不能悄悄生效。已建立的会话保留创建时的工具说明快照（本会话里已有同名工具在批准后即可调用，不要求重建；新说明在新会话或重建后生效）。「确认新定义」把当前发现写入基线；「保留旧清单」继续拒绝受影响的工具，并记住这个候选不再重复询问。".to_string(),
        detail,
        options: vec![
            (OPT_ACCEPT.to_string(), "确认新定义".to_string()),
            (OPT_KEEP_OLD.to_string(), "保留旧清单".to_string()),
        ],
        kind: CARD_KIND.to_string(),
        payload: serde_json::json!({
            "connection": connection,
            "candidate": candidate,
        }),
        notes: Vec::new(),
    })
}
