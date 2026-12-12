//! 目的：模块配置（非秘密值）的文件落盘——\`<userdata>/config.json\`。
//! 管：读 / 原子写 / 删；只认 \`{version, values}\` 这一种形状。
//! 不管：值是否合法（在 \`service.rs\` 按声明校验）；秘密值（在 \`catalog::secrets\`）。
//! 联动：端口见 \`ports.rs\`；装配见组合根；写盘只经 \`kernel::api::fs\`。
use crate::kernel::api::fs::{self, Expect};
use crate::units::business::catalog::modules::domain::config::CONFIG_VERSION;
use crate::units::business::catalog::modules::ports::ConfigStore;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// 目的：配置文件名（固定；不随模块变化）。
pub const CONFIG_FILE: &str = "config.json";

/// 目的：本机文件实现。
pub struct FsConfigStore;

impl ConfigStore for FsConfigStore {
    fn load(&self, dir: &Path) -> Result<Option<BTreeMap<String, Value>>, String> {
        let path = dir.join(CONFIG_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("读不了模块配置 {}：{}", path.display(), e)),
        };
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| format!("模块配置 {} 不是合法 JSON：{}", path.display(), e))?;
        let Some(obj) = value.as_object() else {
            return Err(format!("模块配置 {} 必须是 JSON 对象", path.display()));
        };
        let version = obj.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version != CONFIG_VERSION as u64 {
            return Err(format!(
                "模块配置 {} 的 version 不是 {}（收到 {}）：本版本不迁移旧格式",
                path.display(),
                CONFIG_VERSION,
                version
            ));
        }
        let Some(values) = obj.get("values") else {
            return Ok(Some(BTreeMap::new()));
        };
        let Some(values) = values.as_object() else {
            return Err(format!(
                "模块配置 {} 的 values 必须是 JSON 对象",
                path.display()
            ));
        };
        let mut out = BTreeMap::new();
        for (k, v) in values {
            out.insert(k.clone(), v.clone());
        }
        Ok(Some(out))
    }

    fn save(&self, dir: &Path, values: &BTreeMap<String, Value>) -> Result<(), String> {
        fs::ensure_dir(dir)
            .map_err(|fault| format!("建模块私有区失败（{}）：{}", dir.display(), fault.message))?;
        let path = dir.join(CONFIG_FILE);
        let body = json!({ "version": CONFIG_VERSION, "values": values });
        let text = serde_json::to_string_pretty(&body)
            .map_err(|e| format!("序列化模块配置失败：{}", e))?;
        let mut text = text;
        text.push('\n');
        fs::write(None, &path, text.as_bytes(), Expect::Any)
            .map(|_| ())
            .map_err(|fault| format!("写模块配置 {} 失败：{}", path.display(), fault.message))
    }

    fn remove(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(CONFIG_FILE);
        fs::remove_tree(&path)
            .map_err(|fault| format!("删模块配置 {} 失败：{}", path.display(), fault.message))
    }
}
