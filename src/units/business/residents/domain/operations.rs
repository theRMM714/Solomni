//! 目的：常驻服务操作定义的规范化、摘要与基线差异——纯逻辑，不碰 IO。
//! 管：规范 JSON（对象键递归排序、数组保序、数字规范化）、操作摘要与候选集合摘要、重名校验、已批准基线 ↔ 当前发现的差异。
//! 不管：信任记录的文件形态（在 `trust.rs`）；调用放行与裁决（在 `service.rs`）；协议发现与刷新（在 `detail/` 与 `ports.rs`）。
//! 联动：`service.rs` 用摘要判定调用是否获准；`trust.rs` 用摘要落盘并校验信任文档；测试经 `api.rs` 观察结果。

use crate::kernel::api::hash::Sha256;
use crate::units::business::residents::api::{
    ChangeKind, Operation, OperationChange, OperationRecord,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// 目的：校验操作清单（操作名非空且互不重复）；重复名是非法候选，调用方必须 fail-closed。
pub fn validate_unique(ops: &[Operation]) -> Result<(), String> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut dup: Vec<&str> = Vec::new();
    for op in ops {
        if op.name.trim().is_empty() {
            return Err("操作名为空".to_string());
        }
        if !seen.insert(op.name.as_str()) {
            dup.push(op.name.as_str());
        }
    }
    if dup.is_empty() {
        Ok(())
    } else {
        Err(format!("操作名重复：{}", dup.join("、")))
    }
}

/// 目的：把一个 JSON 数字规范成确定的十进制写法。
/// 返回：整数值统一写成不带小数点的十进制（`1` 与 `1.0` 同为 `1`，`-0.0` 归一为 `0`）；
///   非整数用最短往返十进制（Rust `f64` 的 Display，不用指数形式）。
/// 约束：JSON 里没有 NaN / Infinity；这里只依赖 `serde_json::Number` 的数值读取，不依赖它的键序或 Display。
fn canonical_number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    if f == 0.0 {
        "0".to_string()
    } else {
        f.to_string()
    }
}

/// 目的：规范化 JSON 文本：对象键递归按字典序排序、数组保序、忽略空白与输入键序、数字按 `canonical_number`。
/// 约束：字符串用标准 JSON 转义；结果不含多余空白，是摘要的唯一输入。
pub fn canonical_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => canonical_number(n),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string()),
        Value::Array(items) => {
            let body: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", body.join(","))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let body: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string()),
                        canonical_json(&map[k])
                    )
                })
                .collect();
            format!("{{{}}}", body.join(","))
        }
    }
}

/// 目的：一个操作的完整定义（name / description / parameters）；`parameters` 缺省写成 `null`。
fn operation_value(op: &Operation) -> Value {
    serde_json::json!({
        "name": op.name,
        "description": op.description,
        "parameters": op.parameters.clone().unwrap_or(Value::Null),
    })
}

fn hash_text(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.finish_hex()
}

/// 目的：一个操作的摘要：规范化完整定义（name / description / parameters）的 SHA-256 十六进制。
pub fn operation_digest(op: &Operation) -> String {
    hash_text(&canonical_json(&operation_value(op)))
}

/// 目的：把操作连同它的摘要包成落盘 / 呈现用的记录。
pub fn record(op: &Operation) -> OperationRecord {
    OperationRecord {
        digest: operation_digest(op),
        operation: op.clone(),
    }
}

/// 目的：当前发现的操作集合摘要：按操作名排序后的完整定义数组的 SHA-256。
/// 错误：操作名重复或为空——非法候选，不能确认也不能作为“已拒绝”记录。
pub fn candidate_digest(ops: &[Operation]) -> Result<String, String> {
    validate_unique(ops)?;
    let mut sorted: Vec<&Operation> = ops.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let list = Value::Array(sorted.iter().map(|o| operation_value(o)).collect());
    Ok(hash_text(&canonical_json(&list)))
}

/// 目的：已批准基线（操作名 → 记录）与当前发现的逐操作差异，按操作名排序。
/// 返回：新增 / 删除 / 说明或参数变更 / 未变四类；每条带变更前后的完整定义与摘要。
/// 错误：当前发现含重复或空操作名（非法候选）。
pub fn diff(
    baseline: &BTreeMap<String, OperationRecord>,
    discovered: &[Operation],
) -> Result<Vec<OperationChange>, String> {
    validate_unique(discovered)?;
    let mut names: BTreeSet<&str> = baseline.keys().map(String::as_str).collect();
    for op in discovered {
        names.insert(op.name.as_str());
    }
    let mut out = Vec::new();
    for name in names {
        let before = baseline.get(name).cloned();
        let after = discovered.iter().find(|o| o.name == name);
        match (before, after) {
            (None, Some(a)) => out.push(OperationChange {
                name: name.to_string(),
                kind: ChangeKind::Added,
                description_changed: false,
                parameters_changed: false,
                before: None,
                after: Some(record(a)),
            }),
            (Some(b), None) => out.push(OperationChange {
                name: name.to_string(),
                kind: ChangeKind::Removed,
                description_changed: false,
                parameters_changed: false,
                before: Some(b),
                after: None,
            }),
            (Some(b), Some(a)) => {
                let next = record(a);
                let same = b.digest == next.digest;
                out.push(OperationChange {
                    name: name.to_string(),
                    kind: if same {
                        ChangeKind::Unchanged
                    } else {
                        ChangeKind::Changed
                    },
                    description_changed: b.operation.description != a.description,
                    parameters_changed: b.operation.parameters != a.parameters,
                    before: Some(b),
                    after: Some(next),
                });
            }
            (None, None) => {}
        }
    }
    Ok(out)
}
