//! 目的：内置 agent 预设的装载——`agents/presets.yaml` 读成 `AgentPresets`，装配期校验在这里收口。
//! 管：`YamlPresets::load` 的读取、解析与 `validate` 调用。
//! 不管：形状本身（在 `registry_model`）；读盘（`resource::assets` 端口）；消费（登记处）。
//! 联动：组合根装载并注入登记处；装载失败就是装配失败。

use std::sync::Arc;

use crate::units::pure::registry_model::api::AgentPresets;
use crate::units::resource::assets::api::{Assets, Doc};

/// 目的：从随包只读内容里装载内置 agent 预设。
pub struct YamlPresets {
    assets: Arc<dyn Assets>,
}

impl YamlPresets {
    /// 目的：按只读内容端口装配。
    pub fn new(assets: Arc<dyn Assets>) -> YamlPresets {
        YamlPresets { assets }
    }

    /// 目的：读预设表、解析成形状并做装配期校验。
    /// 错误：读不了、不是合法 yaml、或校验不过（文案点名文件与出问题的那一项）。
    pub fn load(&self) -> Result<AgentPresets, String> {
        let text = self
            .assets
            .read(Doc::Presets)
            .map_err(|e| format!("内置 agent 预设表读不了（{}）：{e}", Doc::Presets.label()))?;
        let presets: AgentPresets = yaml_serde::from_str(&text)
            .map_err(|e| format!("内置 agent 预设表非法（{}）：{e}", Doc::Presets.label()))?;
        presets.validate()?;
        Ok(presets)
    }
}
