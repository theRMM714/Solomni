//! 目的：隐秘字段与供应商密钥的统一存储与解析——`SecretOps` 的实现。
//! 管：vault 状态、值缓存与落盘、模块 env 解析、供应商 key、按模块脱敏；只认 `SecretStore` 端口与模块清单事实。
//! 不管：加密/文件/keyring（detail）、供应商登记（registry）、字段声明解析（modules 的 config 段）。
//! 联动：api 见 `api.rs`，端口见 `ports.rs`；由 `main.rs` 装配，registry 经 `provider_key` 取通道密钥。

use crate::units::business::catalog::modules::api::{ConfigField, ConfigType, Modules, Roster};
use crate::units::business::catalog::secrets::api::{
    SecretKey, SecretOps, SecretOwner, SecretStatus, SecretView, VaultEntries, VaultError,
};
use crate::units::business::catalog::secrets::ports::SecretStore;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// 目的：vault 的运行态：状态、条目与锁定原因（原因只给诊断，不含值）。
struct State {
    status: SecretStatus,
    values: VaultEntries,
    /// 目的：在途显式写 / 解锁 / 恢复口令操作的计数；期间读路径不得用磁盘摘要打断并发布失效态。
    in_flight: usize,
    /// 目的：只用于脱敏的已知秘密值（含失效前 / 轮换前仍可能被运行实例持有的旧值；不用于 env / 密钥返回 / 写盘）。
    redact_values: VaultEntries,
    reason: Option<String>,
    version: u64,
    fingerprint: Option<String>,
}

/// 目的：隐秘字段能力——持状态与存储端口，按统一 API 答话。
pub struct SecretsService {
    modules: Arc<dyn Modules + Send + Sync>,
    store: Arc<dyn SecretStore + Send + Sync>,
    state: Mutex<State>,
}

impl SecretsService {
    /// 目的：组合根专用——注入模块清单与存储端口；解不开时进入 Locked，不让装配失败阻断用户修复。
    pub fn new(
        modules: Arc<dyn Modules + Send + Sync>,
        store: Arc<dyn SecretStore + Send + Sync>,
    ) -> Result<SecretsService, String> {
        let loaded = store.load();
        // 首启 load 可能初始化 vault 并写出文件；摘要必须在 load 之后取，才能覆盖随后的外部修改 / 删除。
        let fingerprint = store.fingerprint().ok().flatten();
        let state = match loaded {
            Ok(values) => {
                let redact_values = values.clone();
                State {
                    status: SecretStatus::Unlocked,
                    values,
                    in_flight: 0,
                    redact_values,
                    reason: None,
                    version: 1,
                    fingerprint,
                }
            }
            Err(error) => State {
                status: SecretStatus::Locked,
                values: VaultEntries::new(),
                in_flight: 0,
                redact_values: VaultEntries::new(),
                reason: Some(Self::error_text(&error)),
                version: 1,
                fingerprint,
            },
        };
        Ok(SecretsService {
            modules,
            store,
            state: Mutex::new(state),
        })
    }

    /// 目的：把存储错误翻成可操作的一句话；不包含任何密钥值。
    fn error_text(error: &VaultError) -> String {
        match error {
            VaultError::Unavailable => {
                "平台密钥库不可用：当前会话无法解锁密钥 vault；请在桌面密钥库可用时启动，或用恢复口令解锁".to_string()
            }
            VaultError::Locked => "密钥 vault 已锁定：请输入恢复口令解锁".to_string(),
            VaultError::LegacyPlaintext => {
                "发现旧明文密钥文件：本版本不迁移，请删除旧 secrets.yaml / providers.yaml 里的 api_key 后重新填写".to_string()
            }
            VaultError::Corrupt => "密钥 vault 损坏或认证失败：请从备份恢复，或重置后重新填写".to_string(),
            VaultError::AlreadyInitialized => "密钥 vault 已经存在：不能覆盖初始化".to_string(),
            VaultError::Io(detail) => format!("读写密钥 vault 失败：{}", detail),
            VaultError::Crypto => "密钥 vault 的加密/解密失败".to_string(),
            VaultError::Stale => "密钥 vault 已在外部修改：旧缓存已失效，请显式重新加载或解锁后再保存".to_string(),
            VaultError::Missing => "密钥 vault 文件不存在：旧缓存已失效，请显式重新加载或初始化后再继续".to_string(),
        }
    }

    /// 目的：当前状态下的涉密操作守卫；Locked 时带原因拒绝。
    fn require_unlocked<'a>(&self, state: &'a State) -> Result<&'a VaultEntries, String> {
        if state.status != SecretStatus::Unlocked {
            return Err(state
                .reason
                .clone()
                .unwrap_or_else(|| "密钥 vault 已锁定".to_string()));
        }
        Ok(&state.values)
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

    /// 目的：校验秘密字段的值形状（多 key 按 JSON 字符串数组存）。
    fn check_value(field: &ConfigField, name: &str, value: &str) -> Result<(), String> {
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
        Ok(())
    }

    /// 目的：按 owner 校验字段并返回要写入的键；provider 只接受 `api_key`。
    fn locate_owner(
        &self,
        owner: &SecretOwner,
        name: &str,
    ) -> Result<(SecretKey, Option<ConfigField>), String> {
        match owner {
            SecretOwner::Module(module) => {
                let roster = self.modules.roster();
                let field = Self::locate(&roster, module, name)?.clone();
                Ok((
                    SecretKey {
                        owner: owner.clone(),
                        name: name.to_string(),
                    },
                    Some(field),
                ))
            }
            SecretOwner::Provider(_) => {
                if name != "api_key" {
                    return Err("供应商的隐秘字段只有 api_key".to_string());
                }
                Ok((
                    SecretKey {
                        owner: owner.clone(),
                        name: name.to_string(),
                    },
                    None,
                ))
            }
            SecretOwner::Connection(_) => {
                if name != "api_key" {
                    return Err("MCP 连接的隐秘字段只有 api_key".to_string());
                }
                Ok((
                    SecretKey {
                        owner: owner.clone(),
                        name: name.to_string(),
                    },
                    None,
                ))
            }
        }
    }

    /// 目的：读路径核对磁盘摘要；外部变化立即清掉内存密钥并进入 Stale，绝不自动解密/重载。
    fn sync_external(&self, state: &mut State) {
        if state.in_flight > 0 || !self.store.tracks_fingerprint() {
            return;
        }
        let now = match self.store.fingerprint() {
            Ok(v) => v,
            Err(error) => {
                self.store.invalidate();
                let changed = state.status != SecretStatus::Stale
                    || state.reason.as_deref() != Some(Self::error_text(&error).as_str());
                state.values = VaultEntries::new();
                state.status = SecretStatus::Stale;
                state.reason = Some(Self::error_text(&error));
                if changed {
                    state.version = state.version.saturating_add(1);
                }
                return;
            }
        };
        if state.fingerprint.is_some() && state.fingerprint != now {
            self.store.invalidate();
            state.values = VaultEntries::new();
            state.status = SecretStatus::Stale;
            state.reason = Some(if now.is_none() {
                "密钥 vault 文件已被删除：旧缓存密钥已失效；请显式重新加载或初始化后再继续"
                    .to_string()
            } else {
                "密钥 vault 文件已在外部修改：旧缓存密钥已失效；请显式重新加载或解锁后再继续"
                    .to_string()
            });
            state.fingerprint = now;
            state.version = state.version.saturating_add(1);
        }
    }

    fn vault_view_from_state(
        state: &State,
    ) -> crate::units::business::catalog::secrets::api::VaultStateView {
        let mut configured_connections: Vec<String> = if state.status == SecretStatus::Unlocked {
            state
                .values
                .iter()
                .filter_map(|(key, value)| match &key.owner {
                    SecretOwner::Connection(id) if key.name == "api_key" && !value.is_empty() => {
                        Some(id.clone())
                    }
                    _ => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        configured_connections.sort();
        crate::units::business::catalog::secrets::api::VaultStateView {
            status: state.status,
            version: state.version,
            error: if state.status == SecretStatus::Unlocked {
                None
            } else {
                state.reason.clone()
            },
            configured_connections,
        }
    }

    fn mark_failure(&self, state: &mut State, error: &VaultError) {
        self.store.invalidate();
        state.values = VaultEntries::new();
        state.status = if matches!(error, VaultError::Stale | VaultError::Missing) {
            SecretStatus::Stale
        } else {
            SecretStatus::Locked
        };
        state.reason = Some(Self::error_text(error));
        state.version = state.version.saturating_add(1);
    }

    fn reconcile_after_success(&self, state: &mut State) {
        if self.store.tracks_fingerprint() {
            state.fingerprint = self.store.fingerprint().ok().flatten();
        }
        state.version = state.version.saturating_add(1);
    }

    /// 目的：标记一次在途磁盘操作（reload 等）；读路径此时跳过外部摘要校验。
    fn begin_io(&self) {
        let mut state = self.state.lock().expect("锁");
        state.in_flight = state.in_flight.saturating_add(1);
    }

    /// 目的：把已确认的值记入只用于脱敏的旧值集合（含历史 / 失效前值）。
    fn remember_redaction(state: &mut State, values: &VaultEntries) {
        for (key, value) in values {
            state.redact_values.insert(key.clone(), value.clone());
        }
    }

    /// 目的：写回整表（先落盘成功再更新缓存；失败保持原状态）。
    fn persist(&self, state: &mut State, values: VaultEntries) -> Result<(), String> {
        if let Err(error) = self.store.save(&values) {
            if matches!(error, VaultError::Stale | VaultError::Missing) {
                self.mark_failure(state, &error);
            }
            return Err(Self::error_text(&error));
        }
        Self::remember_redaction(state, &values);
        state.values = values;
        self.reconcile_after_success(state);
        Ok(())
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
    fn vault_state(&self) -> crate::units::business::catalog::secrets::api::VaultStateView {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        Self::vault_view_from_state(&state)
    }

    fn module_secrets_view(
        &self,
        module: &str,
    ) -> Result<
        (
            crate::units::business::catalog::secrets::api::VaultStateView,
            Vec<crate::units::business::catalog::secrets::api::SecretView>,
        ),
        String,
    > {
        let roster = self.modules.roster();
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let vault = Self::vault_view_from_state(&state);
        let mut out = Vec::new();
        for m in &roster.modules {
            if m.manifest.id != module {
                continue;
            }
            for field in m.manifest.secret_fields() {
                let configured = state
                    .values
                    .get(&SecretKey {
                        owner: SecretOwner::Module(m.manifest.id.clone()),
                        name: field.key.clone(),
                    })
                    .is_some_and(|v| !v.is_empty());
                out.push(SecretView {
                    owner: SecretOwner::Module(m.manifest.id.clone()),
                    name: field.key.clone(),
                    env: Some(field.env.clone()),
                    label: field.label.clone(),
                    desc: field.desc.clone(),
                    configured,
                });
            }
        }
        Ok((vault, out))
    }

    fn status(&self) -> SecretStatus {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        state.status
    }

    fn vault_version(&self) -> u64 {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        state.version
    }

    fn vault_error(&self) -> Option<String> {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        if state.status == SecretStatus::Unlocked {
            None
        } else {
            state.reason.clone()
        }
    }

    fn reload(&self) -> Result<(), String> {
        self.begin_io();
        let result = self.store.reload();
        let mut state = self.state.lock().expect("锁");
        state.in_flight = state.in_flight.saturating_sub(1);
        match result {
            Ok(values) => {
                Self::remember_redaction(&mut state, &values);
                state.values = values;
                state.status = SecretStatus::Unlocked;
                state.reason = None;
                self.reconcile_after_success(&mut state);
                Ok(())
            }
            Err(error) => {
                self.mark_failure(&mut state, &error);
                Err(Self::error_text(&error))
            }
        }
    }

    fn unlock(&self, passphrase: &str) -> Result<(), String> {
        {
            let mut state = self.state.lock().expect("锁");
            self.sync_external(&mut state);
            state.in_flight = state.in_flight.saturating_add(1);
        }
        let result = self.store.unlock(passphrase);
        let mut state = self.state.lock().expect("锁");
        state.in_flight = state.in_flight.saturating_sub(1);
        match result {
            Ok(values) => {
                state.status = SecretStatus::Unlocked;
                Self::remember_redaction(&mut state, &values);
                state.values = values;
                state.reason = None;
                self.reconcile_after_success(&mut state);
                Ok(())
            }
            Err(error) => {
                if matches!(error, VaultError::Stale | VaultError::Missing) {
                    self.mark_failure(&mut state, &error);
                } else {
                    // 正常已解锁缓存不能因 AlreadyInitialized / 输错口令等失败被清空；若盘面已外部变化仍失效。
                    self.sync_external(&mut state);
                    if state.status != SecretStatus::Unlocked {
                        self.mark_failure(&mut state, &error);
                    }
                }
                Err(Self::error_text(&error))
            }
        }
    }

    fn init_with_passphrase(&self, passphrase: &str) -> Result<(), String> {
        if passphrase.trim().is_empty() {
            return Err("恢复口令不能为空".to_string());
        }
        {
            let mut state = self.state.lock().expect("锁");
            self.sync_external(&mut state);
            state.in_flight = state.in_flight.saturating_add(1);
        }
        let result = self.store.init_with_passphrase(passphrase);
        let mut state = self.state.lock().expect("锁");
        state.in_flight = state.in_flight.saturating_sub(1);
        match result {
            Ok(values) => {
                state.status = SecretStatus::Unlocked;
                Self::remember_redaction(&mut state, &values);
                state.values = values;
                state.reason = None;
                self.reconcile_after_success(&mut state);
                Ok(())
            }
            Err(error) => {
                if matches!(error, VaultError::Stale | VaultError::Missing) {
                    self.mark_failure(&mut state, &error);
                } else {
                    self.sync_external(&mut state);
                    if state.status != SecretStatus::Unlocked {
                        self.mark_failure(&mut state, &error);
                    }
                }
                Err(Self::error_text(&error))
            }
        }
    }

    fn set_recovery(&self, passphrase: &str) -> Result<(), String> {
        if passphrase.trim().is_empty() {
            return Err("恢复口令不能为空".to_string());
        }
        {
            let mut state = self.state.lock().expect("锁");
            self.sync_external(&mut state);
            if state.status != SecretStatus::Unlocked {
                return Err(state
                    .reason
                    .clone()
                    .unwrap_or_else(|| Self::error_text(&VaultError::Locked)));
            }
            state.in_flight = state.in_flight.saturating_add(1);
        }
        let result = self.store.set_recovery(passphrase);
        let mut state = self.state.lock().expect("锁");
        state.in_flight = state.in_flight.saturating_sub(1);
        match result {
            Ok(()) => {
                self.reconcile_after_success(&mut state);
                Ok(())
            }
            Err(error) => {
                if matches!(error, VaultError::Stale | VaultError::Missing) {
                    self.mark_failure(&mut state, &error);
                } else {
                    self.sync_external(&mut state);
                }
                Err(Self::error_text(&error))
            }
        }
    }

    fn clear_recovery(&self) -> Result<(), String> {
        {
            let mut state = self.state.lock().expect("锁");
            self.sync_external(&mut state);
            if state.status != SecretStatus::Unlocked {
                return Err(state
                    .reason
                    .clone()
                    .unwrap_or_else(|| Self::error_text(&VaultError::Locked)));
            }
            state.in_flight = state.in_flight.saturating_add(1);
        }
        let result = self.store.clear_recovery();
        let mut state = self.state.lock().expect("锁");
        state.in_flight = state.in_flight.saturating_sub(1);
        match result {
            Ok(()) => {
                self.reconcile_after_success(&mut state);
                Ok(())
            }
            Err(error) => {
                if matches!(error, VaultError::Stale | VaultError::Missing) {
                    self.mark_failure(&mut state, &error);
                } else {
                    self.sync_external(&mut state);
                }
                Err(Self::error_text(&error))
            }
        }
    }

    fn declared(&self) -> Result<Vec<SecretView>, String> {
        let roster = self.modules.roster();
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let mut out = Vec::new();
        for m in &roster.modules {
            for field in m.manifest.secret_fields() {
                let configured = state
                    .values
                    .get(&SecretKey {
                        owner: SecretOwner::Module(m.manifest.id.clone()),
                        name: field.key.clone(),
                    })
                    .is_some_and(|v| !v.is_empty());
                out.push(SecretView {
                    owner: SecretOwner::Module(m.manifest.id.clone()),
                    name: field.key.clone(),
                    env: Some(field.env.clone()),
                    label: field.label.clone(),
                    desc: field.desc.clone(),
                    configured,
                });
            }
        }
        Ok(out)
    }

    fn set(&self, owner: &SecretOwner, name: &str, value: &str) -> Result<(), String> {
        let (key, field) = self.locate_owner(owner, name)?;
        if let Some(field) = &field {
            Self::check_value(field, name, value)?;
        }
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let mut values = self.require_unlocked(&state)?.clone();
        if value.is_empty() {
            values.remove(&key);
        } else {
            values.insert(key, Zeroizing::new(value.to_string()));
        }
        self.persist(&mut state, values)
    }

    fn clear(&self, owner: &SecretOwner, name: &str) -> Result<(), String> {
        let (key, _) = self.locate_owner(owner, name)?;
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let mut values = self.require_unlocked(&state)?.clone();
        values.remove(&key);
        self.persist(&mut state, values)
    }

    fn resolve(&self, module: &str) -> Result<Vec<(String, String)>, String> {
        let roster = self.modules.roster();
        if !roster.modules.iter().any(|m| m.manifest.id == module) {
            return Err(format!("清单里没有模块 {}", module));
        }
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let values = self.require_unlocked(&state)?;
        let mut out = Vec::new();
        if let Some(m) = roster.modules.iter().find(|m| m.manifest.id == module) {
            for field in m.manifest.secret_fields() {
                if let Some(value) = values.get(&SecretKey {
                    owner: SecretOwner::Module(module.to_string()),
                    name: field.key.clone(),
                }) && !value.is_empty()
                {
                    out.push((field.env.clone(), value.as_str().to_string()));
                }
            }
        }
        Ok(out)
    }

    fn provider_key(&self, provider: &str) -> Result<Option<String>, String> {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let values = self.require_unlocked(&state)?;
        Ok(values
            .get(&SecretKey {
                owner: SecretOwner::Provider(provider.to_string()),
                name: "api_key".to_string(),
            })
            .map(|value| value.as_str().to_string()))
    }

    fn provider_configured(&self, provider: &str) -> bool {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        state.status == SecretStatus::Unlocked
            && state
                .values
                .get(&SecretKey {
                    owner: SecretOwner::Provider(provider.to_string()),
                    name: "api_key".to_string(),
                })
                .is_some_and(|value| !value.is_empty())
    }

    fn connection_key(&self, connection: &str) -> Result<Option<String>, String> {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let values = self.require_unlocked(&state)?;
        Ok(values
            .get(&SecretKey {
                owner: SecretOwner::Connection(connection.to_string()),
                name: "api_key".to_string(),
            })
            .map(|value| value.as_str().to_string()))
    }

    fn connection_configured(&self, connection: &str) -> bool {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        state.status == SecretStatus::Unlocked
            && state
                .values
                .get(&SecretKey {
                    owner: SecretOwner::Connection(connection.to_string()),
                    name: "api_key".to_string(),
                })
                .is_some_and(|value| !value.is_empty())
    }

    fn clear_connection_key(&self, connection: &str) -> Result<(), String> {
        let key = SecretKey {
            owner: SecretOwner::Connection(connection.to_string()),
            name: "api_key".to_string(),
        };
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let mut values = self.require_unlocked(&state)?.clone();
        values.remove(&key);
        self.persist(&mut state, values)
    }

    fn redact_connection(&self, connection: &str, text: &str) -> Result<String, String> {
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let mut values = Vec::new();
        if let Some(value) = state.redact_values.get(&SecretKey {
            owner: SecretOwner::Connection(connection.to_string()),
            name: "api_key".to_string(),
        }) && !value.is_empty()
        {
            values.push(("api_key".to_string(), value.as_str().to_string()));
        }
        Ok(redact_known(text, &values))
    }

    fn redact(&self, module: &str, text: &str) -> Result<String, String> {
        let roster = self.modules.roster();
        let mut state = self.state.lock().expect("锁");
        self.sync_external(&mut state);
        let mut values = Vec::new();
        if let Some(m) = roster.modules.iter().find(|m| m.manifest.id == module) {
            for field in m.manifest.secret_fields() {
                if let Some(value) = state.redact_values.get(&SecretKey {
                    owner: SecretOwner::Module(module.to_string()),
                    name: field.key.clone(),
                }) && !value.is_empty()
                {
                    values.push((field.env.clone(), value.as_str().to_string()));
                }
            }
        }
        Ok(redact_known(text, &values))
    }
}
