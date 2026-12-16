# registry（登记处）
> 定位：供应商 / 模型 / agent / 设置四份 yaml 的内存形态、解析链、写面与探测行为（值形态——agent、供应商、模型与思考档位——在 `pure` 的 [`registry_model`](../registry-model/README.md)）。
> 效力：规范｜核对：2026-11-28｜依据：`src/units/business/catalog/registry/api.rs`

## 管什么 / 不管什么
- 管：四份 yaml 的内存形态与用例、解析链（含思考强度目录与模型映射）、agent 登记处的写用例与代拟名单落地、密钥回显边界。
- 不管：不建通道（`llm` 的 `detail`）、不替用户选模型（用户选，登记处只解析）、不碰会话。

## 入站契约与状态归属
- 呈现层队列面：`api::RegistryOps`（登记 / 移除 / 设核心默认 / 探测 / 改设置）。
- 入站面：`api::Registry`（读 `&self`、写 `&mut self`；`probe_request_shape` 只读）。
- 状态住在协调业务的执行线程上，靠单线程命令队列互斥，不额外上锁。
- 出站端口 `SettingsStore` 只由 `service.rs` 持有。
- 落盘形态归本单元：`data/.home/` 下四份 yaml，读写与解析在 `src/units/business/catalog/registry/detail/yaml_settings.rs`。

## 依赖图位置（由源码的 `::api` 引用推导）
- 所属单元：`catalog`（`mechanism`）；本页的子业务同单元的 `modules` / `packages` / `secrets` 子业务直接调用，不经 `api`。
- 本子业务经 `::api` 用到：`catalog`（`modules`）、`exec_model`、`kernel`、`llm`、`permission`、`registry_model`、`workspace`
- 谁在用本子业务：`collab`、`conversation`（`slate`）、`entry`、`lifecycle`、`presentation`（`Faces.registry` 的 `RegistryOps`）、`runtime`、`turn`（`env` / `turn`）、`turn_state`、`session_ops`

## 一、工具调用探测（`--probe-tools`）
- 把"支不支持 function calling"变成事实，而不是靠猜：命令行跑 `solomni --probe-tools <模型 id>`。
- 适配层发两条最小请求对比：不带工具声明的、带工具声明的。
- 不带就失败 → 如实报"通道本身没打通"（不当成"不支持工具调用"）。
- 带工具声明被拒（附供应商原话）→ 判不支持，并把 `tools` 写回 `envelope`。
- 返回了工具调用 → 判支持，并把 `tools` 写回 `native`。
- 带了声明但这次没发起调用 → 判无法判定，只报事实、不改登记处（由用户决定填哪个）。
- 只有确凿的结论才会写回 `models.yaml`；无法判定时绝不替用户拍板。

## 二、发送形状探测（`--probe-shape`，动作 `probe_request_shape`）

- 探"发给供应商的请求形状，这家收不收、模型用不用得上"：命令行跑 `solomni --probe-shape <模型 id>`。
- 适配层把每种形状各发一次，**形状自带要带的 `tools` 声明**，判据分三组（`llm::api::ShapeCheck`）：
  - **回放历史**：基线是现在线上真在用的文本回放，其余是 `assistant` 带 `tool_calls` + `role=tool` 结果的可判定变体（正文空串 / null / 有正文 / 结果消息带 name）。第二判据 = 回答带回工具结果里的本次编号才算读懂（收了不等于看懂了）。
  - **声明可调用**：`declared-unused`（声明在 `tools` 里、这段历史从没调用过它）、`text-schema-decl`（**只在正文写 schema、不在 `tools` 里**）、`text-schema-decl-with-tool`（两者都给）。第二判据 = 响应里出现指向目标工具的**结构化** `tool_calls`；正文提到工具名不算。
  - **配对容忍**：`orphan-tool-msg`（`role=tool` 没有前置调用）、`assistant-toolcalls-unanswered`（带 `tool_calls` 却没有结果）。没有第二判据，只报端点收不收。
- 形状表与自检在 `src/units/business/llm/detail/protocol/openai.rs` 的 `probe_shapes`；判据实现与报告在 `src/units/business/llm/detail/http_probe.rs`。
- **结论按通道记名，不写成全局事实**（判据 `src/tests/detail/http.rs` 的 `shape_probe_scores_each_group_by_its_own_criterion`；取证命令 `solomni --probe-shape <模型 id>`）：配对类容忍度各家不同——已登记的 `dsv4.11017` 对不配对的历史照收不改，而 OpenAI / Anthropic / DeepSeek / Ollama 一侧的记录都是直接拒。
- 它不改登记处：只报事实，采不采用由人定。
- 界面上：模型登记里那两行按钮（测工具调用 / 测发送形状）走的就是这两个探测（动作 `probe_model_tools` / `probe_request_shape`），结论逐项显示。

## 三、保存闸门（原生形态）

- 原生形态的模型在**保存前**实测三件事：通道基线（不带 tools）、带 tools 的最小调用、**回放历史**那一组形状。
- 只有「明确支持 + 至少一种回放历史形状被接受」才落盘；明确不支持 / 无法判定 = **不保存**，只如实报原因，不静默降级成手写信封，也不引导用户改信封。声明类与配对类候选是取证用的，**顶替不了这道闸**——一条对悬挂调用照收的通道，未必收得下线上真会发的那份历史。
- 手写信封是用户显式选择：**不测试，直接保存**（通道是否可用由使用者自己负责）。
- 所有写入口（Web 模型表单、CLI、`upsert_model` 动作）都走同一道闸（`RegistryOps::upsert_model`），不各写一份。

## 四、写回与写面
- 探测写回只发生在 `--probe-tools`：`envelope` / `native` 都写回 `models.yaml` 的 `tools`；`--probe-shape` 永不写回。
- 写面（登记 / 移除 / 设核心默认 / 探测 / 改设置）以统一命令目录里的命令暴露（`systools/commands.yaml`），执行体在 `src/units/business/runtime/service/action.rs` 的 `execute_registry`。
- 这些命令默认不开放给 Agent（`open_commands` 缺省全部关闭；供应商与密钥是产品级资源），显式开放后才进入 Agent 工具面。
- 改一个写方法要同时改命令目录、执行体与前端调用点。
- 密钥回显边界：界面只呈现「供应商 id + 端点」与「模型 id + 展示名」，永不携带密钥；更新供应商时 `api_key` 留空 = 保留原值。

## 五、四份 yaml 的读写
- `data/.home/` 下四份文件分开读写：`load` 逐份读，缺哪份就用哪份的默认；`save` 会同时写四份。
- 设置状态与通道解析在 `src/units/business/catalog/registry/domain/providers.rs`（`AppSettings` / `SandboxSettings` / `Settings` 与 `resolve`）；沙箱设置只剩 `sandbox.machine.windows.write_acl` 的机器授权，执行环境与权限默认值都不在登记处。agent 与模型的值形态在 `pure` 的 `src/units/pure/registry_model/domain/agents.rs` 与 `src/units/pure/registry_model/domain/models.rs`，名单落地在 `src/units/business/catalog/registry/domain/picks.rs`；解析与写盘在 `src/units/business/catalog/registry/detail/yaml_settings.rs`。
- yaml 非法（解析失败）= 装配失败并指出是哪一份。
- 字段、默认值与拒收规则见 `REGISTRY_SPEC.md`。

## 改动本单元时必须同步
- `REGISTRY_SPEC.md` → 字段与拒收规则的唯一权威；`src/tests/registry.rs` → 用例。
- `systools/commands.yaml` + `src/units/business/runtime/service/action.rs` + `web` 的设置页 → 写方法三处同改。
- `docs/permission/README.md` → 权限与围栏语义；密钥永不进入提示词 / 转录 / 日志 / 模块工作区。

## 本目录
| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
