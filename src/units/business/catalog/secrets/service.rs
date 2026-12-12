//! 目的：隐秘字段的存储与解析——统一管理 API 的实现。
//! 管：值缓存与落盘、按模块解析注入项、按已知值脱敏；只认 SecretStore 端口与 Workspace 的清单事实。
//! 不管：实际注入（消费方按 resolve 取）；通道密钥（registry）；字段声明解析（modules 的 config 段）。
//! 联动：api 见 \`api.rs\`，端口见 \`ports.rs\`；由 \`main.rs\` 装配。
use crate::units::business::catalog::modules::api::{ConfigField, ConfigType, Modules, Roster};
use crate::units::business::catalog::secrets::api::{SecretOps, SecretView};
use crate::units::business::catalog::secrets::ports::SecretStore;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// 目的：定位键——模块 id 与字段名的组合。
fn key(module: &str, name: &str) -> String {
    format!("{}/{}", module, name)
}

/// 目的：隐秘字段能力——持值缓存与存储端口，按统一 API 答话。
pub struct SecretsService {
    modules: Arc<dyn Modules + Send + Sync>,
    store: Arc<dyn SecretStore + Send + Sync>,
    values: Mutex<BTreeMap<String, String>>,
}

impl SecretsService {
    /// 目的：组合根专用——注入工作区清单来源与存储端口；加载失败 = 装配失败（不静默空表）。
    pub fn new(
        modules: Arc<dyn Modules + Send + Sync>,
        store: Arc<dyn SecretStore + Send + Sync>,
    ) -> Result<SecretsService, String> {
        let values = store.load()?;
        Ok(SecretsService {
            modules,
            store,
            values: Mutex::new(values),
        })
    }

    /// 目的：字段必须已被某个模块声明为秘密字段；缺失时如实报错。
    fn locate<'a>(roster: &'a Roster, module: &str, name: &str) -> Result<&'a ConfigField, String> {
        let m = roster
            .modules
            .iter()
            .find(|m| m.manifest.id == module)
            .ok_or_else(|| format!("清单里没有模块 {}", module))?;
        m.manifest
            .secret_fields()
            .find(|f| f.key == name)
            .ok_or_else(|| format!("模块 {} 没有声明秘密字段 {}", module, name))
    }

    /// 目的：把缓存里该模块的已配置值取一份快照（脱敏与解析共用）。
    fn module_values(&self, module: &str, roster: &Roster) -> Vec<(String, String)> {
        let values = self.values.lock().expect("锁");
        let mut out = Vec::new();
        if let Some(m) = roster.modules.iter().find(|m| m.manifest.id == module) {
            for field in m.manifest.secret_fields() {
                if let Some(v) = values.get(&key(module, &field.key))
                    && !v.is_empty()
                {
                    out.push((field.env.clone(), v.clone()));
                }
            }
        }
        out
    }

    /// 目的：写回整表（先改缓存再落盘；落盘失败如实报错）。
    fn persist(&self) -> Result<(), String> {
        let snapshot = self.values.lock().expect("锁").clone();
        self.store.save(&snapshot)
    }
}

/// 目的：把一段文本里的已知秘密值替换成掩码。字符串数组（多 key）按元素逐条替换：
///   整体替换对 JSON 数组串不成立，日志里单个 key 仍会漏。
fn redact_known(text: &str, values: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (_env, value) in values {
        if let Ok(items) = serde_json::from_str::<Vec<String>>(value) {
            for item in items {
                if !item.is_empty() {
                    out = out.replace(&item, "***");
                }
            }
            // 数组串本身也掩掉（例如整段 JSON 被原样回显）。
            if !value.is_empty() {
                out = out.replace(value, "***");
            }
        } else if !value.is_empty() {
            out = out.replace(value, "***");
        }
    }
    out
}

impl SecretOps for SecretsService {
    fn declared(&self) -> Result<Vec<SecretView>, String> {
        let roster = self.modules.roster();
        let values = self.values.lock().expect("锁");
        let mut out = Vec::new();
        for m in &roster.modules {
            for field in m.manifest.secret_fields() {
                out.push(SecretView {
                    module: m.manifest.id.clone(),
                    name: field.key.clone(),
                    env: field.env.clone(),
                    label: field.label.clone(),
                    desc: field.desc.clone(),
                    configured: values
                        .get(&key(&m.manifest.id, &field.key))
                        .is_some_and(|v| !v.is_empty()),
                });
            }
        }
        Ok(out)
    }

    fn set(&self, module: &str, name: &str, value: &str) -> Result<(), String> {
        let roster = self.modules.roster();
        let field = Self::locate(&roster, module, name)?;
        // 多 key 秘密按 JSON 数组存（一个 env 承载）：低层 set 也要守住形状，免得 secret set 写坏配置。
        if field.ty == ConfigType::List && !value.is_empty() {
            let items: Vec<String> = serde_json::from_str(value).map_err(|_| {
                format!(
                    "秘密字段 {} 需要一个 JSON 字符串数组（如 [\"k1\",\"k2\"]）",
                    name
                )
            })?;
            if let Some(max) = field.max_items
                && items.len() > max
            {
                return Err(format!(
                    "秘密字段 {} 最多 {} 项，收到 {}",
                    name,
                    max,
                    items.len()
                ));
            }
            for item in &items {
                if item.trim().is_empty() {
                    return Err(format!("秘密字段 {} 的数组含空项", name));
                }
            }
        }
        self.values
            .lock()
            .expect("锁")
            .insert(key(module, name), value.to_string());
        self.persist()
    }

    fn clear(&self, module: &str, name: &str) -> Result<(), String> {
        let roster = self.modules.roster();
        Self::locate(&roster, module, name)?;
        self.values.lock().expect("锁").remove(&key(module, name));
        self.persist()
    }

    fn resolve(&self, module: &str) -> Result<Vec<(String, String)>, String> {
        let roster = self.modules.roster();
        if !roster.modules.iter().any(|m| m.manifest.id == module) {
            return Err(format!("清单里没有模块 {}", module));
        }
        Ok(self.module_values(module, &roster))
    }

    fn redact(&self, module: &str, text: &str) -> Result<String, String> {
        let roster = self.modules.roster();
        let values = self.module_values(module, &roster);
        Ok(redact_known(text, &values))
    }
}
