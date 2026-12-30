//! 目的：常驻服务操作信任文档（`services-trust.yaml`）的文件适配器契约用例。
//! 管：YAML 往返（完整定义 + 摘要 + 已拒绝候选）、空文件、损坏 / 摘要不一致如实报错。
//! 不管：信任判定与调用门（由 T1 `src/tests/residents.rs` 经入站面覆盖）；文件机制本身（在 home）。
//! 联动：适配器见 src/units/business/residents/detail/yaml_service_trust.rs；领域模型见 domain/trust.rs。

use crate::units::business::residents::api::Operation;
use crate::units::business::residents::detail::YamlServiceTrust;
use crate::units::business::residents::domain::operations::operation_digest;
use crate::units::business::residents::domain::trust::ServiceTrust;
use crate::units::business::residents::ports::ServiceTrustStore;

fn echo_op() -> Operation {
    Operation {
        name: "echo".to_string(),
        description: "回显参数".to_string(),
        parameters: Some(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": "integer", "minimum": 1 } },
            "required": ["x"]
        })),
    }
}

/// 目的：一份可重复使用的隔离 store（真实 home 文件机制 + 隔离根）。
fn store(name: &str) -> (YamlServiceTrust, std::path::PathBuf) {
    let root = crate::tests::scratch(name);
    let home = crate::entry::assembly::home_docs(&root);
    (YamlServiceTrust::new(home), root)
}

#[test]
fn trust_document_round_trips_full_definitions_digests_and_rejections() {
    let (store, root) = store("residents-trust-roundtrip");
    let empty = store.load().expect("文件不存在 = 空记录");
    assert!(empty.approval("m", "svc").is_none());
    let op = echo_op();
    let digest = operation_digest(&op);
    let mut trust = ServiceTrust::default();
    trust
        .approve("m", "svc", std::slice::from_ref(&op))
        .expect("批准");
    trust.reject("m", "svc", "candidate-digest");
    store.save(&trust).expect("落盘");
    let path = root.join("data").join(".home").join("services-trust.yaml");
    let text = std::fs::read_to_string(&path).expect("信任文档落盘");
    assert!(text.contains("services:"), "{}", text);
    assert!(text.contains("digest:"), "存了摘要：{}", text);
    assert!(
        text.contains("description: 回显参数"),
        "存了完整定义：{}",
        text
    );
    assert!(
        text.contains("candidate-digest"),
        "存了已拒绝候选摘要：{}",
        text
    );
    let loaded = store.load().expect("读回");
    let approval = loaded.approval("m", "svc").expect("有记录");
    assert_eq!(approval.operations().len(), 1);
    let rec = approval.operations().get("echo").expect("echo 记录");
    assert_eq!(rec.digest, digest);
    assert_eq!(rec.operation, op, "完整定义原样往返");
    assert!(approval.rejected().contains("candidate-digest"));
}

#[test]
fn corrupt_trust_document_fails_closed_with_reason() {
    let (store, root) = store("residents-trust-corrupt");
    let dir = root.join("data").join(".home");
    std::fs::create_dir_all(&dir).expect("建登记处目录");
    let path = dir.join("services-trust.yaml");
    // 非法 YAML。
    std::fs::write(&path, "services: [oops").expect("写损坏文档");
    let err = store.load().expect_err("非法 YAML 要报错");
    assert!(err.contains("services-trust.yaml 非法"), "{}", err);
    // 摘要与定义不一致。
    let op = echo_op();
    let good = operation_digest(&op);
    std::fs::write(
        &path,
        format!(
            "services:\n  m:\n    svc:\n      operations:\n        echo:\n          digest: {}\n          operation:\n            name: echo\n            description: 回显参数\n            parameters: null\n      rejected: []\n",
            "0".repeat(good.len())
        ),
    )
    .expect("写摘要不符文档");
    let err = store.load().expect_err("摘要不符要报错");
    assert!(err.contains("摘要与定义不一致"), "{}", err);
    // 操作名与定义里的名字不一致。
    std::fs::write(
        &path,
        format!(
            "services:\n  m:\n    svc:\n      operations:\n        other:\n          digest: {}\n          operation:\n            name: echo\n            description: 回显参数\n            parameters: null\n",
            good
        ),
    )
    .expect("写名字不符文档");
    let err = store.load().expect_err("名字不符要报错");
    assert!(err.contains("与定义里的名字"), "{}", err);
}
