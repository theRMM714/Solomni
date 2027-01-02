<!-- docs-template: spec -->
# 端口：只画在 IO 与可替换点上
> 定位：端口的唯一权威：什么该是端口、有哪些端口、谁是持有者。
> 效力：规范｜核对：2026-12-28｜依据：`crates/kernel/src/kernel/ports.rs`、各单元 `ports.rs`

## 适用与判据
- 新增或改造端口前读本文；判据只有一条：**这里有 IO，或者这里有可替换的实现**（`tests/gates/structure/capability.js`）。

## 一、判据与归属
- 端口 = 各单元 `ports.rs` 与 `crates/kernel/src/kernel/ports.rs` 里的 trait（`Chat` 的定义在 `src/units/business/llm/api.rs`、`ProxyHost` 的定义在 `src/units/business/proxy/api.rs`，因为它们同时是能力的入站面）。
- 纯逻辑（信封解析、引擎循环、多节点状态派生、提示词渲染）**刻意不抽象**：不是 IO、没有可替换实现，就不加 trait。
- 端口只有一个持有者：**定义它的那个单元的 `service.rs`**（R12）。**例外**：`kernel` 的机制端口（`Log` / `HostProbe` / `ToolHandler` / `AskUser` / `ProcessRunner` / `FenceHost` / `FenceGate` / `UserPath` / `PathCodec` / `SessionHost`）全项目共享；`TurnHost` 由 `turn` 声明（`src/units/business/turn/turn/api.rs`）、由 `runtime` 实现（`src/units/business/runtime/service/handle.rs`）——业务声明它需要宿主代做什么，最顶层（`runtime`）来实现。
- 新增端口前先问一句：**这是 IO 或可替换点吗**？不是就别加 trait（`tests/gates/structure/capability.js`）。
- **IO 原语不画端口**：出站网络（TLS 装配与出站策略）、入站回环服务、回环 TCP、进程环境、本机时间、长驻子进程与文件/目录变更提示各只有一份实现，落在 `crates/kernel/src/kernel/detail/io/`（`net/`、`env.rs` 与 `watch.rs`）、`crates/kernel/src/kernel/detail/clock.rs` 与 `crates/kernel/src/kernel/detail/procs/`，单元经 `kernel::api::net` / `kernel::api::env` / `kernel::api::clock` / `kernel::api::process` / `kernel::api::watch` 直接取用；加 trait 只多一层转发，平台差异由后端文件（`io/net/backend/{unix,windows}.rs`、`procs/{unix,windows}.rs`）吃掉，也不做成端口。
- 反过来，`ProcessRunner` 与 `SessionHost` **仍是端口**：它们包的是围栏安装、trace、按行协议这些业务语义，不是 syscall 面；`spawn` 起的是单元的自主长驻子进程，不经围栏，两者的边界见 [../kernel/README.md](../kernel/README.md)。
- 端口的输入、输出、错误、取消、超时、重复调用与资源清理语义是**架构契约**：生产适配器与测试替身遵守同一份（R3、R11）。

## 二、端口清单
- 下表只记「有哪些端口、各自承诺什么」；谁实现它、落在哪个 `detail/`，由各单元 `docs/<单元>/unit-map.md` 给。

| 端口 | 职责 |
| --- | --- |
| `Chat` | 一次模型会话：收消息列表（可带工具声明）回 `Completion`（正文 + 结束原因 + 原生工具调用）；`on` 逐片回调，返回 `false` 即要求中止 |
| `ChatGateway` | 按**已解析**的通道建会话（核心 / 成员）；**不选择**模型、不回落假模型；探测一条通道支不支持原生工具调用 |
| `ModelCatalog` | 按端点与密钥列出一条通道当前可用的模型名 |
| `Home` | `data/.home` 的入站面：按 `Doc` 读原样文本（不存在 = `None`）、整份原子写、私密文档收紧权限；文档形态与解码不在这里 |
| `HomeFiles` | 登记处的文件机制：按文件名读、原子写（临时文件 + rename）、可选私密权限；只由 `home` 的 service 持有 |
| `SettingsStore` | 登记处持久化（providers / models / settings / agents 四个 yaml；文件机制走 `Home`） |
| `Sessions` | 会话盘（`data/session`）的入站面：会话根（只交给组合根构造转录适配器；工作区那块盘走 `layout::workspaces`）；内部布局不在这里 |
| `ModuleSource` | 模块清单来源（扫描安装根的 `modules/`；私有区落点问 `Content`，不在源码树里建） |
| `Content` | `data/modules`（模块私有区）与 `data/runtimes` 的入站面：落点、私有区的确保存在、运行包根；清理解释不在这里 |
| `ContentInstall` | 运行包的磁盘文件面：`slots` 扫 `<id>/<version>` 槽位；`lock_install` 跨进程锁；`stage` / `discard_stage` / `commit_stage` 暂存与原子换入；`remove_slot` 先改名再删 |
| `ContentFs` | 内容盘的文件机制：目录/文件原语、树 sha256 与统计、归档解包、锁；只由 `content` 的 service 持有（写盘一律走 `kernel::api::fs`） |
| `Assets` | 随包只读内容（`prompts/`、`agents/`）的入站面：按 `Doc` 读文本、枚举提示词册（按路径排序）；文档形态与解码不在这里 |
| `AssetFiles` | 随包内容的文件机制：按路径读全文、递归收 `.yaml`（不跟符号链接）；只由 `assets` 的 service 持有 |
| `ModuleStateStore` | 模块与服务的启停覆盖落盘（`data/.home/modules.yaml`） |
| `ModuleTrustStore` | 第三方模块的安装信任落盘（`data/.home/modules-trust.yaml`）：随包名单之外的模块按 id + 版本记录；只由 `modules` 的 service 持有 |
| `PackageSource` | 运行包库来源（扫描依赖文件夹 `data/runtimes/`） |
| `SourceDigest` | 模块源指纹：构建命令、构建期能力、网络开关与全部源文件内容 → 一段稳定指纹（缓存命中的判据） |
| `BuildStates` | 构建状态：某模块上次构建的目标与指纹；每次构建的私有家目录落点 |
| `BuildCache` | 构建缓存卷：卷落点、同一虚拟根的构建锁、待清理账、模块用量元数据、挂载/对账/源同步/差异回写的脚本文本 |
| `CacheGuard` | 缓存卷的独占凭据：拿到即独占该虚拟根的构建，`drop` 释放 |
| `SpaceSurvey` | 可回收空间的盘点：时间戳、宿主总量 / 可用量、各分类（构建卷 / 下载缓存 / 可写层 / 日志 / 用户数据）与条目；只读 |
| `SpaceReclaim` | 回收动作：跨进程回收锁（凭据 drop 释放）、按分类删条目、按模块排队清理、构建卷压缩、上次回收摘要读写、构建占用判定 |
| `GuestLiveness` | 有没有 guest 在跑（删除可写层与还原虚拟根的前置判据） |
| `Fetcher` | 取数：按 URL 取文本、算文件 sha256、下载委派 download 单元（`expected_sha256` 由调用方传）；内容盘不再有独立下载窄口 |
| `Download`（download） | 产品下载入站面：一个 URL 到目标的可靠下载，返回字节数、sha256 与是否复用断点；`provision` 与 `content` 经它使用下载 |
| `Engine`（download） | 下载单元出站端口：`probe` 做 2 MB 测速，`fetch` 按候选顺序把源交给 `solomni-download` 并经进度回调报字节/总长，由 service 节流成回执行；只由 service 持有，真实 `HttpEngine` 由组合根构造 |
| `HostFs` | 依赖落盘的宿主侧原语：存在性、建目录、原子写、删除、执行位 |
| `Ledger` | 依赖台账（`data/.vm/state/deps.json`）：快照（身份 + 落点）、在场判定、guest 画像、装好登记与清旧、位置变了只搬家（`relocate`）、工具链生效登记 |
| `Installers` | 按 `kind` 落盘：归档解包、单文件、AppImage、工具链包装、guest 磁盘与 `guest.yaml` 画像 |
| `GuestImage` | `guest-rootfs` 的 ext4 镜像构造（选 deb、内核 / QGA / initrd、属性回填） |
| `Procs` | 进程台账条目与 `guest` 是否在跑（安装期 `reset_guest` 的前置判据） |
| `VmEngine` / `GuestVm` / `GuestChannel` | 虚拟机档的引擎：按规格拉起一台 guest、在它里面执行、销毁；通道是在 guest 里执行的入口 |
| `ShareBackend` | 宿主↔guest 的共享：声明能落哪些引擎 / guest，产出引擎参数、netdev 附加选项与 guest 端挂载命令，并可持有外部资源（`ShareGuard`） |
| `WorkspaceStore` | 工作区台账与目录：记录读写与清点、会话树铺设 / 撤销、寻址根、文件清单与用量 |
| `WorkAux` | 版本化的产品侧辅助状态：消息锚点索引读写、按树列出会话 work 目录（版本语义与存储本身在 `solomni-work`） |
| `ContentReader` | 上下文单元读当前工作树文件内容与整份指纹（`FileContent`：只读、越界校验、流式整份指纹、上限内正文） |
| `HistoryStore` | 会话历史：顶层会话一个目录，子会话落在**父会话目录内部**（meta + 事件流水）；`snapshot()` 给出一次加载的共享不可变快照（版本、列表、损坏条目与按名领域记录） |
| `PromptSource` | 提示词册加载（`prompts/`） |
| `ProxyHost` | 核心代理工具的外部动作（清单 / 建会话 / 转达 / 观察 / 消息倒查 / 生命周期） |
| `ProcessRunner` | 外部进程执行（围栏安装、拉起、stdin 送参、超时/取消杀树、一次性 shell）；**kernel 共享机制端口** |
| `SessionHost`（产出 `Session`） | 起一条**外部进程会话**（一次性子进程 / 常驻服务的按行协议）：给规格拿一个可收发、可杀、可判活的会话；**kernel 共享机制端口** |
| `EnvelopeRepair` | 手写信封不合法时的**无歧义**补救（改了字段含义就是错；拿不准就不修） |
| `ServiceAdapter` | 一个常驻服务的协议适配器：拉起、发现操作、调用、关闭（按行协议走 kernel 的 `SessionHost`） |
| `ServiceInstance` | 一个已拉起的常驻服务实例：调用操作、关闭、判活、取回被刷新的操作清单（三态 `OperationsRefresh`：没有变化 / 交回新清单 / 刷新失败——失败不得当无变化） |
| `ServiceTrustStore` | 常驻服务操作信任记录（`data/.home/services-trust.yaml`）的落盘：读一份 / 整份写回 + 窄 watch 根；只由 `residents` 的 service 持有，真实 `YamlServiceTrust` 由组合根构造 |
| `ConnectionAdapter` / `ConnectionLaunchSpec` | 核心级 MCP 连接适配器：按连接声明（`stdio` 命令或 `http` 端点、静态 API key、超时）拉起实例、协商协议版本并发现工具；只由 `residents` 的 service 持有，真实 `McpAdapter` 由组合根构造 |
| `ConnectionStore` | 核心级 MCP 连接登记落盘（`data/.home/mcp-connections.yaml`）：读一份 / 整份写回 + 窄 watch 根；只由 `residents` 的 service 持有，真实 `YamlConnections` 由组合根构造 |
| `ConnectionRefs` | 核心级 MCP 连接被 agent 引用的事实端口（`agents.yaml` 的连接成员由登记处持有；组合根实现），只由 `residents` 的 service 在删除连接前查询 |
| `SecretStore` | 模块隐秘字段与供应商 `api_key` 的加密落盘（`data/.home/` 的 `secrets.vault`；值不进提示词、转录与日志）：提供磁盘摘要 `fingerprint`、内存缓存失效 `invalidate` 与显式 `reload`，供 `SecretsService` 检测外部修改并拒绝用旧信封覆盖 |
| `FenceHost` | 围栏授权的释放：`release_by_lease` 按会话租约撤 ACE/删 profile（会话改配、删除），`release_call` 服务一次性调用（撤 ACE、删 profile 与临时目录）；**kernel 共享机制端口** |
| `FenceGate` | 围栏裁决：必要落点授不上时怎么处置由**业务层**决定（提问、文案、选项都在那里）；机制只构造 `FenceCase` 原样转交，没有端口时 fail-closed 拒绝；**kernel 共享机制端口** |
| `UserPath` | **用户级 PATH** 的读写与尽力广播环境变更（便携 PATH 维护用；Windows 落 `HKCU\Environment` 的 `Path`）；只碰用户级，系统级不在范围；**kernel 共享机制端口** |
| `Log` / `HostProbe` / `PathCodec` | 运行日志（`LogLevel` 四级写 + 旧日志 `purge`；文件 sink 全收，终端 sink 按级别阈值取舍）/ 宿主能力探测（**只问事实**：路径存在性、PATH 上的可执行文件、本机虚拟化能力、进程 `PATH`）/ 模型侧路径 ↔ 宿主路径的翻译 |
| `ToolHandler` | **一类工具的执行者**（按名字认领）：模块工具与核心自有工具（`work_*`、代理工具等）因此走**同一条派发路径**；回报 / `shell` / 元工具在引擎内分派 |
| `AskUser` | **请用户裁决的提问端口**：需要用户裁决的机制（工具执行层、围栏）推一条问题并**阻塞**等一个选项 id——走会话的**统一裁决通道**（不是第二条） |
| `TurnHost` | **回合推进的宿主契约**：业务在自己的工作线程上需要宿主在核心线程代做的事——取放会话状态、事件台、guest 起停、裁决队与提问端口、生成登记、线程点火、回答裁决卡 |

## 检查
- 端口位置与归属 → `tests/gates/structure/capability.js`（`internal`：`service` 不引本单元 `detail` 与 `kernel::detail`、不直接做 IO）、`dependency.js`（跨单元只走 `api`，端口只有持有者的 `service` 定义）。
- 跨边界只传值 → `tests/gates/structure/values.js`。

## 路由
- 分层与依赖方向：[direction.md](../../rules/architecture/direction.md)
- 业务边界与硬要求见 [boundaries.md](../../rules/architecture/boundaries.md)。
- 判定与围栏策略：[../permission/README.md](../permission/README.md)
- 机制端口的落点：[../kernel/README.md](../kernel/README.md)
