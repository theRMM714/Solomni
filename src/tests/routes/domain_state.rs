//! 目的：非会话域轻量读取的路由契约：工作区 / 登记处 / 模块各按共享快照版本省略未变区段，版本与错误态始终下发；字段与整份状态同形。
//! 管：HTTP 层的 since_workspace / since_registry / since_modules 语义与参数校验。
//! 不管：读模型内部版本推进（各域模型测试）与前端投影（冒烟）。
//! 联动：web::domain_state_json、RegistryOps::state、ModulesOps::state、SessionOps::workspace_state。

use super::*;

#[test]
fn domain_state_omits_unchanged_sections_by_domain_version() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    let ops = fake_ops_on(None, bus);
    let (code, text) = call(&ops, "GET", "/api/domain-state", "");
    assert_eq!(code, 200, "{}", text);
    let first: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let w = first["workspace_version"]
        .as_u64()
        .expect("workspace_version");
    let r = first["registry_version"]
        .as_u64()
        .expect("registry_version");
    let m = first["modules_version"].as_u64().expect("modules_version");
    assert!(first["workspaces"].is_array(), "{}", text);
    assert!(first["providers"].is_array(), "{}", text);
    assert!(first["models"].is_array(), "{}", text);
    assert!(first["settings"].is_object(), "{}", text);
    assert!(first["modules"].is_array(), "{}", text);
    assert!(first["pending"].is_array(), "{}", text);
    assert!(first["rejected"].is_array(), "{}", text);
    assert!(first.get("registry_error").is_some(), "{}", text);
    assert!(first.get("modules_error").is_some(), "{}", text);

    let url = format!("/api/domain-state?since_workspace={w}&since_registry={r}&since_modules={m}");
    let (code, text) = call(&ops, "GET", &url, "");
    assert_eq!(code, 200, "{}", text);
    let same: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(same["workspace_version"], json!(w));
    assert_eq!(same["registry_version"], json!(r));
    assert_eq!(same["modules_version"], json!(m));
    assert!(same.get("workspaces").is_none(), "{}", text);
    for key in [
        "providers",
        "models",
        "core",
        "agents",
        "agent_tools",
        "settings",
        "i18n",
    ] {
        assert!(
            same.get(key).is_none(),
            "登记处未变应省略 {}：{}",
            key,
            text
        );
    }
    for key in ["modules", "pending", "rejected"] {
        assert!(same.get(key).is_none(), "模块未变应省略 {}：{}", key, text);
    }
    assert!(
        same.get("registry_error").is_some(),
        "错误态始终下发：{}",
        text
    );
    assert!(
        same.get("modules_error").is_some(),
        "错误态始终下发：{}",
        text
    );

    // 只匹配一个域：只省略该域，其余两域照常下发。
    let url = format!("/api/domain-state?since_workspace={w}");
    let (code, text) = call(&ops, "GET", &url, "");
    assert_eq!(code, 200, "{}", text);
    let partial: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(partial.get("workspaces").is_none(), "{}", text);
    assert!(partial["providers"].is_array(), "{}", text);
    assert!(partial["modules"].is_array(), "{}", text);

    // 非法 since：400 并点名参数。
    let (code, text) = call(&ops, "GET", "/api/domain-state?since_registry=oops", "");
    assert_eq!(code, 400, "{}", text);
    assert!(text.contains("since_registry"), "{}", text);

    // 与整份 /api/state 字段同形、同版本、同错误态。
    let (code, text) = call(&ops, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    let state: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    for key in [
        "workspace_version",
        "registry_version",
        "registry_error",
        "modules_version",
        "modules_error",
    ] {
        assert_eq!(
            state[key], first[key],
            "整份与域读取的 {} 应同源：{}",
            key, text
        );
    }
    assert_eq!(state["providers"], first["providers"]);
    assert_eq!(state["modules"], first["modules"]);
    assert_eq!(state["workspaces"], first["workspaces"]);
    assert_eq!(state["services"], first["services"]);
    assert_eq!(state["rejected"], first["rejected"]);
}
