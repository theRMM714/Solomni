//! 目的：模块子业务的细节实现（本单元自己的适配器）。
//! 管：`FsModules`（扫描 `modules/`）、`YamlModuleTrust`（信任记录落盘）、`FsConfigStore`（配置落盘）。
//! 不管：端口形状（在 `ports.rs`）；清单契约与校验（在 `domain/`）。
//! 联动：只能由入口层的组合根构造（门禁判定）。
pub mod fs_config;
pub mod fs_modules;
pub mod yaml_module_state;
pub mod yaml_module_trust;
pub use fs_config::FsConfigStore;
pub use fs_modules::FsModules;
pub use yaml_module_state::YamlModuleState;
pub use yaml_module_trust::YamlModuleTrust;
