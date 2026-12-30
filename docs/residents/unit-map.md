# 单元地图 · residents

> 定位：residents（常驻服务）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-31｜依据：`src/units/business/residents/api.rs`

> 本文是 **residents** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/residents.rs` | 单元根：只声明子业务（`api` / `detail` / `domain` / `ports` / `service`） |
| `src/units/business/residents/api.rs` | 统一管理 API（`ResidentOps`）与 DTO（`ServiceView` / `ServiceDetail` / `Operation` / `ApprovalState` 等）；未注入时的空实现 `NoResidents` |
| `src/units/business/residents/ports.rs` | 出站端口：协议适配器（`ServiceAdapter` / `ServiceInstance` / `LaunchSpec` / 刷新三态 `OperationsRefresh`）与操作信任落盘（`ServiceTrustStore`） |
| `src/units/business/residents/service.rs` | 注册表与生命周期（启停 / 开关 / 调用 / 租约回收）；操作基线 / 待确认 / 已拒绝状态、调用期授权门、刷新冻结与差异卡裁决 |
| `src/units/business/residents/domain.rs` | 纯逻辑入口：只声明 `operations` 与 `trust` |
| `src/units/business/residents/domain/operations.rs` | 规范化 JSON（键序 / 数字 / 数组）、操作与候选摘要、重名校验、基线差异分类 |
| `src/units/business/residents/domain/trust.rs` | 信任记录模型与 YAML 编解码、批准 / 保留旧清单 / 清模块、调用判定、差异裁决卡文案与选项 id |
| `src/units/business/residents/detail.rs` | 机制实现入口（只有组合根能构造）：声明 `mcp` 与 `yaml_service_trust` 并重导出 |
| `src/units/business/residents/detail/mcp.rs` | MCP stdio 适配器（握手 / tools/list / tools/call / list_changed 刷新三态） |
| `src/units/business/residents/detail/yaml_service_trust.rs` | 操作信任记录的 YAML 落盘适配器（`data/.home/services-trust.yaml`；文件不存在 = 空） |
