//! 目的：工具单元的机制实现（本单元自己的适配器，只能由入口层的组合根构造）。
//! 管：`yaml_systools`（`systools/` 两份 yaml 的装配输入）。
//! 不管：端口定义（在 `ports.rs`）；纯规则（在 `domain/`）；装配（在入口层组合根）。
//! 联动：由 `main.rs` 构造并作为 `SystoolsSource` 端口注入 `service/`。

pub mod yaml_systools;
