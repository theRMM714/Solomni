//! 目的：registry 子业务的细节实现（适配器）模块根。
//! 管：声明本单元自己的适配器子模块（yaml_settings / yaml_presets）。
//! 不管：对外契约（在 api / ports）；纯逻辑（在 domain）；装配决策（在组合根）。
//! 联动：只能由入口层组合根构造（门禁判定）；实现本单元端口。

pub mod yaml_presets;
pub mod yaml_settings;
