# 系统工具、会话类型与工具面（SYSTOOL）

> 定位：系统侧契约的门户：系统工具是什么、这一轮谁能用哪些、准不准用、要改时读哪一份。
> 效力：索引｜核对：2026-11-24

## 真相源

| 要找什么 | 读哪一份 |
| --- | --- |
| 一条动作**是什么**：id / 说明 / 参数契约 / 能否并发；按文件域 / 共享区版本化工作区 / 登记处动作 / 会话动作 / 代理工具 / 多节点工具分段（**谁能拿到它不在这张表里**，由会话模式的固定工具组、工作台策略、模块与创建者注入决定） | `各单元的 commands.yaml` |
| 系统工具与模块工具的分别：**系统工具**由核心实现（声明在上表的工具总表），**模块工具**由模块自己的外部命令实现；模块工具是动态动作（`module.<模块id>.<工具名>`），清单来自各模块 | `modules/*/module.yaml`；[rules/specs/module.md](../rules/specs/module.md) |
| 工作区布局**固定占用的目录名**（agent 实例名不得占用） | `systools/names.yaml` |
| 一个**会话类型**的 id、显示名、是否整块交给核心（`auto`）、agent 能不能建它（`agent_visible`）与固定的核心工具组 `tools` | `systools/profiles.yaml` |
| 面里有的工具**这一刻准不准用** | 授权端口 `src/units/business/agentloop/domain/policy.rs`（默认实现只看这一席的放行面） |
| 表里没有的会话类型为什么建不出来、agent 能建哪些类型 | 形状只由类型表定（`src/units/business/session_ops/service/create.rs`）；agent 只看 `agent_visible`（`catalog_agents` 的 `scope=types` 也照此过滤） |
| 一条会话的工具面**为什么是这些 id**（每个来源交了哪些、声明面与放行面的差、每个 id 的授权判定与理由、面里的孤儿 id） | `explain_tools` 动作（只给 user）与 `src/units/business/agentloop/domain/explain.rs`；CLI `session explain-tools <会话>` |
| 已确认但尚未实施的系统工具与验收条件，**不限会话类型**（非当前工具表、非测试缺口账） | [systool_gaps.yaml](systool_gaps.yaml) |
| 系统工具总表自身不自洽为什么硬失败 | `SystemTools::problems()`，由 `src/tests/detail/prompt.rs` 锁死 |

## 读哪一份

| 要找什么 | 读哪一份 |
| --- | --- |
| 工具面怎么合成、每回合给谁、越权怎么判 | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) 的「可用工具面」「越权校验」 |
| 核心操作为什么必须走工具调用、载荷形状 | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) 的「核心操作必须走工具调用」 |
| 提示词按会话类型怎么分配 | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) 的「提示词按会话类型分配」 |
| 路径模型（占位符 → 本环境写法、提示词路径规则、编码、`@` 引用） | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) 的「路径模型」 |
| 文件工具（`solomni filetools`）的命令、版本契约与边界 | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) 的「文件工具」；帮助与参数唯一来源是 `src/units/business/filetools/commands.yaml`（统一命令目录投影） |
| 节点回报的语义（`submit_report`） | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) 的「可用工具面」 |
| 围栏与能力等级（守门进程、平台后端、降级） | [docs/architecture.md](architecture.md) 的「跨平台机制」 |
| 围栏落点判据、真机验收与探针 | [docs/kernel/README.md](kernel/README.md) 的「围栏落点：必要与可选」；探针见 [rules/testing.md](../rules/testing.md) |
| 模块工具怎么声明 | [rules/specs/module.md](../rules/specs/module.md) |

## 联动

| 要找什么 | 读哪一份 |
| --- | --- |
| 工具与工具面的**细则** | [docs/tools/tools-and-roles.md](tools/tools-and-roles.md) |
| 模块侧契约 | [rules/specs/module.md](../rules/specs/module.md) |
| 会话、围栏与并发模型 | [docs/architecture.md](architecture.md) |
| 产品行为（会话类型 / multi_node 派节点 / 验收） | [docs/product.md](product.md) |

## 改动时必须同步

- `各单元的 commands.yaml` → 加 / 改一个系统工具：唯一真相在这里，同次补实现，把它放进会话类型 `tools`（固定工具组）或创建者注入，并补测试
- `systools/names.yaml` → 加 / 改保留目录名：同次同步落盘布局文档 [docs/session/session-model.md](session/session-model.md)
- `systools/profiles.yaml` → 改会话类型的 `tools` / `auto` / `agent_visible`：同次同步 `prompts/shared/mechanisms.yaml` 的 `kinds`（会话类型 id 必须对得上）与 [docs/session/session-model.md](session/session-model.md)
- `docs/tools/tools-and-roles.md` → 改路径模型 / 围栏口径：同次同步 [docs/architecture.md](architecture.md)
- `src/tests/detail/prompt.rs` → 系统工具表与机制册的类型引用是否在册由只读测试锁死，改表后保持它通过
