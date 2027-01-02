//! 目的：非会话域轻量读取的路由契约：工作区 / 登记处 / 模块按版本省略未变区段，常驻服务 / MCP 连接视图每次下发；版本与错误态始终下发，字段与整份状态同形。
//! 管：HTTP 层的 since_workspace / since_registry / since_modules 语义、常驻视图每次下发与参数校验。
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
    let sd = first["residents_version"]
        .as_u64()
        .expect("residents_version");
    assert!(first["workspaces"].is_array(), "{}", text);
    assert!(first["providers"].is_array(), "{}", text);
    assert!(first["models"].is_array(), "{}", text);
    assert!(first["settings"].is_object(), "{}", text);
    assert!(first["modules"].is_array(), "{}", text);
    assert!(first["pending"].is_array(), "{}", text);
    assert!(first["rejected"].is_array(), "{}", text);
    assert!(first["services"].is_array(), "{}", text);
    assert!(first["mcp_connections"].is_array(), "{}", text);
    assert!(first.get("residents_error").is_some(), "{}", text);
    assert!(first.get("vault").is_some(), "{}", text);
    assert!(first.get("vault_version").is_some(), "{}", text);
    assert!(first.get("vault_error").is_some(), "{}", text);
    assert!(first.get("registry_error").is_some(), "{}", text);
    assert!(first.get("modules_error").is_some(), "{}", text);

    let url = format!("/api/domain-state?since_workspace={w}&since_registry={r}&since_modules={m}");
    let (code, text) = call(&ops, "GET", &url, "");
    assert_eq!(code, 200, "{}", text);
    let same: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(same["workspace_version"], json!(w));
    assert_eq!(same["registry_version"], json!(r));
    assert_eq!(same["modules_version"], json!(m));
    assert_eq!(same["residents_version"], json!(sd));
    assert!(same.get("workspaces").is_none(), "{}", text);
    for key in ["services", "mcp_connections"] {
        assert!(
            same[key].is_array(),
            "常驻服务 / 连接视图依赖运行态，定义版本相同也必须每次下发 {}：{}",
            key,
            text
        );
    }
    assert_eq!(same["services"], first["services"]);
    assert_eq!(same["mcp_connections"], first["mcp_connections"]);
    assert_eq!(same["residents_version"], json!(sd));
    assert!(
        same.get("residents_error").is_some(),
        "常驻服务错误态始终下发：{}",
        text
    );
    assert!(
        same.get("vault").is_some()
            && same.get("vault_version").is_some()
            && same.get("vault_error").is_some(),
        "vault 状态 / 版本 / 错误始终下发：{}",
        text
    );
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
    assert!(partial["services"].is_array(), "{}", text);
    assert!(partial["mcp_connections"].is_array(), "{}", text);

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
        "residents_version",
        "residents_error",
        "vault",
        "vault_version",
        "vault_error",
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
    assert_eq!(
        state["mcp_connections"], first["mcp_connections"],
        "整份与域读取的连接清单同源"
    );
    assert_eq!(state["rejected"], first["rejected"]);
}

/// 目的：/api/state 的机器响应键集合必须与 routes.rs 契约一致，避免读模型扩展后路由目录漂移。
#[test]
fn state_route_response_contract_matches_actual_keys() {
    let (_handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let (code, text) = call(&faces, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let mut actual: Vec<&str> = value
        .as_object()
        .expect("对象")
        .keys()
        .map(String::as_str)
        .collect();
    actual.sort_unstable();
    let route = routes::ROUTES
        .iter()
        .find(|r| r.id == "state")
        .expect("state 路由");
    let declared = route.response.trim_matches(|c| c == '{' || c == '}');
    let mut expected: Vec<&str> = declared
        .split(',')
        .map(|s| s.trim().trim_end_matches('?'))
        .collect();
    expected.sort_unstable();
    assert_eq!(
        actual, expected,
        "路由契约 response 与 state_json 实际键必须一致"
    );
    for key in [
        "workspace_version",
        "workspace_error",
        "registry_version",
        "registry_error",
        "modules_version",
        "modules_error",
        "residents_version",
        "residents_error",
        "vault_version",
        "vault_error",
        "admission",
    ] {
        assert!(value.get(key).is_some(), "/api/state 缺 {key}：{text}");
    }
}

/// 目的：版本冲突的 HTTP 错误信封带稳定 code（version_conflict），前端不再依赖中文文案。
#[test]
fn version_conflict_error_envelope_carries_stable_code() {
    let (_handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let body = serde_json::json!({
        "expected_version": 9999,
        "id": "p1",
        "base_url": "http://example.test",
        "api_key": "k",
    })
    .to_string();
    let (code, text) = call(&faces, "POST", "/api/commands/upsert_provider", &body);
    assert_eq!(code, 400, "{}", text);
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(value["code"], "version_conflict", "稳定冲突码：{text}");
    let err = value["error"].as_str().expect("error 文案");
    assert!(
        !err.contains("[version_conflict]"),
        "内部标记不应泄漏到文案：{text}"
    );
}

#[test]
fn state_endpoints_consume_one_domain_state_view_per_request() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    let f = std::sync::Arc::new(FakeFaces::new(None));
    let ops = faces_of_fake(std::sync::Arc::clone(&f), None, bus);
    let (code, text) = call(&ops, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    assert_eq!(
        f.residents_state_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "/api/state 只取一次常驻定义视图"
    );
    assert_eq!(
        f.vault_state_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "/api/state 只做一次 vault 状态视图（一次外部摘要校验）"
    );
    let state: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(state["vault"], json!("unlocked"));
    assert_eq!(state["services"], json!([]));
    assert_eq!(
        state["mcp_connections"].as_array().map(|a| a.len()),
        Some(1)
    );

    f.residents_state_calls
        .store(0, std::sync::atomic::Ordering::SeqCst);
    f.vault_state_calls
        .store(0, std::sync::atomic::Ordering::SeqCst);
    let (code, text) = call(&ops, "GET", "/api/domain-state", "");
    assert_eq!(code, 200, "{}", text);
    assert_eq!(
        f.residents_state_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "/api/domain-state 只取一次常驻定义视图"
    );
    assert_eq!(
        f.vault_state_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "/api/domain-state 只做一次 vault 状态视图（一次外部摘要校验）"
    );
    let domain: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(domain["vault"], json!("unlocked"));
    assert_eq!(domain["vault_version"], json!(0));
    assert_eq!(domain["vault_error"], serde_json::Value::Null);
    assert!(domain["services"].is_array(), "{}", text);
    assert!(domain["mcp_connections"].is_array(), "{}", text);
}

#[test]
fn domain_state_refreshes_resident_views_when_runtime_or_vault_changes_without_definition_version_change()
 {
    let bus = crate::units::business::turn::turn::api::event_bus();
    let f = std::sync::Arc::new(FakeFaces::new(None));
    let ops = faces_of_fake(std::sync::Arc::clone(&f), None, bus);
    let (code, text) = call(&ops, "GET", "/api/domain-state", "");
    assert_eq!(code, 200, "{}", text);
    let first: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(first["services"], json!([]));
    assert_eq!(first["mcp_connections"][0]["key_configured"], json!(true));
    let w = first["workspace_version"]
        .as_u64()
        .expect("workspace_version");
    let r = first["registry_version"]
        .as_u64()
        .expect("registry_version");
    let m = first["modules_version"].as_u64().expect("modules_version");
    let sd = first["residents_version"]
        .as_u64()
        .expect("residents_version");
    let since =
        format!("/api/domain-state?since_workspace={w}&since_registry={r}&since_modules={m}");

    // 运行态变化：服务启动，residents_version 不变，仍必须拿到新的 services。
    f.service_live
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (code, text) = call(&ops, "GET", &since, "");
    assert_eq!(code, 200, "{}", text);
    let running: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(running["residents_version"], json!(sd), "定义版本不变");
    assert_eq!(running["services"].as_array().map(|a| a.len()), Some(1));
    assert_eq!(running["services"][0]["state"], json!("运行中"));
    assert_eq!(running["mcp_connections"], first["mcp_connections"]);

    // vault 配置变化：连接 key_configured 变化，定义版本仍不变，也必须下发新连接视图。
    f.connection_key_configured
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let (code, text) = call(&ops, "GET", &since, "");
    assert_eq!(code, 200, "{}", text);
    let changed: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(changed["residents_version"], json!(sd), "定义版本仍不变");
    assert_eq!(
        changed["mcp_connections"][0]["key_configured"],
        json!(false)
    );
    assert_eq!(changed["services"], running["services"]);
    assert!(changed.get("workspaces").is_none(), "{} ", text);
    assert!(changed.get("providers").is_none(), "{}", text);
    assert!(changed.get("modules").is_none(), "{}", text);
}

/// 目的：routes.rs 契约补齐读模型字段与能力声明；实际 detail 响应与契约一致。
#[test]
fn route_contracts_cover_read_model_fields_and_detail_definition_changed() {
    let by_id = |id: &str| {
        crate::presentation::web::routes::ROUTES
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("缺路由契约：{id}"))
    };
    let state = by_id("state");
    assert!(
        state.capability.contains("ResidentOps"),
        "{}",
        state.capability
    );
    assert!(
        state.capability.contains("SecretOps"),
        "{}",
        state.capability
    );
    let module_config = by_id("module.config");
    assert!(
        module_config.response.contains("vault"),
        "module.config 契约必须含 vault：{}",
        module_config.response
    );
    assert!(module_config.capability.contains("module_secrets_view"));
    assert!(
        by_id("resident.detail")
            .response
            .contains("definition_changed")
    );
    assert!(
        by_id("mcp_connection.detail")
            .response
            .contains("definition_changed")
    );
    let bus = crate::units::business::turn::turn::api::event_bus();
    let ops = fake_ops_on(None, bus);
    let (code, text) = call(&ops, "GET", "/api/residents/demo/echo", "");
    assert_eq!(code, 200, "{}", text);
    let detail: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(
        detail["service"]["definition_changed"].is_boolean(),
        "{}",
        text
    );
    let (code, text) = call(&ops, "GET", "/api/mcp-connections/pending-one", "");
    assert_eq!(code, 200, "{}", text);
    let detail: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(
        detail["connection"]["definition_changed"].is_boolean(),
        "{}",
        text
    );
}
