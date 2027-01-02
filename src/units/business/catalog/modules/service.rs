//! 目的：模块子业务的用例与端口持有者。
//! 管：按用例答话（清单、清单视图、启停有效值、安装信任、启停写面）；持有清单来源、启停落盘与信任落盘三个端口；清单扫描结果按来源目录戳复用。
//! 不管：目录遍历与目录戳的算法（在 `detail/fs_modules.rs`）；契约与校验（在 `domain/module.rs`）；信任判定（在 `domain/trust.rs`）。
//! 联动：装配（new 出适配器）在组合根；端口只在这里（R12）。

use crate::units::business::catalog::modules::api::{ModuleSwitch, Modules, Roster, RosterView};
use crate::units::business::catalog::modules::domain::config::{
    ConfigDecl, declared_values, is_unset, merge_values, strip_defaults,
};
use crate::units::business::catalog::modules::domain::state::EnabledState;
use crate::units::business::catalog::modules::domain::trust::ModuleTrust;
use crate::units::business::catalog::modules::ports::{
    ConfigStore, ModuleSource, ModuleStateStore, ModuleTrustStore, SourceStamp,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 目的：模块子业务——持清单来源、启停落盘与信任落盘三个端口，按用例答话。
pub struct ModulesService {
    source: Arc<dyn ModuleSource + Send + Sync>,
    store: Arc<dyn ModuleStateStore + Send + Sync>,
    trust_store: Arc<dyn ModuleTrustStore + Send + Sync>,
    config_store: Arc<dyn ConfigStore + Send + Sync>,
    /// 启停覆盖（用户决定）：写只在核心线程（用户动作），读在各处；与 residents 的运行态同口径（内部锁）。
    state: Mutex<EnabledState>,
    /// 第三方模块的安装信任：与启停分开落盘，读多写少；内部锁保证同一时刻只有一份事实。
    trust: Mutex<ModuleTrust>,
    /// 清单扫描缓存：来源的目录戳未变时复用上次的扫描结果（信任划分每次仍按当前信任记录重算）。
    scan: Mutex<Option<(SourceStamp, Roster)>>,
}

impl ModulesService {
    /// 目的：组合根专用——注入清单来源、启停落盘与信任落盘端口，并载入两份用户决定。
    pub fn new(
        source: Arc<dyn ModuleSource + Send + Sync>,
        store: Arc<dyn ModuleStateStore + Send + Sync>,
        trust_store: Arc<dyn ModuleTrustStore + Send + Sync>,
        config_store: Arc<dyn ConfigStore + Send + Sync>,
    ) -> Result<ModulesService, String> {
        let state = store.load()?;
        let trust = trust_store.load()?;
        Ok(ModulesService {
            source,
            store,
            trust_store,
            config_store,
            state: Mutex::new(state),
            trust: Mutex::new(trust),
            scan: Mutex::new(None),
        })
    }

    /// 目的：来源的当前扫描结果：目录戳未变时复用缓存，变了才重扫；返回的是划分信任之前的原始清单。
    fn scanned(&self) -> Roster {
        let stamp = self.source.stamp();
        let cached = {
            let cache = self.scan.lock().expect("锁");
            cache
                .as_ref()
                .filter(|(seen, _)| *seen == stamp)
                .map(|(_, roster)| roster.clone())
        };
        match cached {
            Some(roster) => roster,
            None => {
                let roster = self.source.scan();
                *self.scan.lock().expect("锁") = Some((stamp, roster.clone()));
                roster
            }
        }
    }

    /// 目的：一个模块在给定启停覆盖下的有效启停：模块 = 覆盖 ?? 作者默认；各服务 = 模块停用 ⇒ false，否则覆盖 ?? 作者默认。
    fn switch_of(
        m: &crate::units::business::catalog::modules::api::Module,
        state: &EnabledState,
    ) -> ModuleSwitch {
        let toggle = state.modules.get(&m.manifest.id);
        let enabled = toggle.and_then(|t| t.enabled).unwrap_or(m.manifest.enabled);
        let services = m
            .manifest
            .services
            .iter()
            .map(|(name, decl)| {
                let on = enabled
                    && toggle
                        .and_then(|t| t.services.get(name))
                        .copied()
                        .unwrap_or(decl.enabled);
                (name.clone(), on)
            })
            .collect();
        ModuleSwitch {
            id: m.manifest.id.clone(),
            enabled,
            services,
        }
    }

    /// 目的：把扫描结果分成"可用"与"待信任"：随包模块直接可用；第三方只认版本精确匹配的信任记录。
    fn partition(&self, mut roster: Roster) -> Roster {
        let trust = self.trust.lock().expect("锁");
        let (trusted, pending): (Vec<_>, Vec<_>) = roster
            .modules
            .drain(..)
            .partition(|m| m.bundled || trust.allows(&m.manifest.id, &m.manifest.version));
        roster.modules = trusted;
        roster.pending = pending;
        roster
    }

    /// 目的：在**可用**清单里按 id 找模块（待信任的第三方模块对 agent 与工具面不可见）。
    fn find(&self, id: &str) -> Option<crate::units::business::catalog::modules::api::Module> {
        self.roster()
            .modules
            .into_iter()
            .find(|m| m.manifest.id == id)
    }

    /// 目的：模块的**有效**启用（用户覆盖 ?? 作者默认；不存在 = false）。
    fn effective_module(&self, id: &str) -> bool {
        self.switch_of_id(id).map(|s| s.enabled).unwrap_or(false)
    }

    /// 目的：服务的**有效**启用（模块停用 ⇒ false；覆盖 ?? 作者默认）。
    fn effective_service(&self, module: &str, name: &str) -> bool {
        self.switch_of_id(module)
            .and_then(|s| s.services.get(name).copied())
            .unwrap_or(false)
    }

    /// 目的：可用清单里某个模块的有效启停；不在清单（含待信任）= `None`。
    fn switch_of_id(&self, id: &str) -> Option<ModuleSwitch> {
        let m = self.find(id)?;
        let state = self.state.lock().expect("锁");
        Some(Self::switch_of(&m, &state))
    }
}

impl ModulesService {
    /// 目的：定位模块的配置声明与私有区；没有声明/私有区不可用都如实报错。
    fn config_target(&self, id: &str) -> Result<(ConfigDecl, PathBuf), String> {
        let m = self
            .find(id)
            .ok_or_else(|| format!("清单里没有模块 {}", id))?;
        let decl = m
            .manifest
            .config
            .clone()
            .ok_or_else(|| format!("模块 {} 没有声明配置", id))?;
        let dir = m
            .private
            .ok_or_else(|| format!("模块 {} 的私有区不可用（data/modules/{}/userdata）", id, id))?;
        Ok((decl, dir))
    }

    /// 目的：有效配置值 = 缺省值 + 用户覆盖；文件里的未知字段与秘密字段一律不进结果。
    fn config_values_of(&self, id: &str) -> Result<BTreeMap<String, Value>, String> {
        let (decl, dir) = self.config_target(id)?;
        let raw = self.config_store.load(&dir)?.unwrap_or_default();
        let overrides = declared_values(&decl, &raw);
        merge_values(&decl, &overrides)
    }
}

impl Modules for ModulesService {
    fn roster(&self) -> Roster {
        self.partition(self.scanned())
    }

    fn roster_view(&self) -> RosterView {
        let roster = self.roster();
        let state = self.state.lock().expect("锁");
        let switches = roster
            .modules
            .iter()
            .map(|m| Self::switch_of(m, &state))
            .collect();
        RosterView { roster, switches }
    }

    fn module_enabled(&self, id: &str) -> bool {
        self.effective_module(id)
    }

    fn service_enabled(&self, module: &str, service: &str) -> bool {
        self.effective_service(module, service)
    }

    fn config_values(&self, id: &str) -> Result<BTreeMap<String, Value>, String> {
        self.config_values_of(id)
    }

    fn save_config(&self, id: &str, values: &BTreeMap<String, Value>) -> Result<(), String> {
        let (decl, dir) = self.config_target(id)?;
        let current = self.config_store.load(&dir)?.unwrap_or_default();
        let mut patch = declared_values(&decl, &current);
        for (key, value) in values {
            // 空值 = 清除这一项覆盖（不是把 "" 写进文件）：随后 merge 回落缺省 / 变成未设置。
            // 未知字段照旧留给 merge_values 报错，不能因为值为空就被静默吞掉。
            match decl.field(key) {
                Some(field) if is_unset(field, value) => {
                    patch.remove(key);
                }
                _ => {
                    patch.insert(key.clone(), value.clone());
                }
            }
        }
        let full = merge_values(&decl, &patch)?;
        let stored = strip_defaults(&decl, &full);
        self.config_store.save(&dir, &stored)
    }

    fn reset_config(&self, id: &str) -> Result<(), String> {
        let (_, dir) = self.config_target(id)?;
        self.config_store.remove(&dir)
    }

    fn set_module_enabled(&self, id: &str, on: bool) -> Result<(), String> {
        if self.find(id).is_none() {
            return Err(format!("清单里没有模块 {}", id));
        }
        let mut state = self.state.lock().expect("锁");
        state.modules.entry(id.to_string()).or_default().enabled = Some(on);
        self.store.save(&state)
    }

    fn set_service_enabled(&self, module: &str, name: &str, on: bool) -> Result<(), String> {
        let Some(m) = self.find(module) else {
            return Err(format!("清单里没有模块 {}", module));
        };
        if !m.manifest.services.contains_key(name) {
            return Err(format!("模块 {} 没有声明服务 {}", module, name));
        }
        let mut state = self.state.lock().expect("锁");
        state
            .modules
            .entry(module.to_string())
            .or_default()
            .services
            .insert(name.to_string(), on);
        self.store.save(&state)
    }

    fn trust_module(&self, id: &str) -> Result<(), String> {
        let roster = self.roster();
        if roster.modules.iter().any(|m| m.manifest.id == id) {
            // 已可用：随包模块本来就不需要确认；已信任的第三方重复确认是幂等成功。
            return Ok(());
        }
        let Some(m) = roster.pending.iter().find(|m| m.manifest.id == id) else {
            return Err(format!("清单里没有模块 {}", id));
        };
        let mut trust = self.trust.lock().expect("锁");
        let mut next = trust.clone();
        next.trust(id, &m.manifest.version);
        self.trust_store.save(&next)?;
        *trust = next;
        Ok(())
    }

    fn untrust_module(&self, id: &str) -> Result<(), String> {
        if crate::units::business::catalog::modules::domain::trust::is_bundled(id) {
            return Err(format!("{} 是随包模块，不能撤销信任", id));
        }
        if self.find(id).is_none() {
            return Err(format!("清单里没有可信的模块 {}", id));
        }
        let mut trust = self.trust.lock().expect("锁");
        let mut next = trust.clone();
        next.untrust(id);
        self.trust_store.save(&next)?;
        *trust = next;
        Ok(())
    }
}
