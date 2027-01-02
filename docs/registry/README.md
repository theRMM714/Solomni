# registry（登记处）
> 定位：供应商 / 模型 / agent / 设置四份 yaml 的内存形态、解析链、写面与探测行为（值形态——agent、供应商、模型与思考档位——在 `pure` 的 [`registry_model`](../registry-model/README.md)）。
> 效力：规范｜核对：2026-12-29｜依据：`src/units/business/catalog/registry/api.rs`

## 管什么 / 不管什么
- 管：四份 yaml 的内存形态与用例、解析链（含思考强度目录与模型映射）、agent 登记处的写用例与代拟名单落地、密钥回显边界。
- 不管：不建通道（`llm` 的 `detail`）、不替用户选模型（用户选，登记处只解析）、不碰会话。

## 入站契约与状态归属
- 呈现层队列面：`api::RegistryOps`（登记 / 移除 / 设核心默认 / 探测 / 改设置）。
- 入站面：`api::Registry`（读 `&self`、写 `&mut self`；`probe_request_shape` 只读）。
- 状态住在协调业务的执行线程上，靠单线程命令队列互斥，不额外上锁。
- 出站端口 `SettingsStore` 只由 `service.rs` 持有。
- 落盘形态归本单元：`data/.home/` 下四份 yaml，读写与解析在 `src/units/business/catalog/registry/detail/yaml_settings.rs`。
- **读模型与写冲突**：`RegistryModel`（`src/units/business/catalog/registry/service/registry_model.rs`）持有版本化不可变快照（四份 yaml 同一版本 / `error`）；`Watch` 窄过滤四份 yaml 加周期兜底，外部合法变更升版本并让 UI 获知。非法 / 半写内容在稳定窗口内保留 last-good 静默，超窗发布 last-good + `registry_error` 并升版本，修复后自动清错并再升版本；错误期间所有登记处写动作拒绝。`Registry` / `RegistryOps` / 命令动作 / CLI 写入口全部带调用方读取时的 `expected_version`：写前直接权威读盘并比对当前快照版本，外部已变或 watcher 已吸收外部修改后旧表单保存都返回可区分的冲突错误，不自动覆盖 / 合并；写成功才发布并升版本。`/api/state` 与 `/api/domain-state` 的 `providers/models/core/agents/agent_tools/settings/version/error` 来自同一快照。前端在表单 / 卡片打开时保存基线版本，冲突提供明确「刷新并重试」，错误态显示并停写。

## 依赖图位置（由源码的 `::api` 引用推导）
- 所属单元：`catalog`（`mechanism`）；本页的子业务同单元的 `modules` / `packages` / `secrets` 子业务直接调用，不经 `api`。
- 本子业务经 `::api` 用到：`catalog`（`modules`）、`exec_model`、`kernel`、`llm`、`permission`、`registry_model`、`workspace`
- 谁在用本子业务：`conversation`、`entry`、`lifecycle`、`presentation`（`Faces.registry` 的 `RegistryOps`）、`runtime`、`turn`（`env` / `turn`）、`turn_state`、`session_ops`

## 一、工具调用探测（`--probe-tools`）
- 把"支不支持 function calling"变成事实：命令行跑 `solomni --probe-tools <模型 id>`，适配层实测通道并如实报结论（支持 / 不支持 / 无法判定，`llm::api::ProbeOutcome`）。
- 写回只发生在一格：显式选了信封（`envelope`）但实测支持原生 → 把 `tools` 升级为 `standard` 并落盘（`src/units/business/catalog/registry/service.rs` 的 `probe_model_tools`）；`standard` / `shell-only` 不被探测改写，不支持或无法判定只报事实、不改登记处，绝不替用户拍板。

## 二、发送形状探测（`--probe-shape`，动作 `probe_request_shape`）

- 探"发给供应商的请求形状，这家收不收"：命令行跑 `solomni --probe-shape <模型 id>`；形状表与自检在 `src/units/business/llm/detail/protocol/openai.rs` 的 `probe_shapes`，判据实现与报告在 `src/units/business/llm/detail/http_probe.rs`（判据分组 `llm::api::ShapeCheck`）。
- **结论按通道记名，不写成全局事实**（判据 `src/tests/detail/http.rs` 的 `shape_probe_scores_each_group_by_its_own_criterion`）；不改登记处，只报事实，采不采用由人定。
- 界面上：模型登记里那两行按钮（测工具调用 / 测发送形状）走的就是这两个探测（动作 `probe_model_tools` / `probe_request_shape`），结论逐项显示。

## 三、保存闸门（标准形态）

- 标准形态（`standard` / `shell-only`）的模型在**保存前**必须实测：通道支持原生工具调用 + 至少一种**回放历史**形状被接受，才落盘；不支持或无法判定 = **不保存**，如实报原因，不静默降级成手写信封（`src/units/business/catalog/registry/service.rs` 的 `save_model`）。
- 手写信封（`envelope`）是用户显式选择：**不测试，直接保存**（通道是否可用由使用者自己负责）。
- 所有写入口（Web 模型表单、CLI、`upsert_model` 动作）都走同一道闸（`RegistryOps::upsert_model`），不各写一份。

## 四、写回与写面
- 探测写回只发生在 `--probe-tools` 的「信封升级标准」一格（见「一」）；`--probe-shape` 永不写回。
- 写面（登记 / 移除 / 设核心默认 / 探测 / 改设置）以统一命令目录里的命令暴露（`各单元的 commands.yaml`），执行体在 `src/units/business/runtime/service/action.rs` 的 `execute_registry`。
- 这些命令不在任何会话模式固定工具组或工作台策略工具组里，普通 Agent 工具面不含它们；只有会话声明显式把对应 id 纳入工具组时才会进面。
- 改一个写方法要同时改命令目录、执行体与前端调用点。
- 密钥回显边界：界面只呈现「供应商 id + 端点」与「模型 id + 展示名」，永不携带密钥；更新供应商时 `api_key` 留空 = 保留原值。
- agent 写面：`save_agent` 校验模块存在性、系统工具合法性，以及 `connections` 成员都必须已在连接登记处登记（错误列出可选连接）；`AgentView` / `AgentMeta` 快照保留 `connections`，内置预设的 `connections` 为空。运行时写动作从 `residents::connections()` 取可选连接清单再交给这一处校验。

## 五、四份 yaml 的读写
- `data/.home/` 下四份文件分开读写：`load` 逐份读，缺哪份就用哪份的默认；`save` 会同时写四份。
- 设置状态与通道解析在 `src/units/business/catalog/registry/domain/providers.rs`（`AppSettings` / `SandboxSettings` / `Settings` 与 `resolve`）；沙箱设置只剩 `sandbox.machine.windows.write_acl` 的机器授权，执行环境与权限默认值都不在登记处。agent 与模型的值形态在 `pure` 的 `src/units/pure/registry_model/domain/agents.rs` 与 `src/units/pure/registry_model/domain/models.rs`，名单落地在 `src/units/business/catalog/registry/domain/picks.rs`；解析与写盘在 `src/units/business/catalog/registry/detail/yaml_settings.rs`。
- yaml 非法（解析失败）= 装配失败并指出是哪一份。
- 字段、默认值与拒收规则见 `rules/specs/registry.md`。

## 六、读模型与写冲突
- 读侧统一走 `Registry::state_view` / `RegistryOps::state`（同一 `version` / `error` / 四份数据）；服务不再每读重载。
- 写侧 `expected_version` 缺失直接拒绝；冲突文案与普通校验错误不同（含“请刷新后重试”），前端按冲突显示刷新重试动作。

## 改动本单元时必须同步
- `rules/specs/registry.md` → 字段与拒收规则的唯一权威；`src/tests/registry.rs` → 用例。
- `各单元的 commands.yaml` + `src/units/business/runtime/service/action.rs` + `web` 的设置页 → 写方法三处同改。
- `docs/permission/README.md` → 权限与围栏语义；密钥永不进入提示词 / 转录 / 日志 / 模块工作区。

## 本目录
| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
