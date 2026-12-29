# 单元地图 · entry

> 定位：根逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/entry.rs`

> 本文是 **entry** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

> 根（组合根 / 内部协议探针 / 守门进程）+ 根共用机制。只有程序入口能用它，**任何单元都不许依赖它**（门禁判定）；
> 它依赖所有人，**任何人都不许依赖它**。启动、探针、守门三个入口各司其职，互不借用；共用装配只在 `src/entry/assembly.rs`。

| 文件 | 职责 |
| --- | --- |
| `src/entry.rs` | 根共用机制的入口：注册装配、探针、产品根规范化与启动期工具链 |
| `src/entry/args.rs` | 内部协议分派：取根前的守门子进程、探针与路由目录，取根后的围栏台账；产品命令不在这里（启动相在 `src/presentation/cli/boot.rs`） |
| `src/entry/portable.rs` | 启动期的便携对账：围栏机器级预授的缺项提示、运行期预授端口（首次授权与运行中开授权共用）；`--setup` 本身是启动相命令（实现在 `system` 单元） |
| `src/entry/cli_handlers.rs` | 组合根显式拼出的转录相 CLI handler 注册表：runtime 的 10 个专门 handler + `human` / `agent` / `engine` 表面通用动作 handler + presentation 的三条会话流 UI handler；`registry()` 一次构造并交给 `boot_tail` 的 `cli::run` / `shell::run_words` |
| `src/entry/boot_tail.rs` | 启动相最后一段：命令行分派、Web 与 CLI 主循环；消费 `Booted` 装配结果并返回退出码 |
| `src/entry/assembly_boot.rs` | 装配主体：端口选型、适配器构造与依赖顺序，产出 `Booted` 与视图盘租约；唯一允许 new 具体适配器的地方 |
| `src/entry/assembly.rs` | 组合根的共用装配：把产品根变成各单元面；端口选型、适配器构造与依赖顺序只在这里落一次 |
| `src/entry/root.rs` | 产品根规范化：纯词法拼接与归一化，取不到当前目录才退回 canonicalize |
| `src/entry/toolchains.rs` | 启动期基础工具链：读 `.tools/toolchains/active.json`，校验目标与相对路径，把项目 bin 前置到 PATH 并设置工具环境；每次启动报告项目内 / 宿主回退（含 Windows 围栏可授权性）/ 缺失；不阻断启动 |
| `src/entry/startup.rs` | 启动事实与首次引导：围栏能力与授权、端口级回环中继的本机结论（落不下去时给出原因与出路，原因词与回执共用 `enum-reason-*`）、Windows 首次授权问答、机器级预授提示、视图盘字母（`resolve_view_letter`：预留字母被占时问人换一个，没有终端就按真实路径启动），以及与 Web 概览共用的 `FenceReport`（没有启动门） |
| `src/entry/web.rs` | Web 通道启动：把围栏事实翻成呈现层结构后交给 `presentation::web::serve` |
| `src/entry/work_endpoint.rs` | 会话 work 受控端点的常驻扫描：为版本化会话树/agent 沙箱起端点、安装宿主/guest CLI、把命令转发给 runtime 句柄 |
| `src/entry/guest_tools_update.rs` | guest 更新频道候选的只读筛选、24h 限频的产品启动异步检查与缓存提醒（`data/.vm/update-check.json`）、`--install-guest-tools` 首次安装入口；实际安装由 `Provision` 的 `guest_tools_install` / `solomni_mini_install` 完成，`solomni system update` 为显式升级入口 |
| `src/bin/solomni-mini.rs` | 第二个独立入口 `solomni-mini`：按 `CommandBook::local_cli_commands` 选编本地命令——filetools 本地执行、work 转发到同一宿主端点；不装配核心 / UI / LLM |
| `src/mini.rs` | solomni-mini 的模块入口：只声明 `filetools`；由 bin 的 `#[path]` 引入 |
| `src/mini/filetools.rs` | solomni-mini 复用产品 filetools 单元原 api / service 的模块包装（同一份实现，不复制命令或文案） |
| `src/main.rs` | 组合根：启动形态、产品根规范化、基础工具链 → 启动相命令（有 `flags.command` 就地执行后退出）→ 启动对账与围栏能力报告 → Windows 首次授权 → 经 `entry::assembly` 装配各单元 → 交给 CLI 或 Web；执行环境在创建会话时选，本层不设全局要求 |
| `src/entry/probes.rs` | 内部协议探针的入口：导出围栏环境与验证、出站 HTTPS、解归档、guest 虚拟根构建、路由目录、本机能力清单 |
| `src/entry/probes/capabilities.rs` | 探针：`--print-host-capabilities`（「本机围栏」策略此刻声明的能力，一行一个稳定 id；判据在 `sandbox::api::host_capabilities`，界面读同一份） |
| `src/entry/probes/fence.rs` | 探针：`--print-fence-env` / `--fence-verify`（围栏环境与机制验证） |
| `src/entry/probes/https.rs` | 探针：`--https-check`（出站 HTTPS） |
| `src/entry/probes/routes.rs` | 探针：`--print-routes`（HTTP 路由目录） |
| `src/entry/probes/unpack.rs` | 探针：`--unpack`（解归档） |
| `src/entry/probes/guest_image.rs` | 隐藏模式 `--build-guest-image`：CI 构建统一 guest 虚拟根（组合根注入 `Fetcher`，转调 provision 的 `detail::guest_image::build_guest_image_artifact`） |
| `src/entry/probes/guest_tools.rs` | 隐藏模式 `--build-guest-tools`：在 Linux CI 从基础虚拟根构建 guest-tools 层，转调 provision 的 `detail::guest_tools::build_guest_tools_artifact` |
| `src/guard.rs` | 守门模式分发：围栏守门（--fence-run）、进程守门（--proc-watchdog）、围栏台账按条处置 |
