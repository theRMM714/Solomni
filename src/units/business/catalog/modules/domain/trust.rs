//! 目的：第三方模块的安装信任——用户对"这个版本的模块代码可以进入产品"的确认。
//! 管：随包模块名单（编译期生成）、信任记录的纯逻辑（id → 已确认版本）。
//! 不管：落盘（`detail/yaml_module_trust.rs`）、清单过滤与用例（`service.rs`）、模块能力声明（`module.rs`）。
//! 联动：`Module.bundled` 由这里判定；信任按版本精确匹配，版本变化自然回到待信任。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

include!(concat!(env!("OUT_DIR"), "/bundled_modules.rs"));

/// 目的：这个模块是否随产品包一起发布（编译期 `modules/` 的清单就是事实）。
/// 约束：随包模块不需要用户确认；名单外的一律按第三方处理，默认不信任。
pub fn is_bundled(id: &str) -> bool {
    BUNDLED_MODULES.contains(&id)
}

/// 目的：用户已确认信任的第三方模块及其版本。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct ModuleTrust {
    /// 目的：模块 id → 用户确认过的版本；只认精确相等。
    #[serde(default)]
    versions: BTreeMap<String, String>,
}

impl ModuleTrust {
    /// 目的：这个模块的这一版能不能进入产品——随包直接放行，第三方要求版本已被确认。
    pub fn allows(&self, id: &str, version: &str) -> bool {
        is_bundled(id) || self.versions.get(id).is_some_and(|v| v == version)
    }

    /// 目的：记下用户对某模块某版本的信任。
    pub fn trust(&mut self, id: &str, version: &str) {
        self.versions.insert(id.to_string(), version.to_string());
    }

    /// 目的：撤销一个第三方模块的信任；没有记录也算成功（幂等）。
    pub fn untrust(&mut self, id: &str) {
        self.versions.remove(id);
    }
}

/// 目的：从 `modules-trust.yaml` 的文本解出信任记录。
pub fn decode(text: &str) -> Result<ModuleTrust, String> {
    yaml_serde::from_str::<ModuleTrust>(text).map_err(|e| format!("modules-trust.yaml 非法：{}", e))
}

/// 目的：把信任记录编码成 `modules-trust.yaml` 的文本。
pub fn encode(state: &ModuleTrust) -> Result<String, String> {
    yaml_serde::to_string(state).map_err(|e| e.to_string())
}
