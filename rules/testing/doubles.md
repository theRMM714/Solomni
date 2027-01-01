# 测试替身与 Fake 专项验收

> 定位：替身语义的唯一权威：Stub / Fake / Mock / Spy / Fixture 的规范与端口测试矩阵。
> 效力：规范｜核对：2026-12-28｜依据：`src/tests/doubles/`

## 适用与判据
- 写或验收测试替身、新增端口时以本文为准（`rules/testing/doubles.md`）。
- 本文不复述架构与模块契约：[../architecture/ports.md](../../docs/architecture/ports.md) 只规定端口必须可注入，`rules/specs/module.md` 只规定模块作者要交付什么。
- 违反由 `src/tests/ports.rs` / `src/tests/fakes.rs` 的契约测试判定。

## 一、测试替身规范

### 1.1 Stub

- Stub 只提供预设输入或结果，不负责验证交互。例如固定的设置、能力报告或时间来源。测试需要验证调用次数或顺序时，不能只用 Stub。

### 1.2 Fake

- Fake 是可运行但简化的端口实现。它应当让协调业务在没有真实网络、文件系统或常驻服务时运行真实业务流程。

- Fake 必须（`src/tests/ports.rs`）：

- 实现明确的端口；
- 支持成功、失败、空结果和边界输入；
- 在端口有此语义时支持延迟、取消、超时或断开；
- 记录被测代码需要观察的调用现场；
- 通过最小端口契约测试；
- 不得只有"永远成功"的 happy path（`src/tests/ports.rs`）；
- 不得偷偷改变生产端口的错误、顺序或资源语义（`src/tests/ports.rs`）。

- 当前项目中的 Fake 或 Fake 候选：

| 实现 | 当前角色 | 当前状态 |
| --- | --- | --- |
| `src/units/business/llm/detail/fake_chat.rs:FakeChat` | 脚本模型，同时记录 `calls`，兼具 Fake + Spy | 契约已就位（成功 / 空 / 流式 / 中止 / 记录） |
| `src/units/business/llm/detail/fake_chat.rs:DemoGateway` | 测试专用网关 | 契约已就位（两类通道 / 无网络、不需要隐秘字段；生产不装配） |
| `src/tests/doubles/:InMemorySettings`、`InMemoryHistory`、`InMemoryWorkspace`、`MemoryFiles`、`InMemoryModuleState` | 内存 Fake | 已被核心测试装配使用；端口矩阵已登记（见 §三，已验收） |
| `src/tests/doubles/:InMemoryPackages` | 包库 Fake | 已被核心测试使用；端口矩阵已登记（见 §三，已验收） |
| `src/tests/doubles/:FakeEngine`、`FakeShare`、`RecordingVm` | VM 引擎 Fake（记录 start / run / stop）、共享后端 Fake（空共享计划）、vm 用例面替身（记录 guest_run） | 已被 vm 契约测试使用；端口矩阵已登记（见 §三） |
| `src/tests/doubles/:FakeCatalog` | 模型目录 Fake + 调用记录（`seen`） | 已被核心测试使用；端口矩阵已登记（见 §三，已验收） |
| `src/tests/doubles/:VecSource` | 模块清单 Fake | 已被核心测试使用；端口矩阵已登记（见 §三，已验收） |
| `src/tests/doubles/:ScriptGateway`、`SharedScript` | 脚本网关 Fake | 已被核心测试使用；端口矩阵已登记（失败注入：未登记成员的兜底脚本） |
| `src/tests/doubles/:TestPrompts` | 提示词册 Fake（返回内存册子） | 已被核心测试使用；端口矩阵已登记（见 §三，已验收） |
| `src/tests/doubles/:FakeProxyHost` | 代理工具宿主 Fake + Spy（记录 catalog / 建会话 / 转达 / 控制 / 消息倒查） | 已用于 `src/tests/runtime/proxy.rs`；端口矩阵已登记（见 §三，已验收） |
| `src/tests/doubles/:NamedShare`、`FakeGuard`、`FakeGuard2` | 共享后端 Fake（带名字与 `supports` 开关）+ 共享资源句柄 Spy（记录 release） | 已用于 vm 契约用例；端口矩阵已登记（见 §三，已验收） |
| `src/tests/builders/:RecordingRunner` | 工具执行 Fake + 记录 `calls` | 已被核心测试使用；端口矩阵已登记（失败注入：`ok=false` 回执；超时杀树在 `ProcTools`） |
| `src/tests/builders/:ParallelRunner` | 工具执行 Spy：记录**同时在跑**的峰值 | 已钉住"声明可并发才并发、未声明一律串行" |
| `src/tests/builders/:NativeGateway`、`NativeChat` | 原生通道替身：按脚本发结构化调用，并记录每次请求的声明与消息 | 已钉住协议形状与"实时/重建逐条一致" |
| `src/tests/builders/:SilentRunner` | 守护 Stub：任何调用即 panic | 用于"不该用工具"的路径 |
| `src/tests/doubles/:NoFenceHost` | 围栏释放空操作 Stub | 已被核心测试使用 |
| `src/tests/doubles/:RecordingFence` | 围栏释放记录型 Spy | 已钉住"按会话释放"与"一次性调用按次释放"两类请求 |
| `crates/kernel/src/kernel/ports.rs:NoopLog` | 无声日志 Stub | 已存在；不用于验证日志内容 |
| `src/tests/doubles/:FixedProbe` / `TestHostProbe` | 宿主探测 Fake（按声明回答路径 / 可执行文件 / 虚拟化）；`TestHostProbe` 用真实路径事实，但把平台共享工具视为在场 | `FixedProbe` 用于 T2 契约用例；Core 级装配用 `TestHostProbe`（要 scratch 目录的真实存在性，又不让测试依赖机器是否装了 smbd/virtiofsd） |
| `src/tests/doubles/:NoopLogOps` | 日志单元 Stub（入站面） | 已用于路由契约测试（呈现层不需要它做判定） |
| `tests/cross-platform/e2e/mock.js` | 本地假供应商服务 | 已用于 T5；应覆盖协议错误、断开、延迟等场景 |

### 1.3 Mock

- **Mock 只写在边界**：模拟网络、第三方 API、不可控的外部服务（HTTP / 进程 / 协议）。那里的请求形状与错误回执是必须钉死的外部契约——`src/tests/detail/http.rs` 的本地假供应商与 `tests/cross-platform/e2e/mock.js` 就是这一类。
- **单元之间协作不用 Mock**：单元之间、单元与端口之间一律用 fake 的内存实现（`src/tests/doubles/`），不断言内部调用次数、调用顺序或私有方法。耦合实现的期望在重构时只会制造假失败，也正是「实现耦合测试」的来源（门禁 `structure/tests-api`）。
- 本项目不要求引入第三方 mocking 框架：边界假供应商用手写的最小 HTTP / 进程服务即可，减少依赖与跨平台不确定性。

### 1.4 Spy

- Spy 记录调用现场供断言。`FakeChat.calls`、`FakeCatalog.seen`、`RecordingRunner.calls`、`RecordingFence.released` 是当前明确的 Spy 记录。Spy 不应改变被测依赖的其他行为，也不能因为记录方便而泄漏生产内部状态。

### 1.5 Fixture

- Fixture 是可复用的固定输入或预期输出，例如 provider 配置、模型响应、转录、会话工作区文件和工具输出。

- Fixture 必须（`src/tests/ports.rs`）：

- 使用相对路径或测试隔离根；
- 不含真实隐秘字段、账号、机器路径；
- 命名表达场景；
- 避免在多个测试中复制粘贴同一大段文本；
- 在测试失败时能定位到输入来源。

## 二、Fake 专项验收

- 以下条目当前不是"全部已完成"的声明；未完成项进入 `tests/gaps.yaml`。

### `FakeChat`

- 至少需要覆盖：

- 空脚本；
- 单条脚本和多条脚本；
- 多次调用时的消耗与重复语义；
- 完整消息列表记录；
- 消息顺序保持；
- streaming 回调行为；
- 回调返回 `false` 时的中止行为；
- 空响应和非法响应交给上层后的处理；
- 调用次数与业务预期一致。

### `DemoGateway`

- 至少需要覆盖：

- member channel 能被创建并完成调用；
- core channel 能被创建并完成调用；
- 测试形态不发网络请求、不需要隐秘字段；
- core 与 member 的脚本语义不会相互污染。

### 本地假供应商

- 至少需要覆盖：

- 正常响应；
- 非法响应；
- HTTP 错误；
- 延迟；
- 连接断开；
- 流式响应；
- 多次运行隔离；
- 端口、子进程和临时目录清理。

## 三、端口测试矩阵

| 端口 | 当前替身 | 交互记录 | 失败注入 | 取消/超时 | 真实适配器 | 当前状态 |
| --- | --- | --- | --- | --- | --- | --- |
| `Chat` | `FakeChat`、`SharedScript`、`TruncChat`、`AbortChat` | `FakeChat.calls` | 脚本回放非法信封 | `on` 返回 false 中止（FakeChat / HttpChat） | `HttpChat`：结束原因（非流式 `stop` / 流式 `length`）、原生 `tool_calls`（非流式 + 流式按 index 拼分片）、usage（非流式响应体 / 流式末块）、`stream_options` 被拒后只回退一次，都在环回假供应商上验；`FakeChat` / `SharedScript` 可注入 usage | 已验收 |
| `ChatGateway` | `ScriptGateway`、`DemoGateway`、`ProbeGateway` | 通道脚本可观察 | 不适用（通道由调用方解析后传入，缺失在能力前置判据里拒绝） | 不适用 | `HttpGateway`：探测的三种结论（支持 / 明确不支持 / 无法判定）与"通道本身不通"都在环回假供应商上验；结论写回登记处只写确凿的；发送形状探测按判据组逐项验"收了没有 / 第二判据成立没有"（历史看读懂、声明看拿不拿得到结构化调用、配对只报收不收；替身没真实供应商时默认如实说测不了） | 已验收 |
| `SettingsStore` | `InMemorySettings` | 内存状态可观察 | `fail_with` | 不适用 | `YamlSettingsStore` | 已验收 |
| `ModelCatalog` | `FakeCatalog` | `seen` | `fail_with` | 不适用 | `HttpModelCatalog` | 已验收 |
| `ModuleSource`（modules） | `VecSource`（经 `test_modules` 装进 `ModulesService`） | 不适用 | 不适用（错误进 `rejected`） | 不适用 | `detail::FsModules` | 已验收 |
| `ModuleStateStore`（modules） | `InMemoryModuleState`（经 `test_modules_store`） | 覆盖落盘可观察 | 不适用 | 不适用 | `detail::YamlModuleState` | 已验收 |
| `ModuleTrustStore`（modules） | `InMemoryModuleTrust`（经 `test_modules_with_trust`） | 信任落盘可观察 | 不适用 | 不适用 | `detail::YamlModuleTrust` | 已验收 |
| `PackageSource` | `InMemoryPackages` | 不适用 | 不适用（错误进 `rejected`） | 不适用 | `FsPackages` | 已验收；**持有者只有 `packages::service.rs`**（R12） |
| `ContentFs`（content） | 不适用（用例直接用真实 `FsContentFs` + 隔离根） | 树 sha256 / 字节数可观察 | 读不动 / 不安全来源路径如实报错 | 不适用 | `FsContentFs`（写盘经 `kernel::api::fs`）；URL 下载走 download 单元注入的 `Download` | 已验收（`src/tests/detail/modules.rs`：暂存/换入/槽位/移除、幂等与占用；`src/tests/detail/download.rs`：失败保留稳定 `.part`） |
| `Engine`（download） | 测试内 `FakeEngine` / `ProgressEngine`（`src/tests/detail/download.rs`） | `probe_calls`、`fetch_sources`；`ProgressEngine` 回放进度样本 | 可脚本化每个候选的探测码/速度；失败探测仍按原顺序交给 fetch | 不适用（取消归通用 crate 的集成测试） | `HttpEngine`：2 MB 探速、后台准入守卫、进度回调、委派 `solomni-download`（crate 的 `crates/download/tests/transfer.rs` 覆盖范围/重试/摘要/锁） | 已验收（`src/tests/detail/download.rs`：镜像候选、快速源排首、回落顺序、已知/未知总长进度回执、真实 HttpEngine 回调） |
| `SourceDigest`（builds） | 不适用（用真实 `BuildStore` + 临时产品根） | 指纹可观察（同一份源稳定 / 加一个源文件就变 / 构建期能力集变了也变） | 不适用 | 不适用 | `builds/detail::fingerprint::BuildStore` | 行为由本机构建验证与 T5 旅程覆盖（实现用例已移除，缺口 `test.capability-coverage-after-impl-test-removal`） |
| `BuildStates`（builds） | 同上 | 状态往返（写进去能原样读回）、按次家目录落点 | 不适用 | 不适用 | 同上 | 同上（实现用例已移除） |
| `BuildCache`（builds） | 同上 | 卷 / 锁 / 待清理账 / 用量元数据 / 脚本文本可观察 | 不适用 | 不适用 | `builds/detail::cache::CacheOnDisk` | 同上（实现用例已移除） |
| `VmEngine`（vm） | `FakeEngine`（返回的 `GuestVm` 替身是 `FakeVm`，通道是 `FakeChannel`） | `calls`（start / stop / run / fenced；`specs` 记每次 boot 的 `GuestSpec`，含 `mounts`——挂载根 / 数量 / 只读位可断言；`RecordingVm` 记 `guest_run` 与租约的包集合；`stage_exec` 替身按声明入口原样返回（真实实现把入口落进 guest 本地副本）） | `boot_error` 注入启动失败、`boot_delay` 注入慢启动 | 不适用 | `QemuEngine`（真机验走 e2e 的 vm 档会话场景（`tests/cross-platform/e2e/orchestrator.js`）：KVM / WHPX 下真起 guest、按平台同步或挂载额外共享、验宿主路径不可达；虚拟根默认 `debian-13`，`SOLOMNI_VM_GUEST` 可换；真跑模块工具并验删会话销毁 guest（Windows 的会话级验收已通过）；环境由 provision 能力（`--provision`）装入 `data/.vm/`，缺环境按缺口记 `env-skip`） | 契约测试与执行分派已验收；产品级会话验收已跑通（Linux KVM / Windows WHPX） |
| `GuestChannel`（vm） | `FakeChannel`（经 `FakeEngine`；围栏执行可预设输出 `fenced_output`，诊断用例用它回一份 JSON 报告） | `calls`（run / fenced + agent / guest cwd / rw / diagnose） | 不适用；**未实现 `exec_fenced` 的通道默认 fail-closed** | 不适用 | `QemuHandle`（QGA 通道，随 `QemuEngine.boot` 起；会话 guest 装 Linux helper，按 `GuestAccess` 走 Landlock；`diagnose: true` 时 helper 在 Landlock 后走诊断模式，不 spawn 命令、只输出一份只读诊断 JSON） | 契约测试与 Linux 真机验收已通过 |
| `ShareBackend`（vm） | `FakeShare`、`NamedShare`（可标 emergency）；资源句柄 `FakeGuard` / `FakeGuard2` | `calls`（prepare / sync_in / sync_out / release）、共享计划可观察（恒空） | 不适用 | 不适用 | 用户档 `NinePShare` / `VirtioFsShare` / `SmbShare`；`CopyShare`（仅开发/应急，空候选不自动选）。`src/tests/vm/share.rs` 钉住各自的引擎参数、netdev 选项与 guest 端命令；virtiofsd 与 smbd 的起停、超时与清理用假可执行文件验；真机验同 e2e 的 vm 档会话场景；`ShareGuard` 的真实实现是 `VirtioFsGuard` / `SmbGuard` / `NoShareGuard` | 契约测试已验收；Linux 真机（virtiofs）与 Windows 真机（SMB 实时共享）都已跑通；copy 不作验收路径 |
| `ProxyHost`（runtime） | `FakeProxyHost` | `calls`（catalog / create / send / observe / control / messages）、`created`、`relayed` | `fail_create` / `fail_send` / `fail_control` | 不适用 | `ProxyBridge`（把动作交给核心线程） | 已验收（`src/tests/runtime/proxy.rs`） |
| `WorkspaceStore` | `InMemoryWorkspace` | 内存布局可观察 | `fail_with` | 不适用 | `FsWorkspace` | 已验收 |
| `WorkAux`（versions） | 不适用（用真实 `FsWorkAux` + 隔离根） | 锚点索引与按树 work 清点可观察 | 不适用 | 不适用 | `FsWorkAux`（`.anchors/<session>.json`、`.works/<树>`） | 已验收（`src/tests/detail/fs.rs`） |
| `PathCodec`（kernel 共享） | 不适用（用真实 `PathBridge`） | 不适用 | 不适用 | 不适用 | `PathBridge`（本机档恒等；虚拟机档两种路径方言互转） | 已验收（`src/tests/prompt.rs`；虚拟机档的路径方言由 e2e 的 vm 档会话场景覆盖） |
| `ToolHandler`（kernel 共享） | 不适用（真实处理器直接测） | 不适用 | 不适用 | 不适用 | `WorkHandler` / `ProxyHandler` | 已验收（`src/tests/tools/`、`src/tests/runtime/proxy.rs`） |
| `ContentReader`（context） | `MapReader`（`src/tests/context.rs`）与 `MemoryFiles` / `InMemoryContentReader`（`src/tests/doubles/io.rs`） | 内存文本可观察 | 不适用 | 不适用 | `FsContentReader`（越界校验、流式整份指纹、上限内正文） | 判定由 `src/tests/context.rs` 验收；真实读取器经 `src/tests/doubles/assembly.rs` 接入装配 |
| `HistoryStore` | `InMemoryHistory` | 内存流水可观察 | `fail_with` | 不适用 | `FsHistory` | 已验收；**持有者只有 `session::service.rs`**（R12） |
| `PromptSource` | `TestPrompts` | 不适用 | `fail_with` | 不适用 | `YamlPrompts` | 已验收 |
| `SystoolsSource` | 不适用（**直接用真实加载器**：读的就是仓库自己的两份 yaml（工具 / 名字表），确定性足够） | 不适用 | 缺文件 / 缺键由真实加载器如实报错（`src/tests/detail/prompt.rs`） | 不适用 | `YamlSystools` | 已验收 |
| `ProcessRunner`（kernel 共享） | `RecordingRunner`、`SilentRunner`、`ParallelRunner`、`EnvRecordingRunner`（记每次调用的注入项） | `calls`（cwd / 命令 / 参数）、并发峰值、`envs`（注入项） | `ok = false` 回执 | 真进程超时 / 取消杀树、head+tail 截断；按会话/一次性调用的撤权与 profile 删除在 `FenceHostAdapter`；隐秘字段只经环境变量注入 | `ProcTools` | 已验收 |
| `AskUser` | `ScriptedAsk`（记录问卡、按预设结果作答）、`BlockingAsk`（卡在提问里，测试显式放行——验证提问期间不持运行锁 / 同服务单飞）；统一裁决通道的作答仍走真实会话侧实现 | `asks`（问卡全文：kind / 选项 / 差异） | 由预设结果注入 NoAnswer / Stopped / NoOptions / Chosen | 阻塞等回答（不设超时；整队作废解开）；常驻服务卡由 `answer_card` 作答 | 会话侧实现 `runtime::service::SessionAsk`（卡片进那一条队、`answer_card` 作答；空选项集停会话 + 落警告） | 已验收（常驻服务 T1 用例 `src/tests/residents.rs`；端到端见 `src/tests/permission.rs` 与 e2e mcp 旅程） |
| `EnvelopeRepair` | `NoRepair` | 不适用 | 不适用（修复器遇不确定一律不修） | 不适用 | `UnambiguousRepair`（转义裸控制字符 + 补上缺的收尾括号；断在字符串中间、起了两段信封一律不修） | 已验收 |
| `FenceHost`（kernel 共享） | `RecordingFence`、`NoFenceHost` | `release_by_lease`（默认空操作）、`released` / `leases` / `lease_releases` / `release_call` | `fail_with` | 不适用 | `confine::FenceHostAdapter`（真机撤权在 `tests/windows/`；Windows 的 `release_by_lease` 按会话撤 ACE+删 profile，`release_call` 服务一次性调用） | 已验收 |
| `ServiceAdapter`（residents） | `FakeServiceAdapter`、`DyingServiceAdapter`（一启动就"死"：调用恒失败且 `is_alive=false`，崩溃检测用）；返回的 `ServiceInstance` 替身是 `FakeServiceInstance` / `DyingServiceInstance`；刷新结果可脚本化（`set_start_operations` / `change_operations` / `fail_refresh` / `refresh_on_next_call`） | `calls`（start / call / stop） | 由替身注入启动失败；刷新失败保持可重试；调用期间可注入通知 / 失败 | 不适用 | `detail::McpAdapter`（MCP stdio；真实服务端到端见 `src/tests/detail/mcp.rs`）；ACP 未接入 | 已验收（`src/tests/detail/mcp.rs` 覆盖说明 / 参数变化与刷新失败重试；常驻服务起停、批准、冻结与裁决由 T1 与 e2e mcp 旅程覆盖） |
| `ConnectionAdapter` / `ConnectionStore` / `ConnectionRefs`（residents 连接） | 连接用例内的本地 Fake（`NoConnAdapter` / 脚本化连接适配器、`FakeRefs`）；登记处 YAML 装配经替身层 `connection_store_from_root` 构造真实 `detail::YamlConnections`（用例只经 `ConnectionStore` 端口）；真实 MCP 协议客户端由 `detail::McpAdapter` 实现，HTTP / stdio 边界由 `detail::mcp_connection` 用例经本地回环服务与 `ScriptedHost` 验证 | 连接清单 / 调用 / 保存次数 | 适配器启动失败、YAML 保存失败与损坏、引用存在 | 不适用 | `detail::McpAdapter`（stdio 与 Streamable HTTP；协议 2026-07-28 并回退 2025-11-25 / 2024-11-05）；`detail::YamlConnections`（`data/.home/mcp-connections.yaml`） | 已验收 |
| `ServiceTrustStore`（residents） | `InMemoryServiceTrust`（可观察写入次数、可注入保存失败）、`FailingServiceTrust`（装配期损坏文档 fail-closed） | `saves` | `fail_save` | 不适用 | `detail::YamlServiceTrust`（`data/.home/services-trust.yaml`，经 `home::api::Doc::ServicesTrust`；往返 / 损坏 / 摘要不一致见 `src/tests/detail/residents_trust.rs`） | 已验收 |
| `SessionHost`（kernel 共享） | `ScriptedHost`（按脚本逐行应答；可演 `list_changed` 通知与 EOF）；返回的 `Session` 替身是 `ScriptedSession` | `sent`（发出的每一行与关闭） | 脚本用尽 = 如实报错 | EOF / 读错误 = `alive()` 转 false（崩溃检测） | `ProcessSessions`（返回 `FencedSession`；真实 MCP 服务端到端见 `src/tests/detail/mcp.rs`，非 unix 或缺 python 时如实跳过） | 已验收 |
| `SecretStore`（secrets） | `InMemorySecretStore` | `values`、写入次数 | 由替身注入失败 | 不适用 | `detail::VaultStore`（`data/.home/` 的 `secrets.vault`，unix 0600） | 生产消费点已接入（CLI `secret`、常驻服务与一次性模块工具的 env 注入、常驻服务回执脱敏） |
| `SpaceSurvey`（storage） | 不适用（用真实 `DiskSurvey` + 临时产品根） | `SpaceFacts` 可观察（时间戳、宿主余量、分类与条目；非 full 不扫用户数据） | 不适用（读不到按 0 计） | 不适用 | `storage/detail::survey::DiskSurvey` | 契约测试已验收（`src/tests/storage.rs`） |
| `SpaceReclaim`（storage） | 同上 | 锁独占与 drop 释放、删除后现场、排队标记内容、上次摘要往返、构建占用拒绝 | 构建锁被人持着时拒绝删除（抢锁而非看文件） | 不适用 | `storage/detail::reclaim::DiskReclaim` | 契约测试已验收（`src/tests/storage.rs`） |
| `GuestLiveness`（storage） | 同上 | 无台账时如实说没有 | 不适用 | 不适用 | `storage/detail::guests::ProcessGuests` | 契约测试已验收（`src/tests/storage.rs`） |
| `Fetcher`（provision） | 不适用（用真实 `HttpFetch` + 临时产品根；联网用例才真下载） | `digest` 按内容稳定、两次同值；下载委派 download 单元的 `Download`，返回事实 | 不适用（网络失败如实报错，由 service 落进 `job.lines`） | 不适用 | `provision/detail::fetch::HttpFetch` → `download::api::Download`（选源与续传见 download 单元） | 契约测试已验收（`src/tests/detail/provision/`） |
| `HostFs`（provision） | 同上（真实 `RealHost`） | 目录 / 文件的建、查、删往返；unix 执行位真的落上 | 不适用（错误文案由适配层给） | 不适用 | `provision/detail::host::RealHost` | 契约测试已验收（`src/tests/detail/provision/`） |
| `Ledger`（provision） | 同上（真实 `FileLedger`） | 探针在场 → `present`；`record` 记安装身份；`forget` 后台账为空 | 不适用（台账读不到按空处理） | 不适用 | `provision/detail::ledger::FileLedger`（`data/.vm/state/deps.json`、`.tools/toolchains/active.json`） | 契约测试已验收（`src/tests/detail/provision/`） |
| `Installers`（provision） | 同上（真实 `HostInstallers`） | 单文件按 probe 名落盘、guest 磁盘写画像、工具链解包并写包装 | 不适用 | 不适用 | `provision/detail::install::HostInstallers` | 契约测试已验收（`src/tests/detail/provision/` 的安装用例 + ext4 / 工具链端到端） |
| `GuestImage`（provision） | 同上（真实 `Ext4Images`） | rootfs 属性回填（特权位 / 属主）在真镜像上可断言 | 不适用 | 不适用 | `provision/detail::guest_image::Ext4Images` | 契约测试已验收（`src/tests/detail/provision/` 的 `guest_rootfs_*`） |
| `Procs`（provision） | 同上（真实 `BookProcs`） | 台账为空时 `entries` 为空、`guest_running` 为假；有条目时带上存活与否 | 不适用 | 不适用 | `provision/detail::procs::BookProcs` | 契约测试已验收（`src/tests/detail/provision/`） |
| `Log` | `NoopLog`（Stub）、`RecordingLog`（记录 `(级别, 位置, 文案)`，供"事实被记进日志"的断言） | `RecordingLog` 可查 | 不适用 | 不适用 | `FileLog`（四个级别都落盘）、`ThresholdLog`（按最低级别过滤）、`FanoutLog`（多 sink） | 已验收 |
| `HostProbe` | `FixedProbe`（只按声明回答）、`TestHostProbe`（真实事实 + 平台共享工具视为在场） | 不适用 | 不适用 | 不适用 | `HostProbeAdapter`（真实路径事实；PATH 上不存在的名字如实说没有） | 已验收 |

- **持有者（R12）**：`ModuleSource` / `ModuleStateStore` / `ModuleTrustStore` 只由 `modules::service.rs` 持有（别的单元经 `modules::api::ModulesOps` 要清单与启停有效值）；`ServiceAdapter` / `ServiceTrustStore` / `ConnectionAdapter` / `ConnectionStore` / `ConnectionRefs` 只由 `residents::service.rs` 持有（别的单元经 `residents::api::ResidentOps` 要服务、操作定义与批准状态）；`PackageSource` 只由 `packages::service.rs` 持有（别的能力经 `packages::api::Packages` 要运行包库）；`WorkspaceStore` 只由 `workspace::service.rs` 持有（别的能力经 `workspace::api::Workspace` 要目录与文件清单）；`WorkAux` 只由 `versions::service.rs` 持有（经 `versions::api::Versions` 用版本用例）；`SourceDigest` / `BuildStates` / `BuildCache` 只由 `builds::service.rs` 持有（别的能力经 `builds::api::Builds` 要"确保产物可用"）；`SpaceSurvey` / `SpaceReclaim` / `GuestLiveness` 只由 `storage::service.rs` 持有（别的能力经 `storage::api::Storage` 要空间报告、headroom 与清理）；`Fetcher` / `HostFs` / `Ledger` / `Installers` / `GuestImage` / `Procs` 只由 `provision::service.rs` 持有（别的能力经 `provision::api::Provision` 要状态、装依赖、起取消）。

- `Log`、`PathCodec`、`ToolHandler`、`HostProbe`、`AskUser`、`ProcessRunner`、`SessionHost` / `Session` 与 `FenceHost` 是**不在某个单元 `ports.rs`** 的端口：它们在 `crates/kernel/src/kernel/ports.rs`（地基库单元 `kernel`，无领域语义，R12 的例外）。
- 见 [../kernel/unit-map.md](../../docs/kernel/unit-map.md)。

- "已验收"指该端口在 `src/tests/` 的契约测试里有成功、失败、空 / 边界与交互记录的断言；真实实现另见 `detail.rs`、`tests/<平台>/` 与 `tests/cross-platform/e2e/`。

## 检查
- 替身契约 → `src/tests/ports.rs` 与 `src/tests/fakes.rs`。
- 端口矩阵 → `src/tests/doubles/` 与各单元契约用例。

## 路由
- 测试层级与判定：[levels.md](levels.md)
- 测试门户：[../../rules/testing.md](../testing.md)
- 架构约束：[../architecture/README.md](../../docs/architecture/README.md)
- 模块契约：[../../rules/specs/module.md](../specs/module.md)
- 内核单元地图：[../kernel/unit-map.md](../../docs/kernel/unit-map.md)
