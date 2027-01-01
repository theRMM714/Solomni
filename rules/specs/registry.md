# 登记处契约（REGISTRY_SPEC）
> 定位：`data/.home/` 下四份 yaml 的格式与字段、缺字段与非法输入怎么办、密钥边界在哪；不回答实现与探测行为。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/catalog/registry/domain/providers.rs`

## 结构
```text
data/.home/
  providers.yaml   # 供应商通道：端点 + 密钥
  models.yaml      # 模型清单 + 核心默认模型
  agents.yaml      # 用户配置的具名 agent
  settings.yaml    # 基本设置（开关与默认档位）
```
- 登记处是产品级资源，不是模块资源；四份 yaml 都由用户经界面（终端或本地网页的设置）管理，落在 `data/.home/`——用户私有区、git 忽略。
- 四份文件分开读写：`load` 逐份读，缺哪份就用哪份的默认；`save` 会同时写四份。
- yaml 非法（解析失败）= 装配失败并指出是哪一份；核心只校验，不纠正，不静默兜底。
- 模块与工具只持 id 引用，永不接触通道与密钥（见 `rules/specs/module.md`「隐秘字段」）。
- 会话只记模型 id 引用；「模型 → 供应商」的绑定只对本产品可见。

## 一、文件与职责
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `providers.yaml` | 文件 | 否 | 空登记处 | 供应商通道：端点 + 密钥 |
| `models.yaml` | 文件 | 否 | 空登记处、无默认模型 | 模型清单 + 核心默认模型 |
| `agents.yaml` | 文件 | 否 | 空登记处 | 用户配置的具名 agent |
| `settings.yaml` | 文件 | 否 | 全部取默认值 | 基本设置（开关与默认档位） |
- 缺文件时按上表取默认；yaml 非法 = 装配失败并指出是哪一份。
- 写面（登记 / 移除 / 设核心默认 / 探测 / 改设置）以用户动作暴露，默认不开放给任何角色——供应商与密钥是产品级资源。

## 二、providers.yaml
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `<供应商 id>` | 映射 | 否 | 空 | 供应商 id → 通道 |
| `base_url` | 字符串 | 是 | - | 端点（非空） |
- 供应商 id 是模型引用它的键；`id` 与 `base_url` 不能为空。
- 通道密钥不在本文件：`api_key` 存加密密钥库；本文件出现 `api_key` 直接拒收（不静默忽略）。
- 更新供应商时 `api_key` 留空 = 保留原密钥（界面从不回显密钥）；没有旧值则报错。
- 删除供应商时若仍有模型引用它 = 拒绝并列出引用者，不静默级联删除；删除成功后清掉 vault 里的 `api_key`。

## 三、models.yaml
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `<模型 id>` | 映射 | 否 | 空 | 模型 id → 模型 |
| `name` | 字符串 | 是 | - | 展示名（给人看） |
| `api_model` | 字符串 | 是 | - | 发给供应商的实际模型串 |
| `provider` | 字符串 | 是 | - | 供应商 id，必须已存在 |
| `note` | 字符串 | 否 | 空 | 能力说明 |
| `tools` | 字符串 | 否 | `standard` | 工具调用形态；只认 `standard` / `shell-only` / `envelope` |
| `thinking.default` | 字符串 | 否 | 无 | 默认思考档；必须是 `thinking.levels` 里的一个 |
| `thinking.levels` | 映射 | 否 | 无 | 档位 → 请求体片段；键必须在 `settings.yaml` 的 `thinking.levels` 里 |
| `core` | 字符串 | 否 | 无 | 核心默认模型 id |
- `provider` 必须指向 `providers.yaml` 里的一个 id，否则拒绝新增。
- `tools` 是**该模型的工具调用形态**：`standard`（缺省）用供应商原生工具调用、完整工具面；`shell-only` 也只走原生槽位，但只声明 shell，其余工具经 CLI 工具门；`envelope` 让模型在正文里写 JSON 工具调用，核心解析。
- 三形态互斥：standard 不解析正文信封；shell-only 只声明 `shell`（不声明元工具与模块工具，其余能力经 CLI，文件读写经 shell / 命令行调 `solomni filetools`）；envelope 不声明原生工具。
- **standard / shell-only 的保存闸门**：保存前实测「通道基线 + 带 tools 的最小调用 + 实际发送形状」；只有明确支持且发送形状被接受才落盘。明确不支持 / 无法判定 = **不保存**。
- `envelope` 是用户的显式选择：**不测试，直接保存**；通道是否可用由使用者自己负责。
- `thinking` 是出站请求的思考强度映射：字符串值 = `{"reasoning_effort": 值}` 简写；对象值 = 原样合并；空对象 = 这一档不发任何字段。
- `models.yaml` 的 `thinking.levels` 片段不得覆盖协议字段（`model` / `messages` / `stream` / `stream_options` / `tools` / `tool_choice`），保存时拒收。
- 解析优先级：会话选的档 > 模型 `default`；两者都没有 = 不发；会话档在模型里没登记 = 下一次生成如实报错（不静默降级）。
- 默认四档 `off / low / high / max` 只是目录缺省；每家供应商的取值不同（DeepSeek 用 `reasoning_effort: none` 关，GLM 用 `thinking.type=disabled`），所以映射放在模型上而不是代码里。
- 删除模型时若它是核心默认模型 = 拒绝（先改默认再删）。
- `core` 未设定或解析失败 = 建会话 / 核心操作如实拒绝并指明缺什么（不回落假模型）。
- 探测（`--probe-tools`）与回放探测（`--probe-shape`）的行为、结论判定与写回规则见 `docs/registry/README.md`。

## 四、agents.yaml
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `<agent 名>` | 映射 | 否 | 空 | agent 名 → 存档 |
| `modules` | 字符串数组 | 否 | `[]` | 成员模块；可以为空（模块工具归模块，系统工具由 `tools` 单独声明） |
| `connections` | 字符串数组 | 否 | `[]` | 成员 MCP 连接 id 列表（必须已在 `mcp-connections.yaml` 登记；按成员暴露 `<连接>.<工具>`）；保序去重 |
| `tools` | 字符串数组 | 否 | `[]` | 用户加入的系统工具完整清单（id 必须来自 `commands.yaml` 的 `agent: true`）；空 = 不开放任何系统工具，**不继承**内置预设 |
| `model` | 字符串 | 否 | 无 | 默认模型；缺省 = 用核心默认 |
| `note` | 字符串 | 否 | 空 | 一句话说明（给人看） |
| `chara` | 字符串 | 否 | 空 | 人设 / 身份（给模型看，可多行） |
- agent 只是「用户编排选择的存档」，不是能力注册表——模块能力仍在 `modules/` 公地（见 `docs/philosophy.md`）；系统工具只能是 `commands.yaml` 已声明 `agent: true` 的产品命令；MCP 连接只能是 `mcp-connections.yaml` 已登记的连接 id。
- `connections` 是 agent 的成员连接清单（保存与拒收行为见 [registry](../../docs/registry/README.md)）：这些连接的工具按 `<连接>.<工具>` 进入该 agent 的工具面（只取连接已批准基线；与模块 id 冲突在登记连接时已拒绝，装配时也不覆盖模块）。连接被任何 agent 引用时禁止删除，错误列出引用者；保存时拒绝不存在的连接并列出可选连接。
- `tools` 没有缺省继承：用户加入什么，这个 agent 就有什么；零模块且 `tools: []` 的 agent 没有任何系统工具。内置 `standard` / `proxy` 预设才使用各自 `agents/presets.yaml` 的固定工具面。
- 人类内联临时 agent（`session_create` 的 `agents[].tools`）和它一样使用调用方给出的完整清单；agent 侧的 `create_session` 与 `multi_node` 临时 agent 固定为标准预设 + 自选模块，不接受工具清单。
- `note` 与 `chara` 是两件事：前者给人看（列表 / 推荐理由），后者进这个 agent 的身份提示词；`chara` 为空时不产生人设块。
- 建会话时把 agent 的组合（名字 / 模块 / 连接 / 模型 / 人设）取一份 copy 落进 `meta.yaml` 的 `agents`，工具面快照落在 `meta.spec.tools`；之后改登记处不影响已开会话，会话配置里改的也只是这份 copy。
- 同一个模块可以在一次工作里被多个 agent 共用（各自独立沙箱与调用）；每个 agent 的模块列表按出现顺序去重，`meta.modules` 是去重后的扁平清单。
- agent 名会成为会话内的沙箱目录名，校验比 id 严（见「六、名字与 id」）。

## 五、settings.yaml
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `streaming` | 布尔 | 否 | `true` | 流式传输：向供应商请求逐片返回 |
| `show_reasoning` | 布尔 | 否 | `true` | 思维链显示（界面上永远默认折叠、点击才展开） |
| `thinking.levels` | 数组 | 否 | `off / low / high / max` | 全局思考强度目录；标签顺序即界面顺序 |
| `sandbox.machine.windows.write_acl` | 布尔 | 否 | `false` | 是否允许 Windows 容器围栏写本机目录 ACL（首次启动会引导） |
| `qemu_path` | 字符串 | 否 | 空 | 虚拟机档 QEMU 可执行文件路径（绝对路径或相对安装根）；可在配置界面的「外部工具」登记，登记值优先，写空 = 清空登记、回到自动发现（项目内补齐 → PATH） |
| `virtiofsd_path` | 字符串 | 否 | 空 | 虚拟机档共享后端的外部程序路径；口径同 `qemu_path` |
| `smbd_path` | 字符串 | 否 | 空 | 虚拟机档 smb 共享档的 helper 路径；口径同 `qemu_path` |
| `max_guests` | 整数 | 否 | `2` | 虚拟机档同时最多几台 guest（0 = 不限制；每台固定 `-m 2048 -smp 2`） |
| `limits.outbound` | 整数 | 否 | `8` | 同时在飞的出站请求上限（0 = 不限制，最多 64） |
| `limits.outbound_background` | 整数 | 否 | `2` | 出站里后台车道最多占几个；交互可用满 `limits.outbound`（0 = 不限制，最多 64） |
| `limits.processes` | 整数 | 否 | `8` | 同时跑的一次性进程上限；后台车道最多占一半（至少 1）；长驻 daemon 不计（0 = 不限制，最多 64） |
| `limits.processes_per_owner` | 整数 | 否 | `4` | 单个 owner（租约 / agent / 用途）最多占几个进程名额（0 = 不限制，最多 64） |
| `limits.loopback` | 整数 | 否 | `16` | 回环同时在飞请求上限，超出直接 503 不排队（0 = 不限制，最多 256） |
| `storage.periodic_gc` | 布尔 | 否 | `true` | 启用全局周期回收；构建前 headroom 始终启用 |
| `storage.gc_interval_minutes` | 整数 | 否 | `15` | 全局自动回收间隔（分钟，至少 15） |
| `storage.cache_cap_gib` | 整数 | 否 | `20` | 可回收缓存总预算（GiB）；0 = 按磁盘 10%，夹 10–50 GiB |
| `storage.cache_keep_days` | 整数 | 否 | `30` | 超过多久未使用可回收（天）；0 = 不按龄 |
| `storage.build_volume_gib` | 整数 | 否 | `16` | 新构建缓存卷的虚拟大小（GiB）；现有卷不自动缩 |
| `storage.min_free_gib` | 整数 | 否 | `2` | 宿主剩余低于它先回收；回收后仍低才拒绝构建 |
| `storage.log_keep_days` | 整数 | 否 | `14` | 自动回收的日志保留天数（另保留最近 50 份） |
| `llm_timeout_secs` | 整数 | 否 | `300` | 单次模型调用的总预算（秒），全局通用 |
| `compact_at_percent` | 整数 | 否 | `70` | 上下文用到模型窗口的百分之多少就自动压一次（0 = 关） |
| `compact_keep_percent` | 整数 | 否 | `15` | 压缩时至少保留最近多少内容（占模型窗口 %；0 = 只留摘要） |
| `compact_model` | 字符串 | 否 | 空 | 压缩用模型 id；空 = 会话同模型 |
| `context_docs` | 字符串数组 | 否 | `CLAUDE.md`、`AGENTS.md` | 约定文档名单：新建会话时默认注入哪些仓库文档（工作根下的相对路径，斜杠分隔） |
| `lang` | 字符串 | 否 | `zh-CN` | 界面语言（回执说明渲染给**人**看用哪种语言）；必须是 `locales/` 里登记过的标签，模型通道固定源语言 |
- 三个 `*_path` 的位置解析只有一处：设置登记 > 项目内补齐 > PATH；清空 = 恢复自动发现，不重启即生效。
- `thinking.levels` 是全局思考等级标签目录：默认四档，用户可追加任意标签（例如 `xhigh`、`高`、`极高 档`）；标签可以任意字符，但不能为空、不能有首尾空白或控制字符，不能重复。
- 删掉仍被模型 `thinking.levels` 引用的档位 = 拒绝并列出模型；模型默认档不在新目录里 = 同样拒绝。
- 会话里切档是会话级事实（写在 `data/session/` 下那张 `meta.yaml` 的 `thinking`，工作根持有、子会话共享）；状态栏与配置页只列这组模型都登记了的档，没选过档时直接显示共同默认档（见 `docs/session/session-model.md`）。
- `limits` 是**本机并发准入**的五项配额，只管在飞数量，不做带宽整形或速率限制：出站请求与一次性进程满则排队（最多 64 个等待者、最多 60 秒，可取消），后台份额不得挤掉交互（进程的后台份额取 `processes` 的一半，至少 1）；回环满直接 503；长驻进程（QEMU / 共享守护）不占进程配额。`0` = 不限制；`outbound_background` 不得大于 `outbound`，`processes_per_owner` 不得大于 `processes`（总量为 0 时各自独立）；保存后不重启即生效（见 `docs/architecture/io.md` 的「并发准入」）。
- `storage` 只约束可回收缓存（构建缓存卷 / 下载缓存 / 过期可写层 / 日志），不约束会话、虚拟根、模块产物；到上限先回收一次，不拒绝构建；只有宿主剩余低于 `min_free_gib` 且回收后仍低才拒绝；字段范围保存时校验。
- `periodic_gc=false` 只关闭全局周期回收，构建前 headroom 始终保留；`gc_interval_minutes` 控制全局周期回收，默认且最小 15 分钟，改设置最多 30 秒生效、不重启。
- `compact_at_percent` / `compact_keep_percent` 都按模型窗口算：前者是自动压缩阈值（0 = 关），后者是压缩时至少保留的最近内容（0 = 只留摘要）；压缩只改"发给模型什么"，转录完整保留；压缩记录本身是一条带 `kind = compacted` 的转录行，删除 / 留档 / 恢复走普通行操作；本轮新注入的用户消息 / 派发任务不会被压进摘要（见 `docs/session/session-model.md`）。
- `compact_model` 是全局压缩用模型：空 = 与会话同模型；非空要在 `models.yaml` 里已登记；它只在压缩触发时解析（不按回合、不刷新会话）；被它引用的模型不能直接删除。
- `context_docs` 只是**新建会话时的缺省名单**：建会话时把它 copy 进工作根 `meta.yaml` 的 `context_docs`（与 agent 快照同一惯例），之后改这里不影响已开会话。条目写法保存与加载都校验：必须是工作根下的相对路径，不得为绝对路径、带盘符、含反斜杠、含 `.` / `..` 组件、带首尾空白或重复，最多 16 条；空名单 = 这个工作区不注入约定文档（注入与变更回执的行为见 `docs/session/session-model.md`）。
- 执行环境（沙箱策略）是**会话级事实**，不是全局设置：创建会话时必选 `host` / `none` / `vm` 之一，声明与解析结果落在 `meta.yaml` 的 `sandbox` / `facts` / `access`；子会话继承父会话，不能自选。
- 本机只保留机器级授权：`sandbox.machine.windows.write_acl` 决定 Windows 能否写目录 ACL；没有全局网络开关、强制等级、降级询问、主机只读根或全局黑白名单。每条会话要什么由所选策略声明的能力与 `AccessPlan` 决定。
- `settings.yaml` 用 `deny_unknown_fields`：旧键（`default_sandbox`、`sandbox.policy.network`、`sandbox.defaults`、`sandbox.scope` 等）会让加载报 `settings.yaml 配置非法`；项目不保留迁移层。
- 权限语义只有一份权威：`docs/permission/README.md`。
- 首次启动（`data/.home/` 下还没有 `settings.yaml`）在 Windows 上先问一次是否授权 `windows.write_acl`：选是就写盘并立即生效（机器级预授在后台补齐，不整体重启）；选否不写任何设置。这样默认不写本机权限项。
- `sandbox.machine.windows.write_acl` 可被环境变量 `SOLOMNI_FENCE_WRITE=1/0` 临时覆盖（优先级高于设置，启动报告与工具进程用同一个值）；它只影响 Windows 的目录 ACL；环境变量生效时不再做首次授权引导。
- `llm_timeout_secs` 是单次模型调用的总预算，全局通用：连接之外，等响应头 / 读响应体 / 整体都用它；非流式下供应商要等整段生成完才发响应头，单独设一个小的「头超时」会把几十秒的正常长回复误判成不通；预算用尽 = 中断这一轮并如实告知（用户可以点「继续」重试），不是把会话作废。
- 模型调用次数没有上限：工具循环跑到模型不再发起调用为止，用户随时可以点「停止」。

## 六、名字与 id
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `<供应商 id>` | 字符串 | 是 | - | 登记处内的映射键，非空且唯一 |
| `<模型 id>` | 字符串 | 是 | - | 登记处内的映射键，非空且唯一 |
| `<agent 名>` | 字符串 | 是 | - | 会变成目录名，校验更严（见下） |
- 供应商 id / 模型 id：登记处内的映射键，非空且唯一（yaml 映射天然保证唯一）。
- agent 名会变成目录名，因此校验更严：非空、首尾无空白、不含 `\ / : * ? " < > |` 与控制字符、不是 `.` 与 `..`、不是 Windows 保留名（`CON` / `PRN` / `AUX` / `NUL` / `COM1..9` / `LPT1..9`）。
- 同一工作内 agent 重名 = 核心自动追加 `-2`、`-3`（用户不改名时的兜底），并先让用户裁决是否改名。

## 示例
- `providers.yaml` 与 `models.yaml` 的最小可用组合：
```yaml
# providers.yaml
providers:
  main:
    base_url: https://api.example.com/v1
    api_key: sk-...
```
```yaml
# models.yaml
models:
  fast:
    name: 快速模型
    api_model: example-fast
    provider: main
    tools: standard
    thinking:
      default: low
      levels:
        off:  { thinking: { type: disabled } }   # 对象 = 原样合并进请求体
        low:  low                                # 字符串 = {"reasoning_effort": 值} 简写
core: fast
```
- `agents.yaml` 的一个条目：
```yaml
agents:
  researcher:
    modules: [research]
    connections: [remote]
    tools: [shell, filetools_read, filetools_write]
    model: fast
    note: 资料整理
    chara: |-
      严谨的资料整理者：先核实，再下结论。
```

## 校验与拒收
- `providers.yaml`：`<供应商 id>`、`base_url` 不能为空；出现 `api_key` 直接拒收；更新时 `api_key` 留空且 vault 里没有旧值 = 报错；删除仍被模型引用的供应商 = 拒绝并列出引用者，删除后清 vault key。
- `models.yaml`：`name` / `api_model` / `provider` 必填；`provider` 不指向已存在的供应商 = 拒绝新增；`tools` 不是 `standard` / `shell-only` / `envelope` = 拒收；原生形态保存前实测不通过 = 拒绝新增 / 更新；`thinking` 片段覆盖协议字段 = 保存时拒收；删除核心默认模型 = 拒绝；`core` 未设定或解析失败 = 建会话 / 核心操作如实拒绝。
- `agents.yaml`：agent 名不满足「六、名字与 id」的校验 = 拒收；`tools` 中出现未声明 `agent: true` 的 id = 拒绝（错误列出可选目录）；`connections` 中出现未登记连接 id = 拒绝（错误列出可选连接）；同一工作内重名按兜底规则处理。
- `settings.yaml`：`thinking.levels` 的标签为空、有首尾空白 / 控制字符或重复 = 拒收；删掉仍被引用的档位、模型默认档不在目录里 = 拒绝；拼错键 / 未知键 / 类型不符 = 启动即报 `settings.yaml 配置非法`；`storage` 与 `limits` 字段范围、组合非法（后台份额超总量、单 owner 预算超总量）保存与加载都校验。
- 密钥边界：通道密钥与模块隐秘字段统一存在加密 `secrets.vault`；通道密钥只在核心出站调用里用，永不进入提示词、转录、日志、模块工作区。
- 密钥边界：模块隐秘字段由核心按模块作用域经环境变量注入该模块自己的工具 / 服务进程——值不进提示词、转录、日志、模块工作区与命令行；字段的声明与注入名在 `module.yaml` 的 `secrets:`。
- 密钥边界：界面与报告只呈现「供应商 id + 端点」与「模型 id + 展示名」，永不携带密钥。
- 密钥边界：出站错误信息经脱敏后才出适配层；日志与转录里出现的永远是 id，不是密钥。
- 核心只校验，不纠正：解析失败 = 如实报错（装配失败），不静默兜底。

## 路由
- 探测 / 回放探测的行为、结论判定与写回 → `docs/registry/README.md`
- 模块如何声明隐秘字段 → `rules/specs/module.md`
- 会话怎么记模型、思考档与压缩 → `docs/session/session-model.md`
- 沙箱、权限档位与围栏语义 → `docs/permission/README.md`
- 构建缓存与存储回收 → `docs/builds/README.md`、`docs/storage/README.md`
- 虚拟机档的依赖路径登记与就绪检测 → `docs/vm/README.md`
- 分层与依赖方向 → `docs/architecture.md`
