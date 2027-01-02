//! 目的：模块配置的行为用例——声明校验之外，落盘、合并、分流与拒收只经模块入站面。
//! 管：缺省值 / 覆盖 / 只存差异、未知字段与秘密字段的拒收、重置、文件版本与手工编辑。
//! 不管：声明形状（在 domain::config 的单测里）；Web / CLI 呈现（在 routes / commands）。
//! 联动：catalog::modules 的 config 存储；端口替身见 rules/testing/doubles.md。

use super::prelude::*;
use crate::tests::scratch;
use crate::units::business::catalog::modules::api::{
    ConfigDecl, ConfigField, ConfigGroup, ConfigType,
};
use serde_json::{Value, json};

fn wait_until<F: FnMut() -> bool>(mut cond: F) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    loop {
        if cond() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn field(key: &str, ty: ConfigType) -> ConfigField {
    ConfigField {
        key: key.to_string(),
        label: key.to_string(),
        desc: String::new(),
        ty,
        required: false,
        default: None,
        secret: false,
        env: String::new(),
        min: None,
        max: None,
        max_items: None,
        validate: None,
        values: None,
        multiple: false,
        items: None,
        show_if: None,
    }
}

fn demo_config() -> ConfigDecl {
    let mut provider = field("provider", ConfigType::Enum);
    provider.values = Some(vec!["deepseek".to_string(), "brave".to_string()]);
    provider.default = Some(json!("deepseek"));
    let mut retries = field("retries", ConfigType::Integer);
    retries.min = Some(0.0);
    retries.max = Some(5.0);
    retries.default = Some(json!(3));
    let mut base = field("base_url", ConfigType::String);
    base.validate = Some("url".to_string());
    base.default = Some(json!("https://api.deepseek.com"));
    let mut endpoint = field("endpoint", ConfigType::String);
    endpoint.validate = Some("url".to_string());
    let mut token = field("token", ConfigType::String);
    token.secret = true;
    token.env = "DEMO_TOKEN".to_string();
    let mut keys = field("keys", ConfigType::List);
    keys.secret = true;
    keys.env = "DEMO_KEYS".to_string();
    keys.items = Some(ConfigType::String);
    keys.max_items = Some(2);
    ConfigDecl {
        version: 1,
        groups: vec![ConfigGroup {
            key: "general".to_string(),
            label: "常规".to_string(),
            desc: String::new(),
            fields: vec![provider, retries, base, endpoint, token, keys],
        }],
    }
}

/// 装一个私有区在临时目录、带 demo 配置的模块。
fn demo(
    tag: &str,
) -> (
    Arc<dyn crate::units::business::catalog::modules::api::Modules + Send + Sync>,
    PathBuf,
) {
    let dir = scratch(&format!("module-config-{}", tag));
    std::fs::create_dir_all(&dir).expect("建私有区");
    let mut m = module_of("demo");
    m.private = Some(dir.clone());
    m.manifest.config = Some(demo_config());
    (test_modules(Arc::new(VecSource(vec![m]))), dir)
}

#[test]
fn defaults_and_overrides_merge_and_only_differences_are_stored() {
    let (mods, dir) = demo("defaults");
    let values = mods.config_values("demo").expect("缺省值");
    assert_eq!(values.get("provider"), Some(&json!("deepseek")));
    assert_eq!(values.get("retries"), Some(&json!(3)));
    assert!(!values.contains_key("token"), "秘密字段不进有效值");

    let mut patch = BTreeMap::new();
    patch.insert("provider".to_string(), json!("brave"));
    patch.insert("retries".to_string(), json!(5));
    mods.save_config(mods.version(), "demo", &patch)
        .expect("保存");

    let text = std::fs::read_to_string(dir.join("config.json")).expect("落盘");
    let file: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(file["version"], json!(1));
    assert_eq!(file["values"]["provider"], json!("brave"));
    assert_eq!(file["values"]["retries"], json!(5));
    assert!(
        file["values"].get("base_url").is_none(),
        "等于缺省值的项不落盘：{}",
        text
    );
    let merged = mods.config_values("demo").expect("合并");
    assert_eq!(merged.get("provider"), Some(&json!("brave")));
    assert_eq!(merged.get("retries"), Some(&json!(5)));
    assert_eq!(
        merged.get("base_url"),
        Some(&json!("https://api.deepseek.com"))
    );
}

#[test]
fn rejects_unknown_secret_and_invalid_values() {
    let (mods, _dir) = demo("rejects");
    let mut unknown = BTreeMap::new();
    unknown.insert("nope".to_string(), json!("x"));
    assert!(
        mods.save_config(mods.version(), "demo", &unknown)
            .unwrap_err()
            .contains("没有声明字段")
    );

    let mut secret = BTreeMap::new();
    secret.insert("token".to_string(), json!("s3cret"));
    assert!(
        mods.save_config(mods.version(), "demo", &secret)
            .unwrap_err()
            .contains("秘密字段")
    );

    let mut bad_enum = BTreeMap::new();
    bad_enum.insert("provider".to_string(), json!("google"));
    assert!(
        mods.save_config(mods.version(), "demo", &bad_enum)
            .unwrap_err()
            .contains("枚举")
    );

    let mut bad_range = BTreeMap::new();
    bad_range.insert("retries".to_string(), json!(9));
    assert!(
        mods.save_config(mods.version(), "demo", &bad_range)
            .unwrap_err()
            .contains("上界")
    );

    let mut bad_url = BTreeMap::new();
    bad_url.insert("base_url".to_string(), json!("ftp://x"));
    let err = mods
        .save_config(mods.version(), "demo", &bad_url)
        .unwrap_err();
    assert!(err.contains("http"), "{}", err);
}

#[test]
fn reset_removes_the_file_and_returns_defaults() {
    let (mods, dir) = demo("reset");
    let mut patch = BTreeMap::new();
    patch.insert("provider".to_string(), json!("brave"));
    mods.save_config(mods.version(), "demo", &patch)
        .expect("保存");
    assert!(dir.join("config.json").is_file());
    mods.reset_config(mods.version(), "demo").expect("重置");
    assert!(!dir.join("config.json").exists());
    assert_eq!(
        mods.config_values("demo").expect("缺省值").get("provider"),
        Some(&json!("deepseek"))
    );
}

#[test]
fn hand_edited_file_ignores_unknown_and_secret_keys() {
    let (mods, dir) = demo("hand-edited");
    std::fs::write(
        dir.join("config.json"),
        r#"{"version":1,"values":{"provider":"brave","nope":1,"token":"leak"}}"#,
    )
    .expect("写文件");
    assert!(
        wait_until(|| mods
            .config_values("demo")
            .ok()
            .and_then(|v| v.get("provider").cloned())
            == Some(json!("brave"))),
        "外部改 config.json 最终收敛"
    );
    let values = mods.config_values("demo").expect("读文件");
    assert_eq!(values.get("provider"), Some(&json!("brave")));
    assert!(!values.contains_key("nope"));
    assert!(!values.contains_key("token"));
}

#[test]
fn file_version_mismatch_is_reported_not_migrated() {
    let (mods, dir) = demo("version");
    std::fs::write(dir.join("config.json"), r#"{"version":2,"values":{}}"#).expect("写文件");
    assert!(
        wait_until(|| mods.config_values("demo").is_err()),
        "非法版本最终进入错误态"
    );
    let err = mods.config_values("demo").unwrap_err();
    assert!(err.contains("version"), "{}", err);
}

#[test]
fn module_without_config_is_an_error() {
    let mut m = module_of("plain");
    m.private = Some(scratch("module-config-plain"));
    let mods = test_modules(Arc::new(VecSource(vec![m])));
    assert!(
        mods.config_values("plain")
            .unwrap_err()
            .contains("没有声明配置")
    );
}

#[test]
fn empty_optional_values_clear_overrides_and_fall_back() {
    let (mods, dir) = demo("empty");
    let mut set = BTreeMap::new();
    set.insert("endpoint".to_string(), json!("https://search.example/v1"));
    mods.save_config(mods.version(), "demo", &set)
        .expect("先写入覆盖");
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).expect("落盘"))
            .expect("JSON");
    assert_eq!(
        file["values"]["endpoint"],
        json!("https://search.example/v1")
    );

    // 空串 = 清除覆盖；没有缺省就回到未设置。
    let mut clear = BTreeMap::new();
    clear.insert("endpoint".to_string(), json!("  "));
    mods.save_config(mods.version(), "demo", &clear)
        .expect("空值可保存");
    assert_eq!(
        mods.config_values("demo").expect("合并").get("endpoint"),
        None
    );
    let text = std::fs::read_to_string(dir.join("config.json")).expect("落盘");
    assert!(!text.contains("endpoint"), "空值不该落盘：{}", text);

    // 有缺省：清掉覆盖后回落缺省，而不是存一个空串。
    let mut set_base = BTreeMap::new();
    set_base.insert("base_url".to_string(), json!("https://mirror.example"));
    mods.save_config(mods.version(), "demo", &set_base)
        .expect("写入地址覆盖");
    let mut clear_base = BTreeMap::new();
    clear_base.insert("base_url".to_string(), json!(""));
    mods.save_config(mods.version(), "demo", &clear_base)
        .expect("空地址可保存");
    assert_eq!(
        mods.config_values("demo").expect("合并").get("base_url"),
        Some(&json!("https://api.deepseek.com"))
    );

    // 未知字段不能因为“值为空”被静默吞掉。
    let mut unknown = BTreeMap::new();
    unknown.insert("nope".to_string(), json!(""));
    assert!(
        mods.save_config(mods.version(), "demo", &unknown)
            .unwrap_err()
            .contains("没有声明字段")
    );
}
