# home（登记处资源）

> 定位：`data/.home` 这块盘的唯一主人——哪几份登记处文档能存在、怎么读、怎么写（原子、私密）。
> 效力：规范｜核对：2026-12-29｜依据：`src/units/resource/home/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：登记处文档的**清单**（`Doc`：providers / models / settings / agents / secrets / modules / modules-trust / services-trust / mcp-connections）、**读取**（文件不存在 = `None`，其余错误如实报）、**整份写回**（原子，读者读不到半份）、**私密权限**（除 `modules.yaml` / `modules-trust.yaml` / `services-trust.yaml` 外一律 0600）。
- 不管：文档的**内容形态**——yaml 结构与解码留在各业务单元（`catalog` 的 `registry` / `secrets` / `modules`），本单元只搬运原样文本。
- 不管：路径本身（`data/.home` 由 `kernel::domain::layout` 给，组合根传进来）。
- 不管：校验规则（如沙箱授权自洽）——那是 `catalog::registry::domain` 的判断。

## 入站契约与状态归属

- 入站面：`api`（`Home` + `Doc`）。
- 出站端口：`HomeFiles` **只由 `service.rs` 持有**（R12）；真实实现 `detail::FsHome` 只由组合根构造。
- 状态归属：**无内存状态**——每次读写都直达盘；并发读写由文件系统原子性保证，本单元不加锁（登记处的串行由调用方与单实例门共同保证）。
- 契约方向：`catalog` 的持久化适配器（`registry::detail::YamlSettingsStore`、`secrets::detail::VaultStore`、`modules::detail::YamlModuleState`、`modules::detail::YamlModuleTrust`）与 `residents::detail::{YamlServiceTrust, YamlConnections}` 依赖 `Home`，本单元**不依赖任何业务 DTO**——资源单元不反向依赖业务，这是本单元只搬运文本的原因。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`
- 谁在用我：`catalog`、`entry`（组合根装配）

## 一、盘上有什么

| 文档 | 文件 | 私密 | 内容归谁解释 |
| --- | --- | --- | --- |
| `Doc::Providers` | `providers.yaml` | 是 | `catalog::registry` |
| `Doc::Models` | `models.yaml` | 是 | `catalog::registry` |
| `Doc::Settings` | `settings.yaml` | 是 | `catalog::registry` |
| `Doc::Agents` | `agents.yaml` | 是 | `catalog::registry` |
| `Doc::Secrets` | `secrets.vault` | 是 | `catalog::secrets` |
| `Doc::SecretsLegacy` | `secrets.yaml` | 是 | `catalog::secrets`（只检测并拒收，不写） |
| `Doc::Modules` | `modules.yaml` | 否 | `catalog::modules` |
| `Doc::ModuleTrust` | `modules-trust.yaml` | 否 | `catalog::modules` |
| `Doc::ServicesTrust` | `services-trust.yaml` | 否 | `residents`（操作定义的已批准基线与已拒绝候选摘要；存储端口只由 residents 的 service 持有） |
| `Doc::McpConnections` | `mcp-connections.yaml` | 是 | `residents`（核心级 MCP 连接登记：id → 传输 / 端点 / 命令 / 认证方式；密钥只在加密 vault，不进本文件） |

- 新增一份登记处文档 = 在 `src/units/resource/home/domain/doc.rs` 加一个 `Doc` 变体（文件名 + 是否私密），在消费方接上解码；路径与权限不必再各写一遍。
- 台账不在这里：`data/state/`（进程账、围栏授权、锁、首启回执）归 kernel 与 `system`，见 [state.md](../architecture/state.md)。

## 二、写入必须原子

- 整份写回原子：读者永远看到完整的一份，崩溃只留临时文件（实现在 `src/units/resource/home/detail/fs_home.rs`）。
- 失败如实报（`建登记处目录失败` / `写登记处失败`），不吞错、不静默回退默认值——「配置读不到」与「没有配置」是两件事。

## 改动本单元时必须同步

- 新增 / 改动 `Doc` → 消费方解码（`catalog` 各子业务）与 [registry/README.md](../registry/README.md)、[secrets/README.md](../secrets/README.md)、[modules/README.md](../modules/README.md) 的落盘路径描述。
- 改动端口形状 → [rules/testing/doubles.md](../../rules/testing/doubles.md) 的端口矩阵。
- 盘面布局改动的唯一权威是 `src/units/pure/layout/domain.rs` 与 [state.md](../architecture/state.md)；本页不重复常量。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
