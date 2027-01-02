# modules（模块公地）

> 定位：模块的发现、`module.yaml` 契约与启停状态——**所有需要模块的人的上游**。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/catalog/modules/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：扫描 `modules/`、`module.yaml` 契约与校验（含 `permissions` 的词表与互斥）、模块清单（`Roster`，含待信任的 `pending`）、清单文本（`listing`）、模块与服务的启停状态（有效值 = 用户覆盖 ?? 作者默认）、第三方模块的安装信任（信任绑定版本）。
- 不管：工具面与参数渲染（`tools` / `session` 消费模块声明）、常驻服务的运行态与生命周期（`residents`）、隐秘字段的**值**（`secrets`）、运行包库与选包（`packages`）、执行计划（`packages` 的 `run_plan`）、身份块渲染（`session`）、登记与装配（`registry` / `runtime`）。
- 管（配置）：`config` 声明的校验、非秘密值的 `<userdata>/config.json` 读写（与缺省值合并、只存差异、原子写）、秘密字段标识的派生（值由 `secrets` 子业务落 `.home/`）。

## 入站契约与状态归属

- 入站面：`api::ModulesOps`（只读面：`roster` / `roster_view`（清单 + 每个模块与服务的有效启停，一次核心往返）/ `module_enabled`）+ `api::Modules`（用例面：再加 `service_enabled` / `set_module_enabled` / `set_service_enabled` / `trust_module` / `untrust_module`）；同一处还重导出入口判定 `EntryProblem` / `MissingEntry` / `missing_entries_for` / `runs_on_target` 与 `source_dir`（实现在 `src/units/business/catalog/modules/domain/entry.rs`）。
- 出站端口：`ModuleSource`、`ModuleStateStore` 与 `ModuleTrustStore` **只由 `service.rs` 持有**（R12）。
- 信任语义：模块分两类——`bundled`（随包，编译期由 `build.rs` 扫 `modules/*/module.yaml` 生成名单，`domain/trust.rs::is_bundled` 判定）与第三方。随包模块直接可信；第三方模块默认只进 `Roster.pending`，只有 `ModuleTrust` 里记着**同一个 id + 同一个 version** 时才进 `Roster.modules`。信任绑版本，模块升级 / 改版本后自动回到 `pending`；`untrust_module` 撤销信任，随包模块不允许撤销。agent、工具面与常驻服务只看 `Roster.modules`，构建入口是例外（用户点名的显式动作，可编 `pending` 模块）。
- 启停语义：有效值 = 用户覆盖（`data/.home/` 的 `modules.yaml`）?? 作者默认（`module.yaml` 顶层 `enabled` 与 `services.<名>.enabled`）；**模块停用 ⇒ 它的服务一律有效地停用**（`src/units/business/catalog/modules/domain/state.rs`）。
- 契约类型：`Module` / `ModuleManifest` / `Roster` / `ToolDecl` / `ServiceDecl` / `SecretDecl` / `Param` / `ParamType` 由本单元拥有，其它单元只经 `api` 引用。
- **读模型与写冲突**：`ModulesService` 持有版本化不可变快照（`roster` / `switches` / `state` / `trust` / `error`）；`FsModules` 目录、`Home` 的 `modules.yaml` / `modules-trust.yaml`、模块私有区配置目录经 `Watch` 窄过滤变化提示加周期对账兜底。状态 / 信任非法内容在稳定窗口内保留 last-good 静默，超窗发布 `modules_error` 并升版本，修复后自动清错并再升版本；错误期间写动作拒绝。所有写方法（启停 / 服务启停 / 信任 / 配置 / `control_resident` 的 enable·disable）带调用方读取时的 `expected_version`：写前直接读盘 + source stamp 校验，外部已变或 watcher 已吸收修改后旧视图保存都拒绝；写 / 配置成功才升版本，失败不动。`/api/state` 与 `/api/domain-state` 暴露同一快照的 `modules_version` / `modules_error` 与清单区段。
- 状态归属：模块清单、启停状态与安装信任由本单元持有；启停的用户覆盖在 `data/.home/` 的 `modules.yaml`，安装信任在 `data/.home/` 的 `modules-trust.yaml`，作者默认在 `module.yaml`。

## 依赖图位置（由源码的 `::api` 引用推导）
- 所属单元：`catalog`（`mechanism`）；本页的子业务同单元的 `packages` / `registry` / `secrets` 子业务直接调用，不经 `api`。
- 本子业务经 `::api` 用到：`kernel`（名字文法）
- 谁在用本子业务：`agentloop`、`catalog`（`packages` / `registry` / `secrets`）、`conversation`、`entry`、`maintenance`（`builds`）、`presentation`、`residents`、`runtime`、`system`、`tools`、`turn`（`env` / `turn`）、`turn_state`、`vm`、`session_ops`

## 改动本单元时必须同步

- `module.yaml` 契约 → [rules/specs/module.md](../../rules/specs/module.md)；`Param` / `ParamType` 被 `tools` 的 `ToolSchema` 消费。
- 清单扫描 / 校验与信任用例：`src/tests/modules.rs`；读模型与冲突用例：`src/tests/modules_model.rs`；扫描适配器的契约在 `src/tests/detail/modules.rs`。
- 信任契约（随包 / 第三方、版本绑定、撤销）→ [rules/specs/module.md](../../rules/specs/module.md)。
- 端口矩阵（`ModuleSource` / `ModuleStateStore` / `ModuleTrustStore`）→ [rules/testing/doubles.md](../../rules/testing/doubles.md) 三。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
