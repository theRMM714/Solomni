# 系统工具、agent 预设与工具面（SYSTOOL）

> 定位：系统侧契约的门户：系统工具是什么、这一轮谁能用哪些、准不准用、要改时读哪一份。
> 效力：索引｜核对：2026-11-24

## 真相源

| 要找什么 | 读哪一份 |
| --- | --- |
| 一条动作**是什么**：id / 说明 / 参数契约 / 能否并发；按文件域 / 共享区版本化工作区 / 登记处动作 / 会话动作 / 代理工具 / 多节点工具分段（**谁能拿到它不在这张表里**，由会话模式的固定工具组、工作台策略、模块与创建者注入决定） | `各单元的 commands.yaml` |
| 系统工具与模块工具的分别：**系统工具**由核心实现（声明在上表的工具总表），**模块工具**由模块自己的外部命令实现；模块工具是动态动作（`module.<模块id>.<工具名>`），清单来自各模块 | `modules/*/module.yaml`；[rules/specs/module.md](../rules/specs/module.md) |
| 工作区布局**固定占用的目录名**（agent 实例名不得占用） | `src/units/business/workspace/api.rs`、`src/units/business/conversation/session/api.rs` 的保留名函数 |
| 一个**内置 agent 预设**的 id、显示名、人设 `chara` 与固定工具面 `tools`；用户 agent 保存自己的 `tools` 完整清单（来自 `commands.yaml` 的 `agent: true`，不继承基座） | `agents/presets.yaml`、`data/.home/agents.yaml` |
| 面里有的工具**这一刻准不准用** | 授权端口 `src/units/business/agentloop/domain/policy.rs`（默认实现只看这一席的放行面） |
| agent 能建哪些会话、为什么不能改内置预设 | 只按 agent 名字解析（`src/units/business/session_ops/service/create.rs`）；内置预设只读，agent 的 `create_session` 只接受内联临时 agent |
| 一条会话的工具面**为什么是这些 id**（每个来源交了哪些、声明面与放行面的差、每个 id 的授权判定与理由、面里的孤儿 id） | `explain_tools` 动作（只给 user）与 `src/units/business/agentloop/domain/explain.rs`；CLI `session explain-tools <会话>` |
| 已确认但尚未实施的系统工具与验收条件，**不限 agent 预设**（非当前工具表、非测试缺口账） | [systool_gaps.yaml](systool_gaps.yaml) |
| 系统工具总表自身不自洽为什么硬失败 | `SystemTools::problems()`，由 `src/tests/detail/prompt.rs` 锁死 |

## 读哪一份

| 要找什么 | 读哪一份 |
| --- | --- |
| 工具面怎么合成、每回合给谁、越权怎么判 | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) 的「可用工具面」「越权校验」 |
| 核心操作为什么必须走工具调用、载荷形状 | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) 的「核心操作必须走工具调用」 |
| 提示词按工具面事实怎么分配 | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) 的「提示词按工具面事实与模块分配」 |
| 路径模型（占位符 → 本环境写法、提示词路径规则、编码、`@` 引用） | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) 的「路径模型」 |
| 文件工具（`solomni filetools`）的命令、版本契约与边界 | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) 的「文件工具」；帮助与参数唯一来源是 `src/units/business/filetools/commands.yaml`（统一命令目录投影） |
| 节点回报的语义（`submit_report`） | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) 的「可用工具面」 |
| 围栏与能力等级（守门进程、平台后端、降级） | [docs/architecture.md](architecture.md) 的「跨平台机制」 |
| 围栏落点判据、真机验收与探针 | [docs/kernel/README.md](kernel/README.md) 的「围栏落点：必要与可选」；探针见 [rules/testing.md](../rules/testing.md) |
| 模块工具怎么声明 | [rules/specs/module.md](../rules/specs/module.md) |

## 联动

| 要找什么 | 读哪一份 |
| --- | --- |
| 工具与工具面的**细则** | [docs/agentloop/tools-and-roles.md](agentloop/tools-and-roles.md) |
| 模块侧契约 | [rules/specs/module.md](../rules/specs/module.md) |
| 会话、围栏与并发模型 | [docs/architecture.md](architecture.md) |
| 产品行为（agent 预设 / multi_node 派节点 / 验收） | [docs/product.md](product.md) |

## 改动时必须同步

- `各单元的 commands.yaml` → 加 / 改一个系统工具：唯一真相在这里；同次用 `human` / `agent` / `engine` 声明使用面（`agent: true` 进入用户 agent 可选目录，`engine: true` 仅由工作台策略或引擎注入），补实现与测试
- 保留目录名 → 改 `src/units/business/workspace/api.rs` / `src/units/business/conversation/session/api.rs` 的保留名函数：同次同步落盘布局文档 [docs/session/session-model.md](session/session-model.md)
- `agents/presets.yaml` → 改内置预设的 `tools` / `chara`：同次同步 `prompts/shared/mechanisms.yaml` 的 `when.has_tool` 与 [docs/session/session-model.md](session/session-model.md)
- `docs/agentloop/tools-and-roles.md` → 改路径模型 / 围栏口径：同次同步 [docs/architecture.md](architecture.md)
- `src/tests/detail/prompt.rs` → 系统工具表与机制册的类型引用是否在册由只读测试锁死，改表后保持它通过