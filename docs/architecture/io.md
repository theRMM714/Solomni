<!-- docs-template: spec -->
# IO：原语清单与唯一实现
> 定位：IO 面的唯一权威：哪些东西算 IO、各自只有哪一份实现、谁可以取。
> 效力：规范｜核对：2026-12-28｜依据：`crates/kernel/src/kernel/api.rs`、`crates/kernel/src/kernel/detail/io/`、`crates/kernel/src/kernel/detail/io/admit.rs`、`tests/gates/structure/io-owners.js`

## 适用与判据
- 新增副作用、新增网络或进程代码前读本文；违反由 `structure/io-owners`、`structure/env-surface`、`structure/fs-surface`、`structure/process-surface`、`structure/capability-internal`、`structure/disk-owners` 判。
- 算 IO 的是**进程之外的系统面**：网络（出站与入站）、回环 TCP、进程环境、本机时间、长驻子进程、盘、字符设备（终端事实）。判完还要再分一件事：**有 IO 的单元** ≠ **IO 单元**。

## 一、有 IO 的单元不是 IO 单元
- 业务单元的 IO 是**副作用**：副作用只能经 `kernel::api` 的原语发出去，业务单元只留自己的语义（argv、就绪判据、重试、错误文案）。
- 把「碰了 IO 的单元」收进一个 `src/units/io/` 会吞掉大半个仓库，变成 [boundaries.md](../../rules/architecture/boundaries.md) 明令禁止的 DTO 中转站：上层每加一种用法都要在中转站加一个形状。
- 角色桶只收**同角色**的单元：`src/units/pure/`（`pure`）、`src/units/resource/`（盘主）与 `src/units/business/`（其余业务单元），见第三节。

## 二、原语清单
| 类别 | 唯一实现 | 取用面 | 直接调用的例外 |
| --- | --- | --- | --- |
| 出站网络（TLS 策略、代理预算） | `crates/kernel/src/kernel/detail/io/net/backend.rs`（平台分叉在 `crates/kernel/src/kernel/detail/io/net/backend/unix.rs` 与 `crates/kernel/src/kernel/detail/io/net/backend/windows.rs`）、`crates/kernel/src/kernel/detail/io/net/outbound.rs` | `kernel::api::net`：`agent` / `configure_reqwest` / `tls_backend` | `src/units/business/llm/detail/http_stream.rs` 自建 `reqwest::Client`（流式必须 async），TLS 仍经 `configure_reqwest` |
| IO 并发准入 | `crates/kernel/src/kernel/detail/io/admit.rs` | `kernel::api::admit`：出站取名额 `acquire_outbound`、装配 `install` 与快照 `snapshot`；进程与回环的名额由内核机制在调用点内部取 | 无：出站通道、工具进程、宿主程序与回环都在调用点取名额 |
| 入站回环 HTTP | `crates/kernel/src/kernel/detail/io/net/loopback.rs` | `kernel::api::net`：`serve` → `Loopback`（`port` / `url` / `stop`），handler 收 `Call` 回 `Answer`；`serve` 要一个 `purpose`（端口登记与准入 owner） | 无：屏与单元都走这个面 |
| 入站回环 WebSocket | `crates/kernel/src/kernel/detail/io/net/ws.rs` | `kernel::api::net`：`serve_ws` → `WsLoopback`（`port` / `url` / `stop`），handler 收 `WsStream` 全双工（split 读写）；`WsMessage` 是消息词汇 | 无：隔离的 async 适配器（与出站 LLM 流同例），回环明文 ws、独占端口、每连接独立线程 |
| 回环 TCP | `crates/kernel/src/kernel/detail/io/net/tcp.rs` | `kernel::api::net`：`reserve_port` / `await_loopback` | 内核中继 `crates/kernel/src/kernel/detail/container/windows/relay.rs` 绑 `127.0.0.2`（同一条回环上的另一个地址），`dial` 不外露 |
| 进程环境 | `crates/kernel/src/kernel/detail/io/env.rs` | `kernel::api::env`：`var` / `temp_dir` / `current_exe`（其余访问器只在核心里用） | `src/main.rs`、`src/entry/`、`src/presentation/`：启动参数与终端能力探测是原始输入，不收 |
| 本机时间 | `crates/kernel/src/kernel/detail/clock.rs` | `kernel::api::clock`：`now_secs` / `now_nanos` / `local_stamp` | 无：`domain` 自己取时即门禁失败 |
| 字符设备（终端事实） | `crates/kernel/src/kernel/detail/tty.rs` | `kernel::api::tty`：`is_tty` / `size` / `is_dumb` | 无：入口与呈现层不再自己 `IsTerminal` / 读 `TERM` |
| 长驻子进程 | `crates/kernel/src/kernel/detail/procs/spawn.rs` 与 `crates/kernel/src/kernel/detail/procs/daemon.rs` | `kernel::api::process`：`spawn`（`Spawn` → `Daemon`） | 一次性工具进程走 `ProcessRunner` 端口（围栏 + trace + 截断），不走 `spawn` |
| PTY 交互子进程 | `crates/kernel/src/kernel/detail/procs/pty.rs` | `kernel::api::process`：`open_pty` → `Pty`（`take_reader` / `write` / `resize` / `try_wait` / `kill`，`PtySize`） | 无：portable-pty（ConPTY/openpty）；父死子亡由 PTY master 关闭语义兜，入账同长驻进程 |
| 文件写入（锁、旧版本比对、暂存与发布） | `crates/fs/src/fs/detail.rs`（锁在 `crates/fs/src/lock.rs`） | `kernel::api::fs`（转发 `solomni_fs::fs`）：`write` / `write_private` / `append` / `stream_into` / `transact_with` / `ensure_dir` / `remove_tree` / `copy_file` / `move_file` / `within`，锁目录经 `install_lock_space` 装一次 | 无：单元写盘一律经这个面（`structure/fs-surface`） |
| 文件/目录变更提示（原生订阅、路径合并防抖、降级周期节拍） | `crates/kernel/src/kernel/detail/io/watch.rs`（跨平台订阅由 `notify` 提供；路径合并、防抖、降级、取消与 Drop 回收在本层唯一） | `kernel::api::watch`：`Watch::start` / `start_filtered` / `is_degraded` / `cancel`、`WatchOptions` 与 `WatchHint` | 无：消费方只把提示（含 paths / structural 标志）当“可能变了”，不得自行 `notify` 订阅或把它当事实；见下方「变更提示」 |
| 一次性宿主程序 | `crates/kernel/src/kernel/detail/process.rs` 的 `run_to_end` | `kernel::api::process`：`run_to_end`（`Run` → `Done`） | 会话内的执行走 `sandbox` 的执行端口，不走这里（`structure/process-surface`） |
| 盘 | `src/units/pure/layout/domain.rs` 的访问器 + 主人单元 | `kernel::api::layout` 与主人单元的 `api` / 端口 | 主人表在 `tests/gates/structure/disk-owners.js`，一块盘一个主 |

- **文件工具复用同一份写盘机制**：`crates/filetools` 的写类命令（`write` / `edit` / `patch` / `delete` / `move`）经 `solomni_fs::fs` 的 `transact_with`（`crates/filetools/src/ops.rs`）；`crates/fs`（`solomni-fs`）同时是 `kernel::api::fs` 的转发来源，不作为 agent 工具面出现。
- **TLS 只有一份决策**：ureq 与 reqwest 两条通道共用 `crates/kernel/src/kernel/detail/io/net/backend.rs` 的平台判断；不合并传输——流式必须 async，统一的是策略与事实，不是传输栈。
- **长驻进程的界面**：`Spawn` 带 program / args / cwd / env / 三路流 / 尾行 / 回声 / purpose / owner / marker / 账本，`spawn` 一次办完进程组长、父死子亡、长命线程、stderr 常驻抽干与入账；`Daemon` 给 `try_wait` / `wait_exit` / `stderr_tail` / `take_stdin` / `take_stdout` / `stop`，丢掉即收掉。
- **入站服务只绑回环**：`serve` 固定 `127.0.0.1`，请求体有界，坏 body 由机制直接回 400；每请求一条线程，长轮询不挡别的请求。
- **时间分两种**：时刻（`kernel::api::clock`）与耗时（`Instant`，由调用方传进来）。
- **变更提示**：`watch` 的每条回调只表示“可能变了”，不是变更事实；回调收到 `WatchHint { full, structural, paths, structural_paths }`。事件通过过滤后按静默窗口合并（并有最长等待上限），路径去重排序后作为候选路径下发；结构事件（Create / Remove / Rename / 未知 Any·Other）不再直接吞成全量，而是保留路径、`structural: true` 以及 `structural_paths` 子集，由消费方判定是否可局部化。周期节拍、原生订阅不可用/报错、rescan/溢出、无路径事件与待合并路径批次超过上限（256 条）发出 `full: true`；路径缺失、被过滤或无法明确局部定位时消费方也必须全量兜底。原生订阅不可用或降级时按更短间隔持续发全量提示并重试重建订阅；取消或 Drop 会停止监听线程并回收订阅。消费方（如会话域的 `FsHistory` 读模型）必须自己做有界对账与恢复（读取时校验 + 周期对账 + 写后更新），不能只靠提示或只靠 mtime/TTL；提示与 `notify` 订阅都不得出现在业务单元里（`structure/io-owners`）。

## 三、角色桶
| 桶 | 收哪些单元 | 判据 |
| --- | --- | --- |
| `src/units/pure/` | `pure` 的纯单元 | 表里的 `pure` 与目录双向一致（`tests/gates/structure/units.js` 的 `shapeProblems`） |
| `src/units/resource/` | 盘主单元：`home` / `assets` / `content` / `sessions` / `vmstore` | 盘面主人表与 `layout.rs` 双向比对（`tests/gates/structure/disk-owners.js`） |
| `src/units/business/` | 其余业务单元：有副作用、有状态或编排用例（`mechanism` 与 `usecase` 都住这里） | 每个单元恰好住一个桶、顶层只许三个桶（`tests/gates/structure/unit-buckets.js`） |

- 桶编码**角色**，不编码种类：种类只由 `units.yaml` 决定，换种类只改一行表，不引发全量改名。
- 认单元名一律走 `tests/gates/structure/unitpath.js`（`unitOfPath` / `unitOfModule` / `unitDir` / `unitPrefix`），禁止按路径位次假设。

## 四、并发准入
- 出站请求先取名额再发：`kernel::api::admit::acquire_outbound(lane, owner, &wait)` 交一个 RAII `Permit`，丢掉即还；机制在 `crates/kernel/src/kernel/detail/io/admit.rs`。模型流式 / 非流式与模型目录走交互车道（owner `llm:<host>`），核心级 MCP 连接的 Streamable HTTP 同样走交互车道（owner `mcp-connection/<连接 id>`，经 `kernel::api::net::client` 出站，stdin / stdout 本地进程不占出站名额），补齐、下载与自检走后台车道（owner `provision` / `download` / `probe`；下载单元每次尝试取一次名额，读体结束即还）。
- 两条车道：交互可用满上限；后台最多占后台份额；有交互在排队时，新后台请求不拿名额，已在跑的不抢占。
- 一次性工具进程（`ProcTools` 的 `run` / `run_shell`）在准备围栏前取交互名额，owner 取租约（空则 agent）：拒绝时连围栏准备都不做；等待者可被本次执行的停止位打断。长驻 daemon 不占这份配额（它们由 `max_guests` 与结构上限约束）。
- 宿主程序经 `run_to_end` 走后台名额（后台份额取 `limits.processes` 的一半，至少 1），owner 由调用点给（`provision` / `guest-image` / `vm` / `storage`）。
- 回环请求入场先过准入（机制内部 `try_loopback`）：同时在飞到上限直接回 503（不排队，前端事件流按 3 秒重试），handler 见不到这次请求；端口按 `purpose` 登记，同一端口再绑时错误点名先占者。
- 满则排队：最多 64 个等待者、最多等 60 秒、可按取消位退出；队满 / 超时 / owner 超预算都返回结构化 `LimitError`（资源、车道、owner、上限、当时 active / queued、原因），调用方把它变成自己的错误文案，不静默丢弃。
- 拒绝事件带时刻与当时水位，`/api/state` 的 `admission` 快照给出三本账的 active / queued / peak / refused 与最近 64 条拒绝。
- 五项配额来自 `settings.yaml` 的 `limits`（出站 / 后台出站 / 进程 / 单 owner 进程 / 回环，默认 8 / 2 / 8 / 4 / 16，`0` = 不限制）；启动时装一次，保存设置后热更新同一份，改小不抢占已在跑的（见 `rules/specs/registry.md` 的「五、settings.yaml」）。

## 五、明确不做
- 不合并 ureq / reqwest 两套传输；不实现带宽整形、按域名限速与令牌桶。
- 不收控制台**绘制**（`tty` 只回答设备事实；帧、屏幕模型与降级在呈现层），不做随机数与 ID 端口，不把 qemu / smbd / virtiofsd 迁进内核（迁的是起停机制，不是 daemon 本体）。
- 不在没有重复实现的地方造抽象：代理环境变量由传输栈自己读，TLS 错误归类是 provider 侧词汇，两者都留在原地。

## 检查
- 唯一实现与调用点 → `structure/io-owners`（类别表在本门禁里，命中即失败）。
- 环境读取面 → `structure/env-surface`；文件写入与宿主程序 → `structure/fs-surface` / `structure/process-surface`（都只许落 `crates/kernel/src/kernel/`，单元经 `kernel::api::fs` 与 `kernel::api::process`）；单元内 IO 与 domain 取时 → `structure/capability-internal`。
- 盘面归属 → `structure/disk-owners`；内核不出现产品名 → `structure/kernel-products`。
- 依赖边与种类 → `structure/units` 与 `structure/dependency`，可读的地图见 [dependency-map.md](dependency-map.md)。

## 路由
- 端口与「IO 原语不画端口」：[ports.md](ports.md)
- 分层与角色桶口径：[direction.md](../../rules/architecture/direction.md)
- 业务边界判据与硬要求：[boundaries.md](../../rules/architecture/boundaries.md)
- 内核机制落点：[../kernel/README.md](../kernel/README.md)
- 单元之间的引用边：[dependency-map.md](dependency-map.md)
