# kernel（地基库）

> 定位：没有领域语义的机制库；不是层，是依赖图最底层的地基。
> 效力：规范｜核对：2026-12-28｜依据：`crates/kernel/src/kernel/api.rs`、`crates/kernel/src/kernel/detail/io/admit.rs`、`docs/kernel/mechanisms.yaml`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；机制与机制之间的层号在 `docs/kernel/mechanisms.yaml`（门禁 `tests/gates/structure/kernel-mechanisms.js`），分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：运行日志端口、宿主探测端口、**提问端口**（请用户裁决）、**时间**（`clock`：此刻的本机民用时间、到分钟流水戳，以及记时刻用的 `now_secs` / `now_ms`）。
- 管：生成中作业的取消表。
- 管：**内容指纹**（`hash`：SHA-256 增量实现，`content_hash` / `Sha256` / `is_content_hash`）——版本化、工具读写、运行包与素材指纹共用同一份。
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

- 入站面：`api`（按对外概念分文件：`fence` / `note` / `run` / `types` / `clock` / `control` / `crypto` / `fs` / `host_probe` / `keyring` / `locus` / `process` / `procs` / `reveal` / `lock` / `actor` / `layout` / `name` / `net` / `admit` / `path` / `platform` / `hash` / `path_bridge` / `tty`——见「六、对外面」）、`ports`（`Log`、`HostProbe`、`ToolHandler`、`AskUser`、`PathCodec`、`ProcessRunner`、`SessionHost`、`FenceHost`、`FenceGate`、`UserPath`、`ShellRc`——R12 的例外：全项目共享）、`contracts`（共享形状、围栏描述符、执行回执与回执说明）、`domain`（路径书写、取消表、沙箱模式、回执装配）、`detail`（`clock`、`file_log`、`fs`、`host_probe`、`io`（`env` / `net` / `admit`）、`unpack`、`user_path`、`shell_rc`、`process`、`procs`、`session`、`i18n`、`confine`：门面 + `job` / `ledger` / `paths` / `prep`）。
- `AskUser` 是「需要用户裁决的机制请用户裁决」的**唯一**入口（`crates/kernel/src/kernel/ports.rs`），工具执行层与围栏用它。
  - 形状：`ask(问题) -> 选项 id`，**阻塞**。
  - `halt(为什么)` = 停会话 + 落警告；调用方只在有可回答前端时用它，没有前端按 fail-closed 收场。
  - 实现在回合状态侧（`src/units/business/turn_state/domain/ask.rs` 的 `SessionAsk`），走会话的**统一裁决通道**——见 [docs/session/session-model.md](../session/session-model.md) 的「请用户裁决」。
- 状态归属：取消表、围栏台账与进程账都在本单元机制侧维护，业务状态不在此。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：（无——依赖图最底层或纯领域）
- 谁在用我：`runtime`、`llm`、`modules`、`prompt`、`registry`、`residents`、`session`、`tools`、`vm`、`workspace`

## 一、围栏落点：必要与可选

- 授权（写目录 ACL）只有 Windows 的容器围栏需要：外层进程一次性把「可达范围」逐条授给容器身份，落点清单由 `grant_targets` 从**计划**推出（每条授予的叶子 + 直接父目录的只读属性）。**必要 / 可选的判据只有一处**：`crates/kernel/src/kernel/detail/confine/prep.rs` 的 `FencePart::necessary`（枚举里 `AuthorizedRead` 与 `Parent` 两条就是可选的）。`FencePart` 是**实现层词汇**（解释器基线、祖先链、容器身份这些只有 Windows 知道），不出现在对外契约里：调用方只拿 `FenceBlocked`。
- 必要（缺了这次命令在容器里起不来，或这次执行根本做不了该做的事）：

| 落点 | 缺了会怎样 |
| --- | --- |
| 解释器安装目录 | 容器里连解释器都起不来 |
| 模块目录 | 工具脚本与它的依赖在这里（只读子树）；命令的 cwd 落在私有沙箱或这个子树里，不再单列一条 cwd 授予 |
| 私有沙箱 | `HOME` / `TEMP` 的落点，也是**容器临时目录**（`Packages/<容器名>/AC/Temp`）的父目录：进程连临时文件都落不下 |
| 其余数据边界（共享主副本、模块私有区） | 这次执行要读写的根：读不到输入、写不进产物 |
| 容器身份 / 授权台账 | 围栏本身的前提（派生不出 SID、台账落不下就先不动本机权限项） |
| 落点的完整性标签 | 高于 Low 且带「不许向上写」时，DACL 授权再对容器也写不进：授权会报成功、命令却落不下产物 |

- 完整性标签是 DACL 之外的另一道检查：容器令牌恒为 Low，授写叶子带 Medium 及以上的 `SYSTEM_MANDATORY_LABEL_ACE`（`NO_WRITE_UP`）就被挡。`prepare_fence` 授权后逐叶子读一次标签（`crates/kernel/src/kernel/detail/acl/windows/label.rs`，只读、免提权），命中按必要落点报 `FencePart::IntegrityLabel`。**只看叶子本身**：写一个对象只对它做完整性检查，祖先只被穿过；叶子继承到的标签会出现在它自己的 SACL 里。未打标签的对象不做这项检查——那是容器能写的正常基线。

- 可选（缺了命令照跑，只是可达范围小一点）：
  - 会话只读面（沙箱、模块目录、工具链）的组成与「读外部目录先纳入当前工作树或绑工作区外部根」的规则以 [permission/README.md](../permission/README.md) 的「固定授予」为准；这里只把它作为可选的 `AuthorizedRead` 落点授给容器。
  - 数据边界父目录的只读属性（容器里判「这个目录在不在」用它；缺了会让模块自己的「父目录不存在就先建」走偏，那是**命令自己的报错**，不是围栏失守）。
  - 不存在的落点（私有区建不出来的模块、派生与执行之间的竞态）：跳过，不进结论。
- 行为（`prepare_fence` → `FencePrep` → `ProcTools`）：
  - **预检失败不写**：解释器根不可授权时 `prepare_fence` 直接给出必要落点缺失，不产生「写一半 / 回滚」的状态；回执只写真身路径。
  - **必要落点授不上：不许降级**。工具层的围栏裁决（`src/units/business/tools/service/fence.rs` 的 `ToolFenceGate`）经统一裁决通道（见 [session-model.md](../session/session-model.md) 的「请用户裁决」）推一条消息：哪一环、哪个目录、缺什么前提、怎么补。
    - 两条选项：`fence_unfenced_once`（本轮无围栏跑一次——回执与 stderr 都**如实标为无围栏**）/ `fence_abort`（放弃这次调用）。
    - 没有默认项：这一问不带「没人答就当我选了什么」，没人答就是没放行（`AskOutcome::NoAnswer`）。
    - 用户拒绝、没人答、用户按停止：一律**不执行**（fail-closed，`src/units/business/tools/service/fence.rs`）。
    - 回执把「用户拒绝」与「没人答」分开写清楚。
  - **构不出可用选项**时**不发起裁决**（契约禁止置灰，`src/units/business/tools/service/fence.rs`）：裁决端口回 `AskOutcome::NoOptions` 并落一条 `Notice`，**停不停由发起方定**——围栏有可回答的前端就自己停掉这个会话，没有前端只如实拒绝这次调用。
  - **可选落点授不上只记事实**：留一条 stderr 脚印，不牵动这次执行。
  - **视图盘是用户态单元**（仅 Windows）：盘符分配、字母预留与记录台账在 `units/business/viewdrive`（见 [docs/viewdrive](../viewdrive/README.md)）；内核只经 `kernel::contracts::view` 读当前 `ViewSpec`（盘符 + 真实根），围栏与容器启动按它换算路径，不再直接调视图盘实现。
  - **授权主体分两个（仅 Windows）**：我们自己写的 ACE 一律授给**本产品的能力 SID**（`solomni.fence.baseline`，经 `DeriveCapabilitySidsFromName` 派生成 `S-1-15-3-*`，见 `crates/kernel/src/kernel/detail/container/windows.rs` 的 `CAPABILITY_NAME` / `product_capability_sid`）——profile（`CreateAppContainerProfile`）与令牌（`SECURITY_CAPABILITIES`）两处都声明它，只有声明了的容器才拿得到这条只读。**不用 `ALL APPLICATION PACKAGES`（`S-1-15-2-1`）当授权主体**：那等于把读权限下放给本机所有 AppContainer 应用。系统目录（`System32` 等）自带的 AAPP 只读 ACE 不是我们写的、也改不动，所以解释器预检**两个主体都认**（`interpreter_baseline_present`），但只有能力 SID 那条算「我们已授」（`system_baseline_sid` 只用于识别，不用于写入）。真机判据：`tests/windows/probes/capability.rs` 的 `capability_sid_is_grantable_and_not_blanket`——带能力的容器读得到只授给该能力的文件、不带能力的读不到，且两者都写得了自己的工作目录。
  - **机器级一次性预授（仅 Windows）**：`--setup=fence`（或首次授权成功后自动一次）把三类落点一次写掉——产品根上的一条 `(OI)(CI)` 读属性（授给本产品能力 SID，覆盖根下全部既有与新建子项，视图盘根因此可解析；产品根之外的祖先不写）、`.tools/`、`data/runtimes/` 与 `modules/` 的递归只读。预授成功后顺带把 `sandbox.machine.windows.write_acl` 记进设置（授权轴与机器级缺项轴各看各的事实，预授失败就不记）；之后 `prepare_fence` 对这些落点全部命中已有 ACE、零写入；机器级条目不随会话回收，撤除走 `--fence-clean` 或按条撤销。入口 `crates/kernel/src/kernel/detail/confine/windows/machine.rs`（`machine_plan` / `machine_missing` / `machine_ensure`），门面在 `crates/kernel/src/kernel/detail/confine/prep.rs`。
  - **旧全应用包授权的退役（仅 Windows）**：`--setup=fence` 预授成功后顺带退役台账里**我们自己发过的**机器级 AAPP 条目（`retire_legacy_machine_grants`）：只认 `scope=machine` 且 SID 为 `S-1-15-2-1` 的条目，**先授后撤**——同一路径上能力 SID 的 ACE 覆盖得住这条的权限位（继承来的也算）才撤，覆盖不住就保留（解释器目录、产品根之外的祖先因此留着，要撤用 `--fence-revoke <SID> <路径>`）。系统目录自带的 AAPP ACE 不进台账，一条都不碰；盘卷根不动。浅路径先撤：父目录那条可继承 ACE 一撤，子目录继承到的副本由系统一并收走，子条目只销账、不再各写一次整树 ACL；撤与撤后核对都只看对象**自己带着**的 ACE（继承来的投影属于祖先那条授权，不在这一条里撤）。逐条开台账事务（锁只罩读—改—写），撤后核对残留；任一条失败就保留条目、如实报，重跑可再撤。首次授权后的自动那一趟只走 `machine_ensure`，不做这件慢清理。真机判据：`crates/kernel/src/kernel/detail/confine/windows/tests/grant.rs` 的 `legacy_aapp_machine_grants_retire_only_after_capability_is_in_place`。
  - **三类根（仅 Windows）**：① **可信执行基座**——产品内工具链（`.tools/`）、运行包（`data/runtimes/<包>`）与模块代码（`modules/`）是只读二进制、不携带任何 scope 信息，一次性授给本产品能力 SID（与祖先链同路，不同于系统解释器目录自带的 AAPP），按**机器级**归属记台账（`scope=machine`、无归属，启动对账不回收、跨会话复用），**不进容器身份**；② **受保护数据**——私有沙箱（`home`）按计划里的授予授给容器 SID，模块私有区（`data/modules/<id>/userdata`）按每模块能力 `solomni.module.<id>.data` 授给机器级条目（首次调用一条，之后零写）；③ 系统基线（`C:\Windows` 等）。把工具链放进计划会让同一份 16k 文件按每个计划组合各授一次（本机实测 56s/次），属于类别错误。
  - **容器临时目录先建**（仅 Windows）：`prepare_fence` 在授权前建好 `<私有沙箱>/Packages/<容器名>/AC/Temp`——AppContainer 的 `GetTempPath2` **不读 TMP/TEMP**，编译器这类程序缺了它直接 abort（`Cannot create temporary file`）；目录在私有沙箱（`home`）之下，递归 ACE 覆盖它，不单列一条授权。`private` 为空时跳过并记一条事实。
  - **未授权只影响本机围栏档**（仅 Windows）：没开 `sandbox.machine.windows.write_acl` 时外层不写权限项，容器围栏不装；本机围栏策略在创建会话时被判为不可用（不落「先建后炸」的会话），`none` 不受影响。Linux / macOS 没有外层授权这一步，围栏照常装。
  - **启动只报事实（组合根）**：没有全局要求，也没有启动门或进程级降级。组合根只打印「本机能力：文件系统 / 断网 / 进程树」与「容器授权」（`src/main.rs`、`src/entry/startup.rs`）；要什么由创建会话时选的执行环境策略决定，本机装不上的策略在创建时拒绝，界面标不可用并给原因。首次授权（没有 `settings.yaml`、Windows、TTY）只问一次写 ACL，授权后跑机器级预授；之后启动只做 O(深度) 只读对账，缺项只提示 `--setup=fence`，不阻断。旧全局键在加载时按未知键拒绝。
  - **不声称失败原因**：越界拒绝发生在工具子进程内部（ACL / Landlock / seatbelt 都在那里），守门进程只看得到退出码与被本地化的 OS 文案。回执因此**不写"被围栏拒绝"之类因果**，只交退出码。**守门进程自己知道的两件事不在此列**：这次围栏有没有真的装上、按策略拒绝执行——两者都经结构化回报交出结论（见「二、工具进程与守门协议」），回执按项给 `fence.degraded.*` / `fence.refused`；围栏确实装上了、工具又失败时，再补一条 `fence.scope` 正向声明可达范围（否则不提范围，免得把「没围栏」说成「围栏里的范围」）。
- **意图与实现分家**：上层只交 `FencePlan`（`agent` / `lease` / `home` / `cwd` / `grants` / `net`）。每条授予是 `Grant { path, access, reach }`：
  - `access` 只有 `Read` / `Write` 两档——写蕴含读与执行（三平台都给不出「只收窄执行位」这种授予，设第三档就是假抽象）；
  - `reach` 只有 `Dir`（只这一层）/ `Tree`（整棵子树）——只有 Windows 的 DACL 能如实表达「不递归」，Landlock 的 path-beneath 只能按子树落实（如实放宽，不假装精确；Windows 侧的落实见 `crates/kernel/src/kernel/detail/acl/windows/target.rs` 的 `grant_targets`，Linux 侧见 `crates/kernel/src/kernel/detail/confine/linux.rs` 的 `install_rules`）；
  - `home` 隐含一条「写整棵子树」的授予（私有沙箱、`HOME` / `TEMP`、容器临时目录都在它下面），不再重复进 `grants`。
- 平台差异全部收在 `crates/kernel/src/kernel/detail/confine.rs` 的 `trait Confine`（`capability` / `verify` / `effective_paths` / `run`）的四个实现里：Linux 落成 Landlock + seccomp，macOS 落成 seatbelt profile，Windows 落成 AppContainer + 目录 ACL，其它平台如实降级。**上层代码里没有围栏的 `cfg(windows)` 分支**。「先把授权写进本机」这一步只有 Windows 有（Unix 的围栏在守门进程里自足），所以它是 Windows 后端自己的入口 `prepare_fence`（`crates/kernel/src/kernel/detail/confine/windows.rs`），不占 trait 的位置；三个调用点都在 Windows 专用文件里。三个平台各自的强制项与降级条件见「二、工具进程与守门协议」。
- **启动对账只回收归属明确已死的条目**：`reconcile` 走台账、**不调用** `sweep_orphan_aces` / `sweep_profiles`（那两条无归属、会误伤在跑实例）；孤儿清扫只在用户手动的 `--fence-clean`。台账里的机器级条目（`scope = machine`、没有归属）按设计也不回收：它们授给本产品能力 SID、跨会话复用，撤除走 `--fence-clean` 或按条撤销（`crates/kernel/src/kernel/detail/ledger/windows/liveness.rs` 的 `entry_state`）。台账之外的本程序 profile 会以「只报告、不自动删」列出来（没有归属证明，删了会误伤在跑实例），处置入口同样是 `--fence-clean`。
- **台账写事务串行**：每条授权 / profile 带**归属**（pid + 进程创建时刻 + 会话租约），台账落在 `data/state/fence-grants.json`；写事务用**进程内互斥 + 跨进程文件锁**，两个进程不会同时改同一份台账。
- **锁只罩台账读—改—写**：`with_ledger` 在锁内 `load` → 记账 → `save`，返回即释放；慢的 ACL 写（`grant_verified` / `TreeSetNamedSecurityInfoW`）、`acl_scan`、`has_ace_for` 都在锁外。同进程的并发工具调用不因某一条整树重算互相排队，跨进程锁的持有时间与 ACL 写时长解耦（`crates/kernel/src/kernel/detail/ledger/windows/store.rs`、`crates/kernel/src/kernel/detail/ledger/windows/journal.rs`）。
- **围栏准备分步计时与进度**（仅 Windows）：`prepare_fence` 只对**真写** ACL 的落点记一步（标签固定词表：解释器目录 / 祖先链 / 受保护根 / 可信基座，不含用户路径），首次真写前 stderr 提示一次「首次为…补权限（可能要几十秒）」，完成后一条汇总（只报 ≥1 秒的类别；纯命中 / 总耗时 <1 秒保持安静）；耗时的围栏准备部分由工具层按总耗时补一条说明（码 `shell.place.prep`，≥1 秒才报；`crates/kernel/src/kernel/detail/confine/prep.rs` 的 `FenceStep` / `FencePrep.steps`、`crates/kernel/src/kernel/detail/process.rs` 的 `FenceTiming`）。
- **身份按会话与 agent、生命周期按会话**：Windows 的容器身份 = `会话租约 + agent`（`home` / `cwd` / 每条授予 / net 都不参与）——同一会话换模块、换 cwd、切网络档复用 SID；可达范围由按次 ACE 与模块数据能力表达。授权由会话持有：调用结束**不**释放，会话改配 / 删除时由 `release_by_lease` 按会话租约撤 ACE、删 profile；删除会话先停 guest、再删目录，然后把按租约撤权甩到后台（先删目录让根内授权走「路径不在 → 只销账」快分支）；进程退出导致后台线程被杀时，残留由 `reconcile` 按死归属回收。
  - **容器身份评估结论（仅 Windows）**：保留 AppContainer profile，身份只按租约 + agent 派生，不改全局 SID、也不每次调用换 SID（`crates/kernel/src/kernel/detail/container/windows.rs` 的 `container_name` / `ensure_profile`）。理由：profile 必须在场才能拿到 AAPP 组（否则容器连系统解释器都打不开）；ACL 写成本按落点计，身份稳定后同一会话换模块 / 换 cwd 不再重写 DACL；每次调用换 SID 会把授权成本推到每次调用；机器级只读交给产品能力 SID、不进身份，模块私有区交给每模块能力，避免工具链 / 运行包 / 模块数据按会话各授一次。边界：AppContainer 是同一用户内的 DACL 隔离，不是跨用户安全边界；profile 名是 FNV 指纹，不是秘密。真机判据：`tests/windows/probes/capability.rs` 的 `capability_sid_is_grantable_and_not_blanket`。一次性调用（构建 / 独立模块工具）没有会话，各自唯一租约，跑完走 `release_call`（含 `private/Packages/<名字>` 临时目录）。

## 二、工具进程与守门协议

- 一次工具执行（`ProcessRunner` 的实现 `ProcTools`）：
  - 外层用**当前程序自己**当守门进程：`--fence-run <FenceJob JSON> -- <命令>`。
  - `FenceJob` = `FencePlan` + `prepared`（外层是否已写完本机授权）+ `product_home`（产品私有区，容器 profile 的台账落点）+ `policy`（本进程的强制项与降级许可）+ `report`（回报文件路径）+ `channel`（点名的回报通道，形如 `fd:3`）；扁平成一个 JSON 传给守门进程。`product_home` 不叫 `home`：`FencePlan.home` 是 agent 的私有沙箱，两者不是一回事。
  - **守门进程的结论走一条只写不读的独立通道，且通道必须由作业点名**：`FenceJob.channel` 给 `fd:<n>`（Unix——外层用 `socketpair`，spawn 时把写端 `dup2` 成那个号，守门进程接手后置 `FD_CLOEXEC`，工具继承不到），`FenceJob.report` 给回报文件路径（Windows 的主路径：`%TEMP%` 下一份独占打开、共享模式只留 `FILE_SHARE_READ` 的 `.jsonl`；Unix 的探针与跨平台测试也走这条）。**没点名就是没有通道**——守门侧不得因为某个 fd 号恰好可用就去接手：那会关掉本进程里属于别的对象的 fd，原主随后 drop 就是二次关闭，触发 std 的 IO 安全守卫 abort 整个进程。协议是一行一个 JSON 对象（`{"v":1,"e":…}`），读侧**忽略不认识的成员与事件**、版本不符整行跳过：`degraded` / `refused` 带 `piece`（`fs` / `net` / `tree`）与闭集 `cause`（`unavailable` / `rules-rejected` / `profile-rejected` / `env-blocked` / `no-relay` / `broken`），`exec` 表示命令真的起来了。`enforced` 表示**这次要求的围栏真的都装上了**——正向边界声明（`fence.scope`）只认它，不从「没有降级」的缺席反推。父进程把 `degraded` / `refused` 译成回执说明（`fence.degraded.fs` / `.net` / `.tree` / `fence.refused`），`enforced` + 工具失败时补一条 `fence.scope`；`exec` 是「命令跑过」的唯一凭据（`crates/kernel/src/kernel/detail/confine/report.rs`、`crates/kernel/src/kernel/detail/process.rs` 的 `fence_notes` / `fence_refused_to_run`）。
  - **守门进程不往工具 stderr 写面向用户的话**：那条 stderr 与工具自己的 stderr 同管道、会原样进回执。降级 / 拒绝只走上面那条通道；`--fence-verify` 的三种判定与 `SOLOMNI_FENCE_PROFILE` 这类排障输出留在开发者通道（探针与本地排障用，生产不设开关就不打）。
  - 命令作为**一个 argv** 交给守门进程，外层不拼 shell；模块工具的参数 JSON 经 stdin 送进工具进程，不进命令行；shell 的脚本自身经 stdin（Unix）或临时 `.ps1`（Windows）送达。
  - 守门进程用系统 shell 执行模块作者写的命令行（`sh -c` / `cmd /C`）——命令行是模块声明的一部分。shell 的启动命令由机制生成：Unix `sh -c "$(cat)"`；Windows PowerShell（`-File` 临时 .ps1；pwsh 7 真身优先；无沙箱档也允许 Store 的 pwsh 7 应用执行别名，围栏档别名不算真身、回退 5.1；脚本先设 `$ErrorActionPreference = 'Stop'`，未处理的 PowerShell 错误当场中止并以非 0 结束；脚本前导的 `$OutputEncoding` 用无 BOM 的 UTF8（Windows PowerShell 5.1 的 `[Text.Encoding]::UTF8` 带 BOM，管道给原生程序会脏输入）；脚本尾部 `if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }` 把**最后一次原生命令**的码变成回执退出码（PowerShell 自己不会传播它），显式 `exit N` 优先）。
  - **容器里的程序名先相对化**（仅 Windows）：AppContainer 下**绝对路径**的程序会被拒（真机：同一文件用 `D:\…\x.exe` 报 Access denied，用 `..\x.exe` 正常——相对路径走 cwd 的目录句柄，不遍历卷根；非系统盘的卷根 DACL 要管理员才写得动）。执行前把首 token 的程序名解析成绝对路径、再改写成相对 cwd 的路径（同卷才改；裸名按容器里生效的 PATH / PATHEXT 解析；跨卷或解析不出则原样）。参数里的路径不动。
  - 环境白名单：外层 `env_clear`，只注入 `fence_env`（PATH / PATHEXT / 系统根 / LANG / TZ 等；shell 的 `HOME` / `TEMP` 指向该 agent 私有沙箱，模块工具的 `HOME` / `TEMP` 指向该模块 userdata）与模块隐秘字段；其它环境与凭据不进工具进程。Windows 容器里 `fence_env` 与注入项按名字重新拼环境块：`FenceJob.env_keys` 只带变量名，值从守门进程环境取，不进 argv / 作业 JSON。
  - `SOLOMNI_FENCE_SCOPE` 是 `fence_env` 附的只读范围快照（JSON：read / write 的允许根），只供 filetools 把越界 OS 拒绝改判 `FS_OUTSIDE` 并报允许的根；不是授权来源。无围栏 / 降级执行前要剥掉这份上下文，不能拿计划范围冒充生效围栏（`crates/kernel/src/kernel/detail/launch.rs` 的 `fence_env`、`crates/kernel/src/kernel/detail/process.rs`）。
  - **围栏是固定并集，没有按权限项的分支**（派生在 `src/units/business/tools/domain/fence.rs`）：`FencePlan::for_call` 对 shell 把 agent 私有沙箱设为 `home`（隐含写授予）；对模块工具把该模块 userdata 设为 `home`，agent 私有沙箱另以写授予给出（模块工具仍要能写工作副本），全部模块目录是只读子树；`net` 沿用 base 的 `AccessPlan.net`；版本化工作区的主副本永不进围栏（模型要读它先由工作树工具检出到当前沙箱；宿主侧的版本用例不受围栏约束）；plain 工作区没有分离的主副本，`home` 就是共享工作树、整棵可写进围栏。`for_session` 用同一套并集作**会话 base**，撤权走会话租约，不用于按次派生。
  - **shell 的一次执行**：`run_shell` 走同一个守门进程；`timeout_secs` 是本次的（不沿用模块工具的 30 秒），到点或取消旗置位都杀整棵树；输出原样交回（模型可见的截断由工具层的回执预算统一施加），落点与本次耗时由工具层补成说明（码 `shell.place` / `shell.place.prep`；没跑成的调用不加落点行，但结构化事实仍记下落点与耗时）；强制项来自会话 `AccessPlan` 编译出的 `FenceRunPolicy`（`require_fs` / `require_net` / `require_tree` / `require_env` / `allow_degraded` / `unfenced`），装不上就按策略拒绝；Windows 的容器身份按 `会话租约 + agent` 派生（同一会话复用 SID；可达范围由 ACE 与模块数据能力表达），授权按会话持有、会话改配 / 删除时回收；工具链、运行包与模块代码是可信执行基座，不参与按次授权。
  - **VM guest 的 per-call 断网**：guest helper 读策略里的 `net`，false 时在子进程前 `unshare(CLONE_NEWNET)`；失败以 111 fail-closed，不静默降级。helper 同时读 `timeout_secs` 并按它杀树；guest 输出按 `GuestRun.output_limit` 只留开头或开头 + 结尾。
  - **本机回环的一次性放行（Windows / Linux）**：`net = Local { ports }` 时容器里 bind 的是 `127.0.0.2:<端口>`，宿主按端口清单 dial `127.0.0.1:<端口>`，两侧用继承的匿名管道传帧、不走网络；端口清单与「产品自己的端口」都在**宿主侧**判，后者按「监听者 pid 落在本产品进程树里，或它跑的就是本产品这个可执行文件」判（帧协议与判据在 `crates/kernel/src/kernel/detail/container/relay.rs`，两端分别在 `crates/kernel/src/kernel/detail/container/windows/relay.rs` 与 `crates/kernel/src/kernel/detail/container/linux.rs`）。**隔离手段是平台差异**：Windows 的容器与宿主共用一个回环栈，所以中继必须另占 `127.0.0.2` 这个地址（同端口同地址会撞 `WSAEADDRINUSE`）；Linux 给这一趟新建 netns（里面只有回环），宿主回环与公网从容器里本来就不可达，中继仍绑 `127.0.0.2` 是为了让工具侧口径三平台一致（工具自己的服务可以同时占 `127.0.0.1:<同端口>`）。中继进程就是产品自己的可执行文件，所以它要一条单文件只读授权——Windows 的 `FencePart::Relay`、Linux 在 ruleset 里给本产品可执行文件补一条只读规则，否则它进了围栏就 `execve` 不动自己。Linux 侧两条平台事实：进 netns 要写 id 映射，**非特权路径下容器里的工具是 uid 0**（映射回宿主是它自己那个 uid，写出来的文件属主仍是它自己），映射文本必须在 `unshare` **之前**算好（之后 `geteuid()` 回溢出号 65534）；绑完端口后中继 `capset` 清空能力，命令拿到的是无特权进程。本档不许降级：中继起不来即以 `FENCE_FAILED` 拒绝，否则等于把回环全通给容器（`crates/kernel/src/kernel/detail/confine/job.rs` 的 `local_relay` 判定——它是**本机**答案，Linux 上等于「这台机器建不建得出 netns」）。
  - 收尾：stdout / stderr 分别读；模块工具超时 30 秒（`ProcTools::timeout`），shell 用本次 `timeout_secs`；到时连根杀树；输出原样交回——机制层不做模型可见的截断，16k 预算唯一在 `src/units/pure/exec_model/domain/budget.rs`。超时与机制失败记成回执说明的码；围栏裁决的文案归工具层，机制不硬编码。
- 围栏装不上（本机不支持 / 容器起不来）：`FenceRunPolicy` 要求的那几项没满足且 `allow_degraded=false` 时，守门进程以 `FENCE_FAILED` **拒绝执行**；`unfenced=true`（创建时选了无沙箱并确认风险）则直接不做 OS 围栏——这是创建时的会话级选择，不逐次写进回执、也不把成功调用抬成 warning；逐次裁决的「本轮无围栏跑一次」仍会在回执注明。Linux 的文件系统与网络两项**独立**判定，一项装不上不影响另一项。能力等级已在启动报告里说明。
  - Windows 外层未授权（`sandbox.machine.windows.write_acl=false`）：容器不装；本机围栏策略在创建会话时即判不可用，不会建出跑到一半才失败的会话。出站网络随会话 `AccessPlan.net`，不存在全局网络开关。
  - Windows 未授权时段先自检（`confine::verify`）：`EnvUnavailable` = 本机不支持，降级照跑；`Broken` = 自检说机制有效却装不上（我们写错了），**拒绝执行**，不按无围栏跑。
  - 固定退出码 `111`（`FENCE_FAILED`）用于：`FenceJob` JSON 非法、守门进程里工具命令起不来、工具被信号结束拿不到退出码，或 `FenceRunPolicy` 要求强制而机制装不上（拒绝执行）。工具自己也可能以 111 退出，所以父进程不单看退出码：通道里有 `exec`（命令跑过）就不产 `fence.failed`。
  - 围栏确实生效（守门进程发了 `enforced`）且工具非零退出：回执照旧交退出码（`shell.exit` / `shell.signal`），并补一条 `fence.scope` **正向声明**这次的可达范围——只给机器可读的事实（`write` = 可写根清单、`read` = 只读根个数、`net` = `off` / `public` / `local`），明说非零退出不代表越界被拒，并附一句诚实的条件式引导（涉及范围外路径可能被围栏拒绝），不断言本次确被拒。逐次因果拒绝（「这次确被围栏拒绝」）需要平台带外观察——Linux seccomp user notification / Landlock 审计、macOS seatbelt 违规日志、Windows 审计 / ETW——都要特权或文本解析，与纯 Rust 免提权、三平台对称的约束冲突，属**平台差异**而非缺口（见下方平台差异表）。无沙箱（`unfenced`）或任一项降级时不带这条声明——没有 `enforced` 就没有范围可说。
- 平台差异：

| 平台 | 文件系统 | 出站网络 | 机制 |
| --- | --- | --- | --- |
| Linux | Landlock（运行基线 / 系统只读区只读，`/dev/null` 例外可写；基线与 guest 共用 `crates/kernel/src/kernel/contracts/fence.rs` 的 `LINUX_READ_ONLY_BASELINE`，含 DNS 配置与 Debian / RHEL 的 CA 路径；其余按计划的授予；内核不支持或规则被拒时如实降级） | 按 `net`（真 = 不装网络过滤器；假 = seccomp 拒绝非 AF_UNIX / AF_NETLINK socket，TCP/UDP/raw 与回环都出不去；`Local` = 只留回环的 netns + 端口级中继，**不装** socket 过滤器） | 守门进程内装 Landlock 与 seccomp；`Local` 档由守门进程在 netns 里起中继进程、宿主侧按端口转发 |
| macOS | seatbelt（`sandbox_init` 是私有且已弃用的 ABI；失效时如实降级） | 按 `net`（真 = 放行 `network-outbound`；假 = 拒绝 `network*`） | 守门进程内装 seatbelt；祖先元数据放行 `file-read-metadata` |
| Windows | AppContainer（外层 `prepare_fence` 把可达范围写进目录 ACL） | 按 `net`（真 = 授 `internetClient` 公网出站；假 = 不授） | 守门进程建容器 profile 并在容器内跑；作业对象管进程树与进程数上限 |
| 其它 | 无（如实降级） | 无 | 只有超时与整棵树终止 |
- **逐次因果拒绝的可观测性也是平台差异**：「本次确被围栏拒绝」只有平台带外信号能给（Linux seccomp user notification / Landlock 审计、macOS seatbelt 违规日志、Windows 审计 / ETW），都要特权或文本解析；纯 Rust 免提权、三平台对称的发行版拿不到统一可靠信号，故回执只做 `fence.scope` 正向声明与条件式引导，不断言本次被拒。

- 三平台同一口径：Linux 只读运行基线 + PATH 解析、Windows 按落点授权、macOS seatbelt；模块作者向结论见 [docs/tools/tools-and-roles.md](../tools/tools-and-roles.md) 的「工具进程边界」与「路径模型」。

- **网络边界**：没有全局开关；会话 `AccessPlan.net`（由执行环境策略与权限档在创建时编译）决定这一趟。平台落点：Windows 授 `internetClient`（只放公网出站；不授 private network / loopback，也不做 loopback 豁免）；macOS `net=true` 放行 `network-outbound`（入站与绑定仍由 `deny default` 拒绝，回环出站可用），`net=false` 拒绝 `network*`；Linux `net=true` 不装网络过滤器（不限制入站 / 绑定，这是与 Windows / macOS 的平台差异），`net=false` 用 seccomp 拒绝非 AF_UNIX / AF_NETLINK socket，`net=Local` 走 netns + 端口级中继（见上「本机回环的一次性放行」）。Windows 未授权 `write_acl` 时容器不装，本机围栏策略不可选；Linux 建不出 netns 时 `net_local_ports` 不声明（清单在 `src/units/business/tools/domain/host_exec.rs` 的 `host_capabilities`，与 `--print-host-capabilities` 同源）、`Local` 档拒绝执行，并把原因与用户可执行的出路一并交出：回执补一条 `fence.mech.unavailable`（`crates/kernel/src/kernel/detail/process.rs`）、启动报告单列一行（`src/entry/startup.rs`），出路两条见 [permission 门户](../permission/README.md)。
- 进程树：Unix 起进程时开独立进程组，超时 / 退出时对负 pid 发 `SIGKILL`；Windows 把工具进程放进守门进程的作业对象（`KILL_ON_JOB_CLOSE`），守门进程一死整棵树随之消亡。
- **启动报告只报本机能力**（见 `src/main.rs`）：`sandbox.machine.windows.write_acl` 只决定 Windows 是否写目录 ACL，Linux / macOS 的围栏在守门进程里自足。没有「本次实际」的全局要求可报——每次执行的强制项由会话策略给出。
- **按次要求与降级**：`FenceJob.policy`（`FenceRunPolicy`）携带 `require_fs` / `require_net` / `require_tree` / `require_env` / `allow_degraded` / `unfenced`，由 `AccessPlan` 编译；机制装不上时，`allow_degraded=false` 一律以 `FENCE_FAILED` 拒绝（所有平台一致，`crates/kernel/src/kernel/detail/process.rs`），策略允许降级才继续。是否允许降级是会话级事实，不落全局设置。降级与拒绝各产一条结构化事件（`fence.degraded.*` 是 Warning，`fence.refused` 是 Error），`allow_degraded` 只决定跑不跑、不改结论。

## 三、长驻子进程的账与回收（`procs`）

- 账本（`data/state/processes.json`，`ProcessBook`）：
  - 一条登记：`pid` / `since`（unix 秒，只作呈现与先后判断）/ `purpose` / `owner` / `marker`（命令行里应出现的标记）/ `created`（身份）/ `guard_note`（父死子亡没挂上的原因，空 = 挂上了）。
  - 身份按平台用**能证明的判据**：Unix 是命令行里的 `marker`，Windows 是进程创建时间 `created`（`GetProcessTimes`）。
  - `purpose` 的当前取值：`guest`（QEMU）、`share:smb`、`share:virtiofs`、`resident`（常驻服务的守门进程）。
  - `owner`：QEMU 记租约；共享 helper 记落点（首个挂载 / guest）；常驻服务记 `resident/<模块>/<服务>`。
  - 打开时读不懂就当空账；父目录不存在就补建。落盘用同目录临时文件 + rename。
  - 同一 pid 只留最新一条；`list` 按 `(since, pid)` 升序。
- 施工面（`crates/kernel/src/kernel/detail/procs/spawn.rs`）：单元只经 `kernel::api::process::{Spawn, Stream, spawn, Daemon}` 起长驻子进程，`spawn` 一次办完五件事——进程组长与父死子亡、长命线程上 spawn、stderr 常驻抽干（并逐行 UTF-8 宽容解码）、`attach` 接线与读身份、登记进账本；命令行怎么拼、就绪判据、优雅停机与重启策略仍留给单元。
  - `Spawn` 的形状：`program` / `args` / `cwd` / `clear_env` / `env`（逐条给）/ 三路流（`Null` / `Inherit` / `Piped`）/ `tail`（留几行 stderr）/ `echo_stderr`（每行转写：进日志、上控制台）/ 账上身份（`purpose` / `owner` / `marker`）/ `book`。
  - 拿到的 `Daemon`：`try_wait` / `wait_exit` / `stderr_tail` / `take_stdin` / `take_stdout` / `stop`；**丢掉即收掉**（`Drop` 先礼后兵，按进程组或整棵树），收场同时销账。`stop` 幂等。
  - stderr 只有 `Piped` 才抽干；抽干是常驻线程（管道写满会把子进程卡住）。尾行容量有界（默认 20 行），只留尾部，长跑的进程吃不掉内存。
- 父死子亡（`procs::guard` / `bind` / `watch`，接线走 `attach`——三者都是 `pub(crate)` 的内部零件，只给 `spawn.rs` 用）：
  - Unix 起进程前开独立进程组（`process_group(0)`），收树不牵连核心。
  - Linux：`pre_exec` 里设 `PR_SET_PDEATHSIG=SIGKILL`，核心一死由内核收掉子进程。
  - macOS：`procs::watch` 另起本程序的守门进程 `--proc-watchdog <核心 pid> <子进程 pid>`；它用 kqueue 的 `EVFILT_PROC` / `NOTE_EXIT` 同时盯核心与子进程，核心先退就按进程组 `SIGKILL` 子进程。守门进程清空环境、独立进程组、不挂 PDEATHSIG；起不来如实返回原因，不阻断启动。
  - Windows：`procs::bind` 把子进程绑进一个 `KILL_ON_JOB_CLOSE` 作业对象；核心一死，作业关闭，子进程跟着死。
  - `procs::attach` 是 `spawn.rs` 里起进程之后唯一的接线点（`bind` + `watch`，并读一次身份）：挂不上只打一条 `[进程]` 并把原因交回调用方，**不阻断启动**。调用方把它记进账的 `guard_note`——`--doctor` 与界面据此把该条标成「核心被强杀会留下孤儿」，下次启动对账再按身份收掉它。
  - Unix 上 `procs::spawn_raw` 统一切到常驻的 `solomni-proc-launcher` 线程上 spawn：`PR_SET_PDEATHSIG` 绑的是**发起 spawn 的线程**；在 Web 每请求一线程或短命工作线程上直接 spawn，线程一退就会把 QEMU / 共享 helper / 常驻服务守门进程一并杀掉。
- 启动对账（`ProcessBook::reconcile`，组合根在会话开工前跑一次）：
  - 进程已不在（`alive` 为假）：删掉条目。
  - Windows：读该 pid 的创建时间，与账上 `created` 对得上才 `taskkill /PID <pid> /T /F` 收掉；对不上按 pid 已被复用作废；账上没有 `created`（更早的账）只报不动手。
  - Unix：读该 pid 的命令行；含该条 `marker` 才 `terminate`（按进程组先 TERM，最多等 3 秒，再 KILL——守门进程拉起的服务跟着收）；不含就按 pid 已被复用作废条目。
  - 报告三项：`dropped` / `killed` / `alive`；有动静才打印一行。
- 存活探测与终止：
  - 存活探测只有一处实现：`crates/kernel/src/kernel/detail/procs.rs` 的 `presence(pid) -> Presence`（`Live` / `Dead` / `Unknown`，`Unknown` 只表示权限不足探不到）。Unix 用 `kill(pid, 0)` 取 `ESRCH` 判死；Windows 用 `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `GetExitCodeProcess`，句柄打不开且错误码是 `ERROR_ACCESS_DENIED` 记 `Unknown`。`alive` 只是 `presence == Live` 的简写。
  - **三态由调用方解释**，因为两边的保守方向相反：进程账要回收，探不到按死处理（账上留死记录比误判活着更糟）；视图盘回收要留住正在用的盘符，探不到按活着处理（宁可漏回收也不误撤映射）。
  - 归属证据（创建时刻 / 命令行标记）才是身份判据；`presence` 只回答「这个 pid 还在不在」，不用来认亲。
  - 终止：Unix 按进程组先 TERM 再 KILL（不是组长的就发单 pid）；Windows 用 `taskkill /PID <pid> /T /F`。
- 接线点：
  - QEMU 引擎、SMB helper、virtiofsd 在起进程处只调一次 `spawn(Spawn{…})`（各单元自己的 argv、就绪判据与停机语义仍在原地）；销毁时 `Daemon::stop`，或直接丢掉句柄。
  - 常驻服务的守门进程（`crates/kernel/src/kernel/detail/service.rs` 的 `ProcessSessions::open`）走同一处施工面（`purpose = resident`），登记进同一份账本：会话收掉时注销，核心被强杀留下的孤儿由启动对账按身份收掉。
  - 观测：`--doctor` 的 `processes` 与 `GET /api/processes` 读同一份账本，每条带 `orphanRisk` / `guardNote`；覆盖 QEMU、共享 helper 与常驻服务守门进程。

## 四、运行日志（`Log` 端口）

 - `crates/kernel/src/kernel/ports.rs` 定义 `Log`（`debug` / `info` / `warn` / `error` / `purge`）与 `LogLevel`，业务只**调用**；`crates/kernel/src/kernel/detail/file_log.rs` 的 `FileLog` 落盘、`ThresholdLog` 按最低级别过滤、`FanoutLog` 把同一事件扇出到多个 sink。
- **旧日志只经 `purge` 删**：清理整类日志时由 `Log::purge(name)` 删，本次运行那份由 `FileLog` 自己拒删（比较文件名）；`Log` 的默认实现不删，无声日志与测试替身因此没有盘可动。业务单元不自己 `remove_file` 日志。
 - **两个 sink、各自阈值**：组合根把文件 sink 与终端 sink 装进 `FanoutLog`。文件 sink 收全部级别；终端 sink 经 `ThresholdLog` 默认只收 `warn` / `error`，`--verbose` 降到 `debug`。终端 sink（`src/main.rs` 的 `TerminalLog`）经 `presentation::cli::write_diagnostic_line`：交互写转录区，非交互写 stderr；`stdout` 只留命令结果。
 - **唯一实例**：组合根创建一个 `FanoutLog` 并注入协调业务与呈现层；测试用 `NoopLog`。
- **按运行分文件**：每次运行在数据根 `data/logs/` 下按时间戳建一个 `.log` 文件；`data/logs/` 不入库。一次运行的因果链在同一份文件里，排查不跨文件拼。
- **时间戳取本机时区**：文件名与行首时刻都由 `clock` 机制给出（`crates/kernel/src/kernel/detail/clock.rs` 的 `local_now`），不再按固定偏移折算。
- **关键节点必须埋点**：通道降级、HTTP 失败、会话动作失败、装配失败、工具执行异常（端口在 `crates/kernel/src/kernel/ports.rs`，机制在 `crates/kernel/src/kernel/detail/file_log.rs`）。出问题时**看日志定因**，不靠推理猜。

## 五、机制分层（`mechanisms.yaml`）

- 按**机制**归层，一个机制管一种机制：`contracts/<名>`（共享形状）、`domain/<名>`（纯逻辑）、`detail/<名>`（实现）、`ports`（全项目共享的出站面）。表在 `docs/kernel/mechanisms.yaml`，判据在 `tests/gates/structure/kernel-mechanisms.js`。
- 三条硬判：盘上每个机制都要归层、表里的机制也要在盘上；依赖边只许指向严格更低层（**同层互依赖判红**）；声明层号 == 按现有依赖重算的层号。第四条是环：机制之间成环时只报环路径，不拿层号糊过去。
- 当前 38 个机制、12 层，读到顶的顺序是 `detail/launch`（5）→ `detail/container`（6）→ `detail/acl`（7）→ `detail/ledger`（8）→ `detail/confine`（9）→ `detail/process`（10）→ `detail/session`（11）：越往上越是装配别人的机制。
- 围栏这一族按职责切成五个机制，每个只依赖下一层：`launch`（命令怎么起：PATH 解析、环境白名单、程序名改写）、`container`（容器身份与容器内拉起）、`acl`（逐路径改 DACL、读完整性标签）、`ledger`（授权台账与按条回收）、`confine`（编排：授权→执行→收尾，平台后端的策略判据）。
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

- **只有一份实现，不做端口**：出站网络与进程环境落在 `crates/kernel/src/kernel/detail/io/`，单元经 `kernel::api::net` / `kernel::api::env` 取用；平台差异收在 `net/backend/{unix,windows}.rs`（`crates/kernel/src/kernel/detail/io/net/backend/`）。判据与理由见 [ports.md](../architecture/ports.md) 的「IO 原语不画端口」。
- **出站**：ureq 与 reqwest 两条通道共用一份平台 TLS 决策（`crates/kernel/src/kernel/detail/io/net/backend.rs` 的三个出口），连接 / 总超时预算在 `crates/kernel/src/kernel/detail/io/net/outbound.rs`；内核不引 reqwest / tokio，也不判 4xx/5xx 与重试（那是供应商语义，留单元）。
- **并发准入**：`crates/kernel/src/kernel/detail/io/admit.rs` 管三本账（出站 / 一次性进程 / 回环），交互与后台两条车道、有界排队与结构化拒绝；出站经 `kernel::api::admit` 取名额，进程与回环由机制在调用点内部取，`Permit` / `LoopGuard` 丢掉即还，配额由组合根装一次（`install`）并可热更新。
- **入站回环**：`crates/kernel/src/kernel/detail/io/net/loopback.rs` 的 `serve(port, max_body, purpose, handler)` 只绑 `127.0.0.1`，每请求一线程，请求体超过上限或不是 UTF-8 就由它直接回 400（handler 见不到坏 body）；端口按 `purpose` 登记（同端口再绑点名先占者），同时在飞请求到上限直接回 503。交出 `Loopback`（`port` / `url` / `stop`，丢掉即收）。呈现层的转录中心与虚拟机的 cloud-init 种子服务都走它，`tiny_http` 的类型不出这一层。
- **回环 TCP**：`crates/kernel/src/kernel/detail/io/net/tcp.rs` 的 `reserve_port`（先占后放，只压小碰撞面、不作保留）、`dial`（唯一写死回环客户端地址处）、`await_loopback`（就绪轮询 + `gone` 回调，让调用方把「对端已死」说成自己的话）。
- **进程环境**：`crates/kernel/src/kernel/detail/io/env.rs` 是唯一读取面——`var` / `os` 两个原语 + 具名宿主事实（PATH、PATHEXT、SystemRoot、LOCALAPPDATA、可执行文件、临时目录）。`std::env::` 只许在它、`src/main.rs`、`src/entry/` 与 `src/presentation/`（终端能力探测）出现，其余经机制——门禁 `structure/env-surface` 判。
- **内核不认识产品**：IO 层只提供原语，产品名与它的 argv / 配置文件名留在单元（门禁 `structure/kernel-products`）。

## 八、文件事务与宿主程序

- **写盘只经 `kernel::api::fs`（转发 `solomni_fs::fs`）**：`write` / `write_private` / `append` / `stream_into` / `transact_with` 把「按路径排序取锁（进程内互斥 + 跨进程 `lock_within`）→ 同目录暂存 → `Expect` 在锁内比对 → 一次发布 → 失败整体回滚」一次做完（`crates/fs/src/fs/detail.rs`）。旧版本比对在锁里，期望的旧版本是事务形状的一部分，调用方无需再查一遍。
- **锁目录由组合根装一次**：装配期调 `install_lock_space(LockSpace::new(layout::locks(&root)))`（`src/main.rs`）；调用方不拼锁名、不猜锁文件放哪（键由落点身份派生，同一物理对象同键）。显式传入 `Some(&space)` 仍优先，测试据此换等待上限。
- **宿主程序只经 `kernel::api::process::run_to_end`**（`Run` / `Done`）：等到底、超时杀整棵树、输出保留字节、可送 stdin；`Run` 带 `owner`，走后台并发名额。单元里「跑一个外部程序到结束」都走它。会话内的执行不走这里——那由 `sandbox` 的执行端口按策略开句柄。
- **拉起宿主文件管理器只经 `kernel::api::reveal::reveal_in_folder`**：fire-and-forget 定位到目录（Windows `explorer.exe` / macOS `open` / 其余 `xdg-open`），前置判存在且是目录、拉起不看退出码（explorer 成功也退 1）；opener 不是产品子进程——不进进程账、不父死子亡，Unix 线程收尸。与 `run_to_end` 的分工：后者是「跑一个外部程序到结束并收输出」。
- **文件工具不进内核**：`solomni-filetools`（`crates/filetools`）是产品无关的文件工具库与独立 CLI，`read` / `list` / `grep` / `diff` / `write` / `edit` / `patch` / `delete` / `move` 的命令与版本契约都在那里；写类命令复用 `solomni-fs` 的锁内事务，纯文本差异经 `solomni-diff`（`crates/diff`），不经过 agent 工具面（细节在 [../tools/tools-and-roles.md](../tools/tools-and-roles.md) 的「文件工具」）。
- **策略不进内核**：能不能写、写什么内容归 `workbench`；版本语义归 `versions`；围栏与可达域归 `detail/confine`。内核只答「怎么安全地写、怎么安全地跑」。
- 两个面各有一条门禁：`structure/fs-surface`（除 `crates/kernel/src/kernel/` 外不许 `std::fs` 变更原语与 `File::create` / `OpenOptions::new`）、`structure/process-surface`（除 `crates/kernel/src/kernel/` 外不许 `std::process::Command::new`）。判据在 `tests/gates/structure/`，清单见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 改动本单元时必须同步

- 共享形状（R6）一改，所有使用者同改；路径拼接规则见 `rules/architecture/rust-dev.md` 的「跨平台机制」（禁止把分隔符写进字符串）。
- 平台专属代码本地不编译——`FencePlan` 字面量必须写全字段（跨平台字面量门禁，`crates/kernel/src/kernel/contracts/fence.rs`）；改围栏 → `tests/<平台>/` 探针。
- 围栏的写后核对与回滚在 `crates/kernel/src/kernel/detail/acl/windows/verify.rs`、台账在 `crates/kernel/src/kernel/detail/ledger/windows/`：改落点形状（`GrantTarget`，`crates/kernel/src/kernel/detail/acl/windows/target.rs`）或台账字段时，`prepare_fence` / `release_fence` / `clean` / `clean_all` / `sweep_orphan_aces` 与按条处置（`catalog` / `restore_one` / `revoke_grant` / `remove_profile_one`）要一起改。
- `clean` 与 `clean_all` 的分工：前者默认只撤按次 / 会话授权与 profile，保留 `scope=machine` 条目（测试每轮收尾不重写祖先 ACE），入口是 `--fence-clean-local`，只认一个产品根的台账、不扫全机 profile；后者连机器级一起撤，是 `--fence-clean` 的入口。夹具与单测 teardown 只能用前者（判据 `tests/windows/probes/container.rs` 的 `local_cleanup_only_releases_its_own_fixture`）。带机器级授权的路径不能按快照整体还原（会把机器级 ACE 一起抹掉），这些路径上的按次 ACE 走逐条精确撤销。
- 改**归属字段**（含会话租约 `Sandbox.session` → `FencePlan.lease` → `Owner.lease`）或启动对账时，`crates/kernel/src/kernel/detail/ledger/windows/liveness.rs` 的 `current_owner` / `owners_state`、`crates/kernel/src/kernel/detail/ledger/windows/reconcile.rs` 的 `reconcile` 与 `crates/kernel/src/kernel/detail/ledger/windows/release.rs` 的 `release_fence` / `clean` / `clean_all` 要一起改；启动对账的接线在 `src/main.rs`。
- ACE 的读法只有一处：`crates/kernel/src/kernel/detail/acl/windows.rs` 的 `ace_parts` 按 ACE 头算 SID 偏移（标准 ACE 与回调 ACE 从第 8 字节起，对象 ACE 再加 Flags(4) 与在场的 GUID）。改覆盖的 ACE 类型或身份形状时，写后核对、诊断转储与 `crates/kernel/src/kernel/detail/confine/windows/tests.rs` 的对象 ACE 往返探针要一起看。
- 容器里**列目录**的判据：同一个授权叶子上，cmd 的 `dir` 与 PowerShell 的 `Get-ChildItem` 会被拒；cmd 的 `for` 枚举与 python 的 `os.listdir` / `os.scandir` 正常。所以「列自己的产物」用 `for` 枚举钉住（`crates/kernel/src/kernel/detail/confine/windows/tests.rs` 的 `container_roundtrip_sees_leaf_but_not_parent_content` 第四步），`dir` 不是可依赖的列举手段。
- **解释器按真身授权，容器 PATH 先换真身**：命令名经目录重解析点（符号链接 / 联接）进来时，`fence_env` 把容器 PATH 里的绝对目录项逐层换成真身（`crates/kernel/src/kernel/detail/launch.rs` 的 `canonical_path_var`），`interpreter_roots_for_exe` 只授真身安装根——容器不再按 junction 原路径搜索，链接对象因此不需要 DACL（此前靠 PATH 穿链接、只授首尾会漏掉中间联接；真机 nvm 的 `.nodejs` → `.link\nodejs` → 版本目录曾报 `node` 找不到）。不往链接或 `C:\hostedtoolcache` / `C:\Program Files` 这类大目录写 DACL：前者会被写后核对判成丢项，后者会触发整树继承重算（CI 上曾把 Python 工具调用拖过 120 秒）。相对项与取不到真身的项原样保留。预检与执行共用这份清单。
- **预检即终局**：解释器根先过 `interpreter_dir_usable`（已有 AAPP 只读、属主、或 `AccessCheck` 判出 `WRITE_DAC`）；不可用就直接记成必要落点缺失，**不尝试写**（`crates/kernel/src/kernel/detail/container/windows.rs`）。
- **解释器基线归机器级，判据要落到程序文件**：解释器是所有会话共用的，`prepare_fence` 走 `grant_machine_journaled`（`scope = machine`、不记归属），按会话收尾撤不掉它——按次记账时真机见过「某会话收尾撤掉别人正在用的这条，容器里 cmd 报 `Access is denied.`」。判定还要拿程序文件当见证：`interpreter_baseline_source`（`crates/kernel/src/kernel/detail/acl/windows.rs`）对安装根与程序文件各查一次，`grant_machine_journaled` 的 `witness` 参数也核它（`crates/kernel/src/kernel/detail/ledger/windows/journal.rs`）——只看落点会把「目录上有可继承 ACE、`node.exe` 上一条都没有」判成够用；补授权后仍不覆盖时打 `[诊断]` 如实留痕，不升级成预检失败。
- **同一落点的「复查 — 写 — 回滚」串行**：`crates/kernel/src/kernel/detail/ledger/windows/gate.rs` 的 `PathGate` 按落点路径拿命名互斥体（进程内与进程外同一把；`mutex_name` 把同一落点的不同写法规范化成一个名字），`grant_one_journaled` / `grant_machine_journaled` 在复查前拿、写完或回滚后放；锁序是「台账锁 → 路径锁」，两把锁从不嵌套（慢的 ACL 写在台账锁外）。
- 命令里的解释器有**基线**：`node <文件>` 的命令由围栏注入 `NODE_OPTIONS=--preserve-symlinks --preserve-symlinks-main`（`crates/kernel/src/kernel/detail/container/windows.rs`）——node 的 `fs.realpathSync` 会 lstat 卷根与祖先前缀，而这两类落点按设计不在可达范围；少了它，进程在脚本执行前就 EPERM 死。只在 Windows 注入（Landlock 不管读属性、seatbelt 已给祖先放行 `file-read-metadata`）；判据与 `interpreter_sites` 共用同一份 PATH 解析（`command_programs_in`）。
- **真机测试（`--fence-live`）**：`unwritable_interpreter_dir_never_silently_runs_unfenced`（`ProcTools` 的用例）断言三条：选「跑一次」才跑且回执如实标为无围栏；选「放弃」不执行；没有可回答的前端也不执行。宿主解释器的真身可授权时如实 env-skip（构造不出「授不上」这一态）；「写失败不报回滚、不撤预存 ACE」的契约由注入用例 `failed_write_keeps_preexisting_ace_and_never_says_rollback` 覆盖。
- **可达范围契约的真机证据**：`tests/windows/probes/reach.rs` 在授权过的容器里断言 PATH 名解释器目录可达、模块内程序与数据可达（正对照）、模块外绝对路径程序不可达、模块外数据 `READ-DENIED`；夹具按 `FencePlan::standalone` 的形态给（模块根只读、私有区可写、`product_home` 是夹具根），收尾按同一根撤 ACE 与 profile。
- 改 `procs` 的登记字段或回收判据时，本页的「三、长驻子进程的账与回收」、`src/main.rs` 的启动对账、`--doctor` 的 `processes` 字段与 `GET /api/processes` 的响应要一起看。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
| [`mechanisms.yaml`](mechanisms.yaml) | 机制与机制之间的层号（T0 双向比对，动过边就跑 `--write`） |
