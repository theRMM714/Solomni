# kernel（地基库）

> 定位：没有领域语义的机制库；不是层，是依赖图最底层的地基。
> 效力：规范｜核对：2026-12-29｜依据：`crates/kernel/src/kernel/api.rs`、`crates/kernel/src/kernel/detail/io/admit.rs`、`docs/kernel/mechanisms.yaml`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；机制与机制之间的层号在 `docs/kernel/mechanisms.yaml`（门禁 `tests/gates/structure/kernel-mechanisms.js`），分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：运行日志端口、宿主探测端口、**提问端口**（请用户裁决）、**时间**（`clock`：此刻的本机民用时间、到分钟流水戳，以及记时刻用的 `now_secs` / `now_ms`）。
- 管：生成中作业的取消表。
- 管：**内容指纹**（`hash`：SHA-256，`content_hash` / `Sha256` / `is_content_hash`）——版本化、工具读写、运行包与素材指纹共用同一份。
- 管：**路径桥**（`path_bridge`：`PathBridge` / `PathDialect`）——宿主路径与客机路径互译，虚拟机的路径书写与宿主的视图路径共用同一份。
- 管：**字符设备事实**（`tty`：`is_tty` / `size` / `is_dumb`）——本进程的 stdio 是不是终端、多大、是否 `TERM=dumb`；只回答事实，raw mode 与绘制留在呈现层。
- 管：**端口载荷形状**（`contracts`：`ToolOutcome` / `Ask`）与路径的对外书写形式；其余跨层共享形状归 `pure` 单元（`Side` / `TargetSpec` / `JobState` 在 `exec_model`）。
- 管：**外部进程执行**——一次性的 `ProcessRunner` 与长驻的 `SessionHost`；围栏裁决经 `FenceGate` 原样转交，机制不解释裁决的业务变体。
- 管：**长驻子进程的账与回收**（`procs`）。
- 管：**围栏机制**（`confine`）——可达范围、出站网络、进程树、平台实现与 Windows 授权台账。
- 不管：**不认识任何单元 / 呈现层 / 根**。
- 不管：不解释共享形状的业务语义——它不需要知道什么是回合、回复、工具执行。
- 不管：**不决定**可达范围（策略由调用方派生后传入）。

## 入站契约与状态归属

- 入站面：`api`（按对外概念分文件：`fence` / `note` / `run` / `types` / `clock` / `control` / `crypto` / `fs` / `host_probe` / `keyring` / `locus` / `process` / `procs` / `reveal` / `lock` / `actor` / `layout` / `name` / `net` / `admit` / `watch` / `path` / `platform` / `hash` / `path_bridge` / `tty`——见「六、对外面」）、`ports`（`Log`、`HostProbe`、`ToolHandler`、`AskUser`、`PathCodec`、`ProcessRunner`、`SessionHost`、`FenceHost`、`FenceGate`、`UserPath`、`ShellRc`——R12 的例外：全项目共享）、`contracts`（共享形状、围栏描述符、执行回执与回执说明）、`domain`（路径书写、取消表、沙箱模式、回执装配）、`detail`（`clock`、`file_log`、`fs`、`host_probe`、`io`（`env` / `net` / `admit` / `watch`）、`unpack`、`user_path`、`shell_rc`、`process`、`procs`、`session`、`i18n`、`confine`：门面 + `job` / `ledger` / `paths` / `prep`）。
- `AskUser` 是「需要用户裁决的机制请用户裁决」的**唯一**入口（`crates/kernel/src/kernel/ports.rs`），工具执行层、围栏与常驻服务的操作定义差异卡都用它。
  - 形状：`ask(问题) -> 选项 id`，**阻塞**。
  - `halt(为什么)` = 停会话 + 落警告；调用方只在有可回答前端时用它，没有前端按 fail-closed 收场。
  - 实现在回合状态侧（`src/units/business/turn_state/domain/ask.rs` 的 `SessionAsk`），走会话的**统一裁决通道**——见 [docs/session/session-model.md](../session/session-model.md) 的「请用户裁决」。
- 状态归属：取消表、围栏台账与进程账都在本单元机制侧维护，业务状态不在此。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：（无——依赖图最底层或纯领域）
- 谁在用我：`runtime`、`llm`、`modules`、`prompt`、`registry`、`residents`、`session`、`tools`、`vm`、`workspace`

## 一、围栏落点：必要与可选

- 授权（写目录 ACL）只有 Windows 的容器围栏需要：外层进程一次性把「可达范围」逐条授给容器身份，落点清单由 `grant_targets` 从**计划**推出。**必要 / 可选的判据只有一处**：`crates/kernel/src/kernel/detail/confine/prep.rs` 的 `FencePart::necessary`。`FencePart` 是**实现层词汇**，不出现在对外契约里：调用方只拿 `FenceBlocked`。
- 必要（缺了这次命令在容器里起不来，或这次执行根本做不了该做的事）：

| 落点 | 缺了会怎样 |
| --- | --- |
| 解释器安装目录 | 容器里连解释器都起不来 |
| 模块目录 | 工具脚本与它的依赖在这里（只读子树）；命令的 cwd 落在私有沙箱或这个子树里 |
| 私有沙箱 | `HOME` / `TEMP` 的落点，也是容器临时目录的父目录：进程连临时文件都落不下 |
| 其余数据边界（共享主副本、模块私有区） | 这次执行要读写的根：读不到输入、写不进产物 |
| 容器身份 / 授权台账 | 围栏本身的前提（派生不出身份、台账落不下就先不动本机权限项） |
| 落点的完整性标签 | 高于容器令牌且带「不许向上写」时，DACL 授权再对容器也写不进：授权会报成功、命令却落不下产物 |

- 可选（缺了命令照跑，只是可达范围小一点）：
  - 会话只读面（沙箱、模块目录、工具链）的组成与「读外部目录先纳入当前工作树或绑工作区外部根」的规则以 [permission/README.md](../permission/README.md) 的「固定授予」为准；这里只把它作为可选的 `AuthorizedRead` 落点授给容器。
  - 数据边界父目录的只读属性（容器里判「这个目录在不在」用它；缺了会让模块自己的「父目录不存在就先建」走偏，那是命令自己的报错，不是围栏失守）。
  - 不存在的落点（私有区建不出来的模块、派生与执行之间的竞态）：跳过，不进结论。
- 行为：
  - **预检失败不写**：解释器根不可授权时直接给出必要落点缺失，不产生「写一半 / 回滚」的状态；回执只写真身路径。
  - **必要落点授不上：不许降级**。工具层的围栏裁决（`src/units/business/sandbox/service/fence.rs` 的 `ToolFenceGate`）经统一裁决通道（见 [session-model.md](../session/session-model.md) 的「请用户裁决」）推一条消息：哪一环、哪个目录、缺什么前提、怎么补。两条选项：`fence_unfenced_once`（本轮无围栏跑一次，回执与 stderr 如实标为无围栏）/ `fence_abort`（放弃这次调用）。没有默认项，没人答就是没放行；用户拒绝、没人答、用户按停止一律**不执行**（fail-closed）；回执把「用户拒绝」与「没人答」分开写清楚。
  - **构不出可用选项时不发起裁决**（契约禁止置灰）：裁决端口回 `AskOutcome::NoOptions` 并落一条 `Notice`，停不停由发起方定——有可回答前端就自己停掉会话，没有前端只如实拒绝这次调用（`src/units/business/sandbox/service/fence.rs`）。
  - **可选落点授不上只记事实**：留一条 stderr 脚印，不牵动这次执行。
- **视图盘是用户态单元**（仅 Windows）：盘符分配、字母预留与记录台账在 `units/business/viewdrive`（见 [docs/viewdrive](../viewdrive/README.md)）；内核只经 `kernel::contracts::view` 读当前 `ViewSpec`（盘符 + 真实根），围栏与容器启动按它换算路径。
- **授权主体（仅 Windows）**：本产品写的 ACE 一律授给**本产品的能力 SID**（`solomni.fence.baseline`，`crates/kernel/src/kernel/detail/container/windows.rs`），不用 `ALL APPLICATION PACKAGES` 当授权主体——那等于把读权限下放给本机所有 AppContainer 应用。系统目录自带的 AAPP 只读 ACE 不是本产品写的、也改不动：解释器预检两个主体都认，但只有能力 SID 那条算「我们已授」。真机判据：`tests/windows/probes/capability.rs` 的 `capability_sid_is_grantable_and_not_blanket`。
- **机器级一次性预授（仅 Windows）**：`--setup=fence`（或首次授权成功后自动一次）把三类落点一次写掉——产品根上的一条继承读属性（授给本产品能力 SID，产品根之外的祖先不写）、`.tools/`、`data/runtimes/` 与 `modules/` 的递归只读。预授成功后把 `sandbox.machine.windows.write_acl` 记进设置（预授失败就不记）；之后 `prepare_fence` 对这些落点全部命中已有 ACE、零写入。机器级条目不随会话回收，撤除走 `--fence-clean` 或按条撤销（入口 `crates/kernel/src/kernel/detail/confine/windows/machine.rs`，门面 `crates/kernel/src/kernel/detail/confine/prep.rs`）。
- **三类根（仅 Windows）**：① **可信执行基座**——产品内工具链（`.tools/`）、运行包（`data/runtimes/<包>`）与模块代码（`modules/`）是只读二进制，一次性授给本产品能力 SID，按机器级归属记台账（`scope=machine`、无归属，启动对账不回收、跨会话复用），不进容器身份；② **受保护数据**——私有沙箱按计划里的授予授给容器身份，模块私有区（`data/modules/<id>/userdata`）按每模块能力授给机器级条目；③ 系统基线（`C:\Windows` 等）。工具链不进按次计划。
- **容器临时目录先建**（仅 Windows）：授权前在私有沙箱下建好容器临时目录（AppContainer 的临时目录 API 不读 TMP/TEMP，缺了编译器这类程序直接中止）；它在私有沙箱之下，递归 ACE 覆盖它，不单列一条授权。
- **未授权只影响本机围栏档**（仅 Windows）：没开 `sandbox.machine.windows.write_acl` 时外层不写权限项，容器围栏不装；本机围栏策略在创建会话时被判为不可用，`none` 不受影响。Linux / macOS 没有外层授权这一步，围栏照常装。
- **启动只报事实（组合根）**：没有全局要求，也没有启动门或进程级降级。组合根只打印「本机能力：文件系统 / 断网 / 进程树」与「容器授权」（`src/main.rs`、`src/entry/startup.rs`）；要什么由创建会话时选的执行环境策略决定，本机装不上的策略在创建时拒绝，界面标不可用并给原因。首次授权（没有 `settings.yaml`、Windows、TTY）只问一次写 ACL；之后启动只做只读对账，缺项只提示 `--setup=fence`，不阻断。
- **不声称失败原因**：越界拒绝发生在工具子进程内部，守门进程只看得到退出码与被本地化的 OS 文案。回执因此**不写"被围栏拒绝"之类因果**，只交退出码。守门进程自己知道的两件事不在此列：这次围栏有没有真的装上、按策略拒绝执行——两者经结构化回报交出结论（见「二、工具进程与守门协议」），回执按项给 `fence.degraded.*` / `fence.refused`；围栏确实装上了、工具又失败时，再补一条 `fence.scope` 正向声明可达范围。
- **意图与实现分家**：上层只交 `FencePlan`（`agent` / `lease` / `home` / `cwd` / `grants` / `net`）。每条授予是 `Grant { path, access, reach }`：
  - `access` 只有 `Read` / `Write` 两档——写蕴含读与执行；
  - `reach` 只有 `Dir`（只这一层）/ `Tree`（整棵子树）——只有 Windows 的 DACL 能如实表达「不递归」，Landlock 按子树落实（如实放宽，不假装精确；落实见 `crates/kernel/src/kernel/detail/acl/windows/target.rs` 与 `crates/kernel/src/kernel/detail/confine/linux.rs`）；
  - `home` 隐含一条「写整棵子树」的授予（私有沙箱、`HOME` / `TEMP`、容器临时目录都在它下面），不再重复进 `grants`。
- 平台差异全部收在 `crates/kernel/src/kernel/detail/confine.rs` 的 `trait Confine` 的四个实现里：Linux 落成 Landlock + seccomp，macOS 落成 seatbelt profile，Windows 落成 AppContainer + 目录 ACL，其它平台如实降级。**上层代码里没有围栏的 `cfg(windows)` 分支**。「先把授权写进本机」这一步只有 Windows 有（Unix 的围栏在守门进程里自足），它是 Windows 后端自己的入口 `prepare_fence`（`crates/kernel/src/kernel/detail/confine/windows.rs`），不占 trait 的位置。
- **启动对账只回收归属明确已死的条目**：`reconcile` 走台账，不做无归属的孤儿清扫；孤儿清扫只在用户手动的 `--fence-clean`。台账里的机器级条目（`scope = machine`、没有归属）按设计不回收：它们授给本产品能力 SID、跨会话复用。台账之外的本程序 profile 以「只报告、不自动删」列出来，处置入口同样是 `--fence-clean`（`crates/kernel/src/kernel/detail/ledger/windows/liveness.rs`）。
- **台账写事务串行**：每条授权 / profile 带**归属**（pid + 进程创建时刻 + 会话租约），台账落在 `data/state/fence-grants.json`；写事务用进程内互斥 + 跨进程文件锁，两个进程不会同时改同一份台账。
- **身份按会话与 agent、生命周期按会话**：Windows 的容器身份 = `会话租约 + agent`（`home` / `cwd` / 每条授予 / net 都不参与）——同一会话换模块、换 cwd、切网络档复用身份；可达范围由按次 ACE 与模块数据能力表达。授权由会话持有：调用结束不释放，会话改配 / 删除时按会话租约撤 ACE、删 profile；残留由启动对账按死归属回收。一次性调用（构建 / 独立模块工具）没有会话，各自唯一租约，跑完即释放。AppContainer 是同一用户内的 DACL 隔离，不是跨用户安全边界（`crates/kernel/src/kernel/detail/container/windows.rs`）。
- **容器 profile 建删跨进程串行（仅 Windows）**：同一 profile 名的 `CreateAppContainerProfile` 与 `DeleteAppContainerProfile` 在同一把跨进程文件锁内执行（锁只罩这一次系统调用）。锁键 = 本用户 + profile 名（大小写折叠后 FNV-1a 64），锁文件落在本用户 profile 目录下的 `AppData/Local/Solomni/fence/locks`、用完不删（删锁会与持锁方竞态）——按用户落点而不是按产品根，覆盖同一用户的跨登录会话进程；落点由当前进程令牌的用户 profile 目录推出（`GetUserProfileDirectoryW`），不读也不依赖 `USERPROFILE` / `LOCALAPPDATA` 环境变量（守门进程里它们被改写到 agent 私有沙箱，`SHGetKnownFolderPath` 会按环境展开用户 Shell 文件夹而取不到）。`E_ACCESSDENIED` 仍是环境受限（`env-blocked` / `env-unavailable`）；锁拿不到 / 等超时带 `PROFILE_LOCK_FAILED_MARK`，按机制失败（`broken`）处理，不冒充环境结论、不静默放行。**锁序**：台账锁只罩台账读写与分类 / 备份 / 销账，台账锁内不调用 `ensure_profile` / `delete_profile`；profile 锁只罩一次建 / 删系统调用，锁内也不拿台账锁（`ensure_profile` 返回后才 `record_profile`，删 profile 在台账锁外，`catalog.rs` 的按条删除先删后锁台账，`reconcile.rs` 的启动对账分三阶段、删 profile 不持台账锁），两把锁不嵌套（`crates/kernel/src/kernel/detail/container/windows/profile_lock.rs`）。

## 二、工具进程与守门协议

- 一次工具执行（`ProcessRunner` 的实现 `ProcTools`）：
  - 外层用**当前程序自己**当守门进程：`--fence-run <FenceJob JSON> -- <命令>`。
  - `FenceJob` = `FencePlan` + `prepared`（外层是否已写完本机授权）+ `product_home`（产品私有区，容器 profile 的台账落点）+ `policy`（本进程的强制项与降级许可）+ `report`（回报文件路径）+ `channel`（点名的回报通道，形如 `fd:3`）；扁平成一个 JSON 传给守门进程。`product_home` 不叫 `home`：`FencePlan.home` 是 agent 的私有沙箱，两者不是一回事。
  - **守门进程的结论走一条只写不读的独立通道，且通道必须由作业点名**：Unix 给 `FenceJob.channel`（`fd:<n>`），Windows 主路径给 `FenceJob.report`（回报文件）。**没点名就是没有通道**——守门侧不得因为某个 fd 号恰好可用就去接手。协议是一行一个 JSON 对象（`{"v":1,"e":…}`），读侧忽略不认识的成员与事件、版本不符整行跳过：`degraded` / `refused` 带 `piece`（`fs` / `net` / `tree`）与闭集 `cause`（`unavailable` / `rules-rejected` / `profile-rejected` / `env-blocked` / `no-relay` / `broken`），`exec` 表示命令真的起来了，`enforced` 表示这次要求的围栏真的都装上了——正向边界声明（`fence.scope`）只认它，不从「没有降级」的缺席反推。父进程把 `degraded` / `refused` 译成回执说明（`fence.degraded.fs` / `.net` / `.tree` / `fence.refused`），`enforced` + 工具失败时补一条 `fence.scope`；`exec` 是「命令跑过」的唯一凭据（`crates/kernel/src/kernel/detail/confine/report.rs`、`crates/kernel/src/kernel/detail/process.rs`）。
  - **守门进程不往工具 stderr 写面向用户的话**：那条 stderr 与工具自己的 stderr 同管道、会原样进回执。降级 / 拒绝只走上面那条通道；`--fence-verify` 的判定与排障输出留在开发者通道（生产不设开关就不打）。
  - 命令作为**一个 argv** 交给守门进程，外层不拼 shell；模块工具的参数 JSON 经 stdin 送进工具进程，不进命令行；shell 的脚本自身经 stdin（Unix）或临时 `.ps1`（Windows）送达。
  - 守门进程用系统 shell 执行模块作者写的命令行（`sh -c` / `cmd /C`）——命令行是模块声明的一部分。Windows 的 shell 脚本经 PowerShell 执行，最后一次原生命令的退出码就是回执退出码（显式 `exit N` 优先）。
  - **容器里的程序名先相对化**（仅 Windows）：AppContainer 下绝对路径的程序会被拒；执行前把程序名解析并改写成相对 cwd 的路径（同卷才改，裸名按容器里生效的 PATH / PATHEXT 解析，跨卷或解析不出则原样）。参数里的路径不动。
  - 环境白名单：外层清空环境，只注入 `fence_env`（PATH / PATHEXT / 系统根 / LANG / TZ 等；shell 的 `HOME` / `TEMP` 指向该 agent 私有沙箱，模块工具的 `HOME` / `TEMP` 指向该模块 userdata）与模块隐秘字段；其它环境与凭据不进工具进程。Windows 容器里注入项按名字重新拼环境块：`FenceJob.env_keys` 只带变量名，值从守门进程环境取，不进 argv / 作业 JSON。
  - `SOLOMNI_FENCE_SCOPE` 是 `fence_env` 附的只读范围快照（JSON：read / write 的允许根），只供 filetools 把越界 OS 拒绝改判 `FS_OUTSIDE` 并报允许的根；不是授权来源。无围栏 / 降级执行前要剥掉这份上下文，不能拿计划范围冒充生效围栏（`crates/kernel/src/kernel/detail/launch.rs`、`crates/kernel/src/kernel/detail/process.rs`）。
  - **围栏是固定并集，没有按权限项的分支**（派生在 `src/units/business/sandbox/domain/fence.rs`）：shell 把 agent 私有沙箱设为 `home`（隐含写授予）；模块工具把该模块 userdata 设为 `home`，agent 私有沙箱另以写授予给出，全部模块目录是只读子树；`net` 沿用 base 的 `AccessPlan.net`；版本化工作区的主副本永不进围栏（模型要读它先由工作树工具检出到当前沙箱）；plain 工作区没有分离的主副本，`home` 就是共享工作树、整棵可写进围栏。`for_session` 用同一套并集作会话 base，撤权走会话租约，不用于按次派生。
  - **shell 的一次执行**：`run_shell` 走同一个守门进程；`timeout_secs` 是本次的，到点或取消旗置位都杀整棵树；输出原样交回（模型可见的截断由工具层的回执预算统一施加），落点与本次耗时由工具层补成说明（码 `shell.place` / `shell.place.prep`）；强制项来自会话 `AccessPlan` 编译出的 `FenceRunPolicy`，装不上就按策略拒绝。
  - **VM guest 的 per-call 断网与超时**：guest helper 按策略断网、按 `GuestRun.timeout_secs` 杀树，失败 fail-closed，不静默降级；guest 输出按 `GuestRun.output_limit` 截断（见 [docs/vm/README.md](../vm/README.md)）。
  - **本机回环的一次性放行（Windows / Linux）**：`net = Local { ports }` 时容器里只留回环，宿主按端口清单中继传帧、不走公网；端口清单与「产品自己的端口」都在宿主侧判（帧协议与判据在 `crates/kernel/src/kernel/detail/container/relay.rs`）。本档不许降级：中继起不来即以 `FENCE_FAILED` 拒绝，否则等于把回环全通给容器（`crates/kernel/src/kernel/detail/confine/job.rs` 的 `local_relay` 判定）。
  - 收尾：stdout / stderr 分别读；模块工具有默认超时（`ProcTools::timeout`），shell 用本次 `timeout_secs`；到时连根杀树；输出原样交回——机制层不做模型可见的截断，预算唯一在 `src/units/pure/exec_model/domain/budget.rs`。超时与机制失败记成回执说明的码；围栏裁决的文案归工具层，机制不硬编码。
- 围栏装不上（本机不支持 / 容器起不来）：`FenceRunPolicy` 要求的那几项没满足且 `allow_degraded=false` 时，守门进程以 `FENCE_FAILED` **拒绝执行**；`unfenced=true`（创建时选了无沙箱并确认风险）则直接不做 OS 围栏——这是创建时的会话级选择，不逐次写进回执；逐次裁决的「本轮无围栏跑一次」仍会在回执注明。Linux 的文件系统与网络两项独立判定，一项装不上不影响另一项。
  - Windows 外层未授权（`sandbox.machine.windows.write_acl=false`）：容器不装；本机围栏策略在创建会话时即判不可用。出站网络随会话 `AccessPlan.net`，不存在全局网络开关。
  - Windows 未授权时段先自检（`confine::verify`）：`EnvUnavailable` = 本机不支持，降级照跑；`Broken` = 自检说机制有效却装不上，**拒绝执行**，不按无围栏跑。
  - 固定退出码 `111`（`FENCE_FAILED`）用于：`FenceJob` JSON 非法、守门进程里工具命令起不来、工具被信号结束拿不到退出码，或 `FenceRunPolicy` 要求强制而机制装不上。工具自己也可能以 111 退出，所以父进程不单看退出码：通道里有 `exec`（命令跑过）就不产 `fence.failed`。
  - 围栏确实生效（守门进程发了 `enforced`）且工具非零退出：回执照旧交退出码（`shell.exit` / `shell.signal`），并补一条 `fence.scope` 正向声明这次的可达范围——只给机器可读的事实（`write` = 可写根清单、`read` = 只读根个数、`net` = `off` / `public` / `local`），明说非零退出不代表越界被拒，不断言本次确被拒。无沙箱或任一项降级时不带这条声明——没有 `enforced` 就没有范围可说。
- 平台差异：

| 平台 | 文件系统 | 出站网络 | 机制 |
| --- | --- | --- | --- |
| Linux | Landlock（运行基线 / 系统只读区只读，`/dev/null` 例外可写；基线与 guest 共用 `crates/kernel/src/kernel/contracts/fence.rs` 的 `LINUX_READ_ONLY_BASELINE`；其余按计划的授予；内核不支持或规则被拒时如实降级） | 按 `net`（真 = 不装网络过滤器；假 = seccomp 拒绝非 AF_UNIX / AF_NETLINK socket；`Local` = 只留回环的 netns + 端口级中继，不装 socket 过滤器） | 守门进程内装 Landlock 与 seccomp；`Local` 档由守门进程在 netns 里起中继、宿主侧按端口转发 |
| macOS | seatbelt（失效时如实降级） | 按 `net`（真 = 放行 `network-outbound`；假 = 拒绝 `network*`） | 守门进程内装 seatbelt |
| Windows | AppContainer（外层 `prepare_fence` 把可达范围写进目录 ACL） | 按 `net`（真 = 授 `internetClient` 公网出站；假 = 不授） | 守门进程建容器 profile 并在容器内跑；作业对象管进程树与进程数上限 |
| 其它 | 无（如实降级） | 无 | 只有超时与整棵树终止 |

- 三平台同一口径：Linux 只读运行基线 + PATH 解析、Windows 按落点授权、macOS seatbelt；模块作者向结论见 [docs/agentloop/tools-and-roles.md](../agentloop/tools-and-roles.md) 的「工具进程边界」与「路径模型」。
- **网络边界**：没有全局开关；会话 `AccessPlan.net`（由执行环境策略与权限档在创建时编译）决定这一趟。平台落点：Windows 授 `internetClient`（只放公网出站，不授 private network / loopback）；macOS `net=true` 放行 `network-outbound`（入站与绑定仍拒绝），`net=false` 拒绝 `network*`；Linux `net=true` 不装网络过滤器（不限制入站 / 绑定，这是与 Windows / macOS 的平台差异），`net=false` 用 seccomp 拒绝非 AF_UNIX / AF_NETLINK socket，`net=Local` 走 netns + 端口级中继。Linux 建不出 netns 时 `net_local_ports` 不声明（清单在 `src/units/business/sandbox/domain/host_exec.rs` 的 `host_capabilities`，与 `--print-host-capabilities` 同源）、`Local` 档拒绝执行，并把原因与用户可执行的出路一并交出：回执补一条 `fence.mech.unavailable`（`crates/kernel/src/kernel/detail/process.rs`）、启动报告单列一行（`src/entry/startup.rs`），出路两条见 [permission 门户](../permission/README.md)。
- 进程树：超时 / 退出时杀整棵进程树——Unix 按独立进程组，Windows 按守门进程的作业对象（守门进程一死整棵树随之消亡）。
- **启动报告只报本机能力**（见 `src/main.rs`）：`sandbox.machine.windows.write_acl` 只决定 Windows 是否写目录 ACL，Linux / macOS 的围栏在守门进程里自足。每次执行的强制项由会话策略给出，没有「本次实际」的全局要求可报。
- **按次要求与降级**：`FenceJob.policy`（`FenceRunPolicy`）携带 `require_fs` / `require_net` / `require_tree` / `require_env` / `allow_degraded` / `unfenced`，由 `AccessPlan` 编译；机制装不上时，`allow_degraded=false` 一律以 `FENCE_FAILED` 拒绝（所有平台一致，`crates/kernel/src/kernel/detail/process.rs`），策略允许降级才继续。是否允许降级是会话级事实，不落全局设置。降级与拒绝各产一条结构化事件（`fence.degraded.*` 是 Warning，`fence.refused` 是 Error），`allow_degraded` 只决定跑不跑、不改结论。

## 三、长驻子进程的账与回收（`procs`）

- 账本（`data/state/processes.json`，`ProcessBook`）：
  - 一条登记：`pid` / `since`（unix 秒，只作呈现与先后判断）/ `purpose` / `owner` / `marker`（命令行里应出现的标记）/ `created`（身份）/ `guard_note`（父死子亡没挂上的原因，空 = 挂上了）。
  - 身份按平台用**能证明的判据**：Unix 是命令行里的 `marker`，Windows 是进程创建时间 `created`。
  - `purpose` 的当前取值：`guest`（QEMU）、`share:smb`、`share:virtiofs`、`resident`（常驻服务的守门进程）。
  - `owner`：QEMU 记租约；共享 helper 记落点（首个挂载 / guest）；常驻服务记 `resident/<模块>/<服务>`。
  - 同一 pid 只留最新一条；`list` 按 `(since, pid)` 升序。
- 施工面（`crates/kernel/src/kernel/detail/procs/spawn.rs`）：单元只经 `kernel::api::process::{Spawn, Stream, spawn, Daemon}` 起长驻子进程，`spawn` 一次办完进程组长与父死子亡、stderr 常驻抽干、接线与读身份、登记进账本；命令行怎么拼、就绪判据、优雅停机与重启策略仍留给单元。
  - `Spawn` 的形状：`program` / `args` / `cwd` / `clear_env` / `env`（逐条给）/ 三路流（`Null` / `Inherit` / `Piped`）/ `tail`（留几行 stderr）/ `echo_stderr`（每行转写：进日志、上控制台）/ 账上身份（`purpose` / `owner` / `marker`）/ `book`。
  - 拿到的 `Daemon`：`try_wait` / `wait_exit` / `stderr_tail` / `take_stdin` / `take_stdout` / `stop`；**丢掉即收掉**（按进程组或整棵树），收场同时销账。`stop` 幂等。
  - stderr 只有 `Piped` 才抽干（常驻线程，管道写满会把子进程卡住）；尾行容量有界，只留尾部。
- **父死子亡**：长驻子进程绑定「核心死则子进程收掉」的平台机制；挂不上只记一条事实（账上 `guard_note`）并交回调用方，**不阻断启动**——`--doctor` 与界面据此把该条标成「核心被强杀会留下孤儿」，下次启动对账再按身份收掉它。
- 启动对账（`ProcessBook::reconcile`，组合根在会话开工前跑一次）：进程已不在的删掉条目；还在的按**能证明的身份**核对——对得上才收掉，对不上按 pid 已被复用作废条目；身份证据不足的只报不动手。报告三项：`dropped` / `killed` / `alive`。
- 存活探测与终止：
  - 存活探测只有一处实现：`crates/kernel/src/kernel/detail/procs.rs` 的 `presence(pid) -> Presence`（`Live` / `Dead` / `Unknown`，`Unknown` 只表示权限不足探不到）。`alive` 只是 `presence == Live` 的简写。
  - **三态由调用方解释**，因为两边的保守方向相反：进程账要回收，探不到按死处理；视图盘回收要留住正在用的盘符，探不到按活着处理。
  - 归属证据（创建时刻 / 命令行标记）才是身份判据；`presence` 只回答「这个 pid 还在不在」，不用来认亲。
  - 终止按平台收整棵树：Unix 按进程组先 TERM 再 KILL，Windows 连树终止。
- 接线点：
  - QEMU 引擎、SMB helper、virtiofsd 在起进程处只调一次 `spawn(Spawn{…})`（各单元自己的 argv、就绪判据与停机语义仍在原地）；销毁时 `Daemon::stop`，或直接丢掉句柄。
  - 常驻服务的守门进程（`crates/kernel/src/kernel/detail/service.rs` 的 `ServiceProcesses::open`）走同一处施工面（`purpose = resident`），登记进同一份账本：会话收掉时注销，核心被强杀留下的孤儿由启动对账按身份收掉。
  - 观测：`--doctor` 的 `processes` 与 `GET /api/processes` 读同一份账本，每条带 `orphanRisk` / `guardNote`；覆盖 QEMU、共享 helper 与常驻服务守门进程。

## 四、运行日志（`Log` 端口）

- `crates/kernel/src/kernel/ports.rs` 定义 `Log`（`debug` / `info` / `warn` / `error` / `purge`）与 `LogLevel`，业务只**调用**；落盘机制在 `crates/kernel/src/kernel/detail/file_log.rs`。
- **旧日志只经 `purge` 删**：清理整类日志时由 `Log::purge(name)` 删，本次运行那份拒删；`Log` 的默认实现不删，无声日志与测试替身因此没有盘可动。业务单元不自己删日志文件。
- **唯一实例**：组合根创建一个日志实例并注入协调业务与呈现层；测试用 `NoopLog`。sink 的组成与级别阈值见 [state.md](../architecture/state.md) 的「运行日志」。
- **按运行分文件**：每次运行在数据根 `data/logs/` 下按时间戳建一个 `.log` 文件；`data/logs/` 不入库。一次运行的因果链在同一份文件里，排查不跨文件拼。
- **时间戳取本机时区**：文件名与行首时刻都由 `clock` 机制给出（`crates/kernel/src/kernel/detail/clock.rs`）。
- **关键节点必须埋点**：通道降级、HTTP 失败、会话动作失败、装配失败、工具执行异常（端口在 `crates/kernel/src/kernel/ports.rs`）。出问题时**看日志定因**，不靠推理猜。

## 五、机制分层（`mechanisms.yaml`）

- 按**机制**归层，一个机制管一种机制：`contracts/<名>`（共享形状）、`domain/<名>`（纯逻辑）、`detail/<名>`（实现）、`ports`（全项目共享的出站面）。表在 `docs/kernel/mechanisms.yaml`（机制与层号的唯一权威），判据在 `tests/gates/structure/kernel-mechanisms.js`。
- 三条硬判：盘上每个机制都要归层、表里的机制也要在盘上；依赖边只许指向严格更低层（**同层互依赖判红**）；声明层号 == 按现有依赖重算的层号。第四条是环：机制之间成环时只报环路径，不拿层号糊过去。
- 围栏这一族按职责切成五个机制，每个只依赖下一层：`launch`（命令怎么起）、`container`（容器身份与容器内拉起）、`acl`（逐路径授权与完整性标签）、`ledger`（授权台账与按条回收）、`confine`（编排与平台后端的策略判据）。
- 动过一条边就 `node tests/gates/structure/kernel-mechanisms.js --write` 重算全表；不想抬层就消掉那条边。层级理由写在 diff 里，不在散文里。
- 粒度区别：单元（`units.yaml`）按业务用例切、可以互相调用对方的 `api`；机制（本表）没有业务语义、只许单向。机制不因调用方多就升格成单元。
- 第五条判据：内核内部只走机制路径，不经 `api` 面（见「六、对外面」）。

## 六、对外面（`api/`）

- 一个文件一个**对外概念**：`crates/kernel/src/kernel/api.rs` 只声明模块，条目在各面文件里重导出。面是单元与装配层取形状与机制的唯一入口（`crate::kernel::api::<面>::<条目>`）。
- **内核内部不经此面**：机制之间直取所属机制（`crate::kernel::contracts|domain|detail::<机制>::…`）。判据是 `tests/gates/structure/kernel-mechanisms.js` 的第五条——`crates/kernel/src/kernel` 下（除 `api/` 面自身）出现 `kernel::api` 就判红。
  - 理由一：面是给外面的形状，不是内部捷径；内部绕道面会让面与实现互相牵制（改一个条目的归属要连着改面）。
  - 理由二：绕道 `api` 的依赖在机制表里是**隐形**的（`api` 不是机制，边扫不到）；直取机制后机制边才如实，层号才是事实。
- 同名机制合成一面：`contracts/fence` 与 `domain/fence` 都在 `api::fence`（描述符与沙箱策略是同一个对外概念）；模块型条目整模块重导出，保住 `api::layout::home(…)` / `api::i18n::render(…)` 的书写。
- 新增一个对外条目：先落进所属机制，再在对应面里重导出；**新开一个面**要同步 `docs/kernel/unit-map.md` 与本页。眼下没有外部调用方的条目用 `#[allow(unused_imports)]` 显式放行并写理由，不从出口删掉——出口少一个，契约就悄悄漂了。

## 七、IO 原语（`detail/io`）

- **只有一份实现，不做端口**：出站网络与进程环境落在 `crates/kernel/src/kernel/detail/io/`，单元经 `kernel::api::net` / `kernel::api::env` 取用；平台差异收在 `crates/kernel/src/kernel/detail/io/net/backend/`。判据与理由见 [ports.md](../architecture/ports.md) 的「IO 原语不画端口」。
- **变更提示**：`crates/kernel/src/kernel/detail/io/watch.rs` 是文件/目录变更提示的唯一实现（`notify` 原生订阅 + 路径过滤/合并防抖 + 最长等待 + 降级周期节拍 + 重试重建 + 取消/Drop 回收），对外经 `kernel::api::watch` 提供 `WatchHint { full, structural, paths, structural_paths }`；提示与候选路径都只表示“可能变了”，不是事实。周期、后端报错、溢出（rescan）、无路径事件与待合并路径超过上限（256）发 `full: true` 要求全量对账；结构事件保留路径与结构标志/结构路径子集，供消费方判定局部重载还是全量兜底；原生事件路径仅在过滤后用于可能的局部刷新，无法明确局部定位时消费方仍全量兜底。原生订阅不可用、报错或溢出时 `is_degraded()` 为真并继续按降级间隔发提示，消费方自己做有界对账与恢复。
- **出站**：ureq 与 reqwest 两条通道共用一份平台 TLS 决策（`crates/kernel/src/kernel/detail/io/net/backend.rs`），连接 / 总超时预算在 `crates/kernel/src/kernel/detail/io/net/outbound.rs`；不判 4xx/5xx 与重试（那是供应商语义，留单元）。
- **并发准入**：`crates/kernel/src/kernel/detail/io/admit.rs` 管三本账（出站 / 一次性进程 / 回环），交互与后台两条车道、有界排队与结构化拒绝；出站经 `kernel::api::admit` 取名额，进程与回环由机制在调用点内部取，`Permit` / `LoopGuard` 丢掉即还，配额由组合根装一次（`install`）并可热更新。
- **入站回环**：`crates/kernel/src/kernel/detail/io/net/loopback.rs` 的 `serve(port, max_body, purpose, handler)` 只绑 `127.0.0.1`，请求体超过上限或不是 UTF-8 就直接回 400（handler 见不到坏 body）；端口按 `purpose` 登记（同端口再绑点名先占者），同时在飞请求到上限直接回 503。交出 `Loopback`（`port` / `url` / `stop`，丢掉即收）。呈现层的转录中心与虚拟机的 cloud-init 种子服务都走它，`tiny_http` 的类型不出这一层。
- **回环 TCP**：`crates/kernel/src/kernel/detail/io/net/tcp.rs` 的 `reserve_port`（先占后放，只压小碰撞面、不作保留）、`dial`（唯一写死回环客户端地址处）、`await_loopback`（就绪轮询 + `gone` 回调，让调用方把「对端已死」说成自己的话）。
- **进程环境**：`crates/kernel/src/kernel/detail/io/env.rs` 是唯一读取面——`var` / `os` 两个原语 + 具名宿主事实（PATH、PATHEXT、SystemRoot、LOCALAPPDATA、可执行文件、临时目录）。`std::env::` 只许在它、`src/main.rs`、`src/entry/` 与 `src/presentation/`（终端能力探测）出现，其余经机制——门禁 `structure/env-surface` 判。
- **内核不认识产品**：IO 层只提供原语，产品名与它的 argv / 配置文件名留在单元（门禁 `structure/kernel-products`）。

## 八、文件事务与宿主程序

- **写盘只经 `kernel::api::fs`（转发 `solomni_fs::fs`）**：`write` / `write_private` / `append` / `stream_into` / `transact_with` 提供锁内事务——版本比对与发布在同一把锁里，失败整体回滚，调用方无需再查一遍旧版本（`crates/fs/src/fs/detail.rs`）。
- **锁目录由组合根装一次**：装配期调 `install_lock_space`（`src/main.rs`）；调用方不拼锁名、不猜锁文件放哪（键由落点身份派生，同一物理对象同键）。显式传入锁空间仍优先，测试据此换等待上限。
- **宿主程序只经 `kernel::api::process::run_to_end`**（`Run` / `Done`）：等到底、超时杀整棵树、输出保留字节、可送 stdin；`Run` 带 `owner`，走后台并发名额。单元里「跑一个外部程序到结束」都走它。会话内的执行不走这里——那由 `sandbox` 的执行端口按策略开句柄。
- **拉起宿主文件管理器只经 `kernel::api::reveal::reveal_in_folder`**：fire-and-forget 定位到目录，前置判存在且是目录、拉起不看退出码；opener 不是产品子进程——不进进程账、不父死子亡。与 `run_to_end` 的分工：后者是「跑一个外部程序到结束并收输出」。
- **文件工具不进内核**：`solomni-filetools`（`crates/filetools`）是产品无关的文件工具库与独立 CLI，命令与版本契约都在那里；写类命令复用 `solomni-fs` 的锁内事务，纯文本差异经 `solomni-diff`（`crates/diff`），不经过 agent 工具面（细节在 [../agentloop/tools-and-roles.md](../agentloop/tools-and-roles.md) 的「文件工具」）。
- **策略不进内核**：能不能写、写什么内容归 `workbench`；版本语义归 `versions`；围栏与可达域归 `detail/confine`。内核只答「怎么安全地写、怎么安全地跑」。
- 两个面各有一条门禁：`structure/fs-surface`（除 `crates/kernel/src/kernel/` 外不许 `std::fs` 变更原语与 `File::create` / `OpenOptions::new`）、`structure/process-surface`（除 `crates/kernel/src/kernel/` 外不许 `std::process::Command::new`）。判据在 `tests/gates/structure/`，清单见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 改动本单元时必须同步

- 共享形状（R6）一改，所有使用者同改；路径拼接规则见 `rules/architecture/rust-dev.md` 的「跨平台机制」（禁止把分隔符写进字符串）。
- 平台专属代码本地不编译——`FencePlan` 字面量必须写全字段（跨平台字面量门禁，`crates/kernel/src/kernel/contracts/fence.rs`）；改围栏 → `tests/<平台>/` 探针。
- 围栏的写后核对与回滚在 `crates/kernel/src/kernel/detail/acl/windows/verify.rs`、台账在 `crates/kernel/src/kernel/detail/ledger/windows/`：改落点形状（`GrantTarget`，`crates/kernel/src/kernel/detail/acl/windows/target.rs`）或台账字段时，`prepare_fence` / `release_fence` / `clean` / `clean_all` / `sweep_orphan_aces` 与按条处置（`catalog` / `restore_one` / `revoke_grant` / `remove_profile_one`）要一起改。
- `clean` 与 `clean_all` 的分工：前者默认只撤按次 / 会话授权与 profile，保留 `scope=machine` 条目，入口是 `--fence-clean-local`，只认一个产品根的台账、不扫全机 profile；后者连机器级一起撤，是 `--fence-clean` 的入口。夹具与单测 teardown 只能用前者（判据 `tests/windows/probes/container.rs` 的 `local_cleanup_only_releases_its_own_fixture`）。带机器级授权的路径不能按快照整体还原，这些路径上的按次 ACE 走逐条精确撤销。
- 改**归属字段**（含会话租约 `Sandbox.session` → `FencePlan.lease` → `Owner.lease`）或启动对账时，`crates/kernel/src/kernel/detail/ledger/windows/liveness.rs`、`crates/kernel/src/kernel/detail/ledger/windows/reconcile.rs` 与 `crates/kernel/src/kernel/detail/ledger/windows/release.rs` 要一起改；启动对账的接线在 `src/main.rs`。
- ACE 的读法只有一处（`crates/kernel/src/kernel/detail/acl/windows.rs`）：改覆盖的 ACE 类型或身份形状时，写后核对、诊断转储与 `crates/kernel/src/kernel/detail/confine/windows/tests.rs` 的对象 ACE 往返探针要一起看。
- 容器里**列目录**的判据：同一个授权叶子上，cmd 的 `dir` 与 PowerShell 的 `Get-ChildItem` 会被拒，cmd 的 `for` 枚举与 python 的 `os.listdir` / `os.scandir` 正常——「列自己的产物」用 `for` 枚举钉住（`crates/kernel/src/kernel/detail/confine/windows/tests.rs` 的 `container_roundtrip_sees_leaf_but_not_parent_content`），`dir` 不是可依赖的列举手段。
- **解释器按真身授权，容器 PATH 先换真身**：命令名经目录重解析点（符号链接 / 联接）进来时，容器 PATH 里的绝对目录项逐层换成真身（`crates/kernel/src/kernel/detail/launch.rs`），只授真身安装根；不往链接或系统大目录写 DACL。相对项与取不到真身的项原样保留。预检与执行共用这份清单。
- **预检即终局**：解释器根预检不可用就直接记成必要落点缺失，**不尝试写**（`crates/kernel/src/kernel/detail/container/windows.rs`）。
- **解释器基线归机器级，判据要落到程序文件**：解释器是所有会话共用的，按机器级归属记账（`scope = machine`、不记归属），按会话收尾撤不掉它；判定对安装根与程序文件各查一次（`crates/kernel/src/kernel/detail/acl/windows.rs` 的 `interpreter_baseline_source`、`crates/kernel/src/kernel/detail/ledger/windows/journal.rs` 的 `witness`），补授权后仍不覆盖时如实留痕，不升级成预检失败。
- **同一落点的「复查 — 写 — 回滚」串行**：`crates/kernel/src/kernel/detail/ledger/windows/gate.rs` 按落点路径拿命名互斥体（进程内与进程外同一把）；锁序是「台账锁 → 路径锁」，慢的 ACL 写在台账锁外。
- **真机证据**：围栏裁决与可达范围契约的真机判据在 `tests/windows/probes/capability.rs`、`tests/windows/probes/reach.rs` 与 `--fence-live` 用例（`crates/kernel/src/kernel/detail/confine/windows/tests.rs`、`crates/kernel/src/kernel/detail/confine/windows/tests/grant.rs`）；宿主解释器真身可授权时如实 env-skip。
- 改 `procs` 的登记字段或回收判据时，本页的「三、长驻子进程的账与回收」、`src/main.rs` 的启动对账、`--doctor` 的 `processes` 字段与 `GET /api/processes` 的响应要一起看。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
| [`mechanisms.yaml`](mechanisms.yaml) | 机制与机制之间的层号（T0 双向比对，动过边就跑 `--write`） |
