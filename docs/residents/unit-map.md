# 单元地图 · residents

> 定位：residents（常驻服务）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2027-01-02｜依据：`src/units/business/residents/api.rs`

> 本文是 **residents** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/residents.rs` | 单元根：只声明子业务（`api` / `detail` / `domain` / `ports` / `service`） |
| `src/units/business/residents/api.rs` | 统一管理 API（`ResidentOps`）与 DTO（`ServiceView` / `ServiceDetail` / `ConnectionView` / `ConnectionDetail` / `ConnectionDraft` / `Operation` / `ApprovalState` 等）；未注入时的空实现 `NoResidents` |
| `src/units/business/residents/ports.rs` | 出站端口：模块服务与核心级 MCP 连接适配器（`ServiceAdapter` / `ServiceInstance` / `LaunchSpec` / `ConnectionAdapter` / `ConnectionLaunchSpec` / 刷新三态 `OperationsRefresh`）、操作信任落盘（`ServiceTrustStore`）、连接登记落盘（`ConnectionStore`）与连接引用事实（`ConnectionRefs`） |
| `src/units/business/residents/service/views.rs` | 常驻服务 / MCP 连接定义读视图组装：同一 ResidentsSnapshot 与 vault 状态视图下产出服务 / 连接 / 版本 / 错误 |
| `src/units/business/residents/service/definitions.rs` | 常驻服务信任 / MCP 连接登记版本化定义快照模型：对账节拍、窄监听、周期兜底、非法内容稳定窗口、写前权威盘面 preflight 与发布 |
| `src/units/business/residents/service.rs` | 模块服务注册表与生命周期（启停 / 开关 / 调用 / 租约回收）；操作基线 / 待确认 / 已拒绝状态、调用期授权门、刷新冻结与差异卡裁决；连接状态字段与组合根注入入口；常驻服务信任 / MCP 连接登记版本化定义快照（窄监听、周期对账、稳定窗口错误态、写前权威盘面 preflight 与 expected_version 冲突） |
| `src/units/business/residents/service/connection.rs` | 核心级 MCP 连接登记用例：带 expected_version 的增删改启停、密钥边界、被引用拒绝删除、起停 / 崩溃标记 / 租约回收、运行实例定义变化检测与待显式重启保护、与模块服务同一条基线与统一裁决通道 |
| `src/units/business/residents/domain.rs` | 纯逻辑入口：声明 `operations`、`trust` 与 `connection` |
| `src/units/business/residents/domain/operations.rs` | 规范化 JSON（键序 / 数字 / 数组）、操作与候选摘要、重名校验、基线差异分类 |
| `src/units/business/residents/domain/trust.rs` | 信任记录模型与 YAML 编解码、批准 / 保留旧清单 / 清模块与连接、调用判定、模块服务与连接的差异裁决卡文案与选项 id |
| `src/units/business/residents/domain/connection.rs` | 核心级 MCP 连接配置模型（传输 / 认证 / 超时 / 启停）、id 与字段校验、`mcp-connections.yaml` 编解码 |
| `src/units/business/residents/detail.rs` | 机制实现入口（只有组合根能构造）：声明 `mcp`、`mcp_connection`、`mcp_protocol`、`mcp_http`、`yaml_service_trust` 与 `yaml_connections` 并重导出 |
| `src/units/business/residents/detail/mcp.rs` | 模块声明的 MCP stdio 适配器（初始化为 2024-11-05 握手 / tools/list / tools/call / list_changed 刷新三态） |
| `src/units/business/residents/detail/yaml_service_trust.rs` | 操作信任记录的 YAML 落盘适配器（`data/.home/services-trust.yaml`；文件不存在 = 空） |
| `src/units/business/residents/detail/mcp_connection.rs` | 核心级 MCP 连接适配器：stdio 会话、现代 2026-07-28 探测与旧版回退、工具列表 / 调用 / 通知刷新；`impl ConnectionAdapter for McpAdapter` |
| `src/units/business/residents/detail/mcp_protocol.rs` | MCP 协议纯函数：版本常量、`_meta`、JSON-RPC / SSE 解析、结果文本、头值编码、`x-mcp-header` 校验与取值 |
| `src/units/business/residents/detail/mcp_http.rs` | Streamable HTTP 会话：现代发现 / 旧版 initialize 回退、POST 与 SSE、协议 / 会话 / 认证 / `Mcp-Name` / `Mcp-Param-*` 头、核心出站准入 |
| `src/units/business/residents/detail/yaml_connections.rs` | 核心级 MCP 连接登记的 YAML 落盘适配器（`data/.home/mcp-connections.yaml`；文件不存在 = 空） |