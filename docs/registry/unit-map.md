# 单元地图 · registry

> 定位：registry（登记处）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/catalog/registry/api.rs`

> 本文是 **registry** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/catalog/registry/api.rs` | 入站面：登记处 DTO 的重导出、`Registry` 入站对象与呈现层的队列面 `RegistryOps`（内部线程 + 命令队列） |
| `src/units/business/catalog/registry/service.rs` | 登记处的状态与用例：经 `RegistryModel` 持四份 yaml 的版本化不可变快照（`Settings` + error），读走当前快照；写前直接权威读盘与 `expected_version` 对账，写成功才经 `SettingsStore` 落盘并发布新快照 |
| `src/units/business/catalog/registry/service/registry_model.rs` | 登记处读模型：版本化不可变 `RegistrySnapshot`（`Settings` / error）、单飞对账、`Watch` 窄过滤四份 yaml 与周期兜底；非法内容稳定窗口内保留 last-good、超窗发布 error 并升版本、修复自动清错；写前权威读盘校验与 `expected_version` 冲突拒绝，写失败不发布 |
| `src/units/business/catalog/registry/ports.rs` | 出站端口：四份 yaml 的持久化 `SettingsStore`（load / save） |
| `src/units/business/catalog/registry/domain/providers.rs` | 登记处的设置状态与通道解析：`AppSettings`（`settings.yaml` 的基本设置，沙箱只留 `sandbox.machine.windows.write_acl` 机器授权）、`Settings`（四份 yaml 的内存合体）与 `impl Settings` 的通道解析、工具形态、上下文窗口、思考片段与视图；设置与压缩的校验；供应商与模型的值形态在 `pure` 的 registry_model |
| `src/units/business/catalog/registry/domain/picks.rs` | 拟名单与模型的落地：`resolve_picks` 把核心拟的名单逐条校验成 agent 实例并给出拒收理由、`unique_instance_name` 去重尾号、`model_listing` 渲染可用模型清单（被校验的形状在 `pure` 的 registry_model） |
| `src/units/business/catalog/registry/detail/yaml_settings.rs` | `SettingsStore` 的磁盘实现：providers / models / settings / agents 四份 yaml 的读写（密钥只落 `providers.yaml`；私密权限经 `fs_meta::restrict_private_file`） |
| `src/units/business/catalog/registry/detail/yaml_presets.rs` | 内置 agent 预设的装载：从 `agents/presets.yaml` 读成 `AgentPresets` 并做装配期校验 |
