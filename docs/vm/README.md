# vm（虚拟机档）

> `vm` 是一种**执行环境策略**，登记进 `sandbox` 的注册表（`src/units/business/vm/domain/policy.rs` 的 `VmPolicy`）；会话只说「用 `vm` 策略 + 参数 `guest: <虚拟根名>`」，解释权在本单元（口径见 [docs/sandbox/README.md](../sandbox/README.md)）。
> 定位：客机侧的承载判定、就绪检测与 guest 生命周期；运行包由 `packages` 选好并派生执行计划（`catalog::packages::api::ExecPlan`），本单元只消费它。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/vm/api.rs`

## 管什么 / 不管什么
- 管：**执行环境策略 `vm`**（自我介绍、声明校验、把「虚拟根名」解成客机事实）、客机侧承载判定与就绪检测（本机能不能承载虚拟机；缺哪几项、每项怎么补），以及 guest 生命周期（按会话租约起 / 跑 / 销毁）与 guest 只读诊断。
- 不管：**会话怎么选执行环境**（会话只存 `SandboxDecl` 与 `SandboxFacts`，见 `docs/session/session-model.md`）、**本机侧怎么隔离**（内核围栏与 `tools` 的 `host` 策略）。
- 不管：运行包契约、包库与选包（`packages`）、会话与档案（`session`）、工作区与沙箱（`workspace`，本单元只收它给的中立路径）、模块清单（`modules`，只消费它声明的 `runtimes`）、实际执行工具（`tools`）。

## 入站契约与状态归属
- 入站面：`api::Vm`（`guest_start` / `guest_run` / `guest_wait_agent` / `guest_stop` / `guest_leases` / `guest_diagnose`）+ 就绪与共享链的纯函数（`tier_readiness` / `tier_refusal` / `vm_requirements` / `capability_refusal` / `share_chain`）+ `vm_policy(root, probe, vm, tools, fixer)`（组合根用它把 `vm` 策略登记进 `SandboxPolicies`；第五参是策略自己登记的补齐器）；执行计划与入口诊断在 `catalog`（`packages` / `modules`），镜像派生在 `sandbox`。
- 管：**一次销毁的自足任务** `GuestStop`（`src/units/business/vm/service/job.rs`）——调用方算出租约、在本线程 `run`，销毁要等 guest 落盘。
- 出站端口 `VmEngine` / `ShareBackend` 只由 `service.rs` 持有（R12）；`GuestVm` / `GuestChannel` 由引擎在 boot 时交出。
- `TargetSpec`（侧 + 客机名 + 定版）是共享形状（在 `exec_model`），本单元只读它；策略声明到它的换算是 `SandboxDecl::target(&facts)`。包库与选包在 `packages`。
- 状态归属：虚拟根在项目内 `data/.vm/guest/<名>`；可写层在 `data/.vm/overlays/<租约>.qcow2`；构建缓存卷在 `data/.vm/build-cache/`（归 `builds`）；guest 租约按主会话树。

## 依赖图位置（由源码的 `::api` 引用推导）
- 经 `::api` 用到：`catalog`、`exec_model`、`kernel`、`registry_model`、`sandbox`（登记 `vm` 策略要 `SandboxPolicy` / `PolicyDecl` / `SandboxFacts`）、`vmstore`（`resolve_guest`）
- 谁在用我：`entry`、`lifecycle`、`maintenance`、`presentation`、`provision`、`runtime`、`system`、`session_ops`

## 一、适配器与组合
- 引擎：`QemuEngine`（唯一引擎）。
- 命令通道：`QemuHandle`（QEMU + QGA）；chardev 就绪前连上的那条会被 QEMU RST，握手失败即重连再握手——通道被换掉不是故障。
- 共享后端（用户档，默认在前）：`VirtioFsShare`（QEMU vhost-user-fs，Linux 默认档）、`NinePShare`（挂载式共享，Linux 回退档）、`SmbShare`（用户态 SMB helper + guestfwd 隧道，Windows 默认档，硬前置）、`CopyShare`（QGA 复制，仅开发 / 应急，`SOLOMNI_VM_SHARE=copy`，不参与用户链）。
- 平台组合是数据（`default_combos` / `share_chain`）：共享档在起 guest 那一刻按候选挑，不在装配期定；空候选只从用户档里挑，copy 只有在显式候选（开发 / 应急开关）里才会被选。
- 加速器只用硬件加速：`accel=kvm` / `accel=whpx` / `accel=hvf`；不退回软件模拟（TCG）——软件模拟慢到没有可用性（同一台 guest 慢 2–5 倍，共享挂载会在慢启动里间歇失败），没有硬件加速时虚拟机档就绪项判否、启动如实拒绝。
- 共享要隧道时给 `restrict=on` 网卡；共享挂载（Windows 的 SMB/cifs）有界重试 3 次，仍失败才判这次起 guest 失败，并在回执里给出尝试次数与最后一次 mount 报错；smbd 自己的输出带 `[虚拟机] smbd：` 前缀转出来，不和 guest 侧现场混在一起。

## 二、执行分派与就绪

> 就绪判定的**问法**在 `sandbox`（`SandboxPolicies::machine` / `readiness` / `refusal`）：本单元只实现虚拟机策略要答的那几项，会话侧（`session_ops` / `turn` / `system`）不认策略 id、不拼判据。
- 会话的事实是客机侧（`SandboxFacts.side == guest`）时把模块命令交给 guest；建会话 / 启用历史会话时装配并拉起，删除会话时销毁（proxy 根创建时只装配，首次生成前再拉起整棵树共享的那台 guest）。
- 改配按装配输入变化重建：模块集合 / 执行环境策略 / 虚拟根 / 定版变了才重建；只改模型或权限不重建；出站网络随会话 `AccessPlan.net`，改它会重算会话策略而不是走全局开关。
- 一个主会话树共用一台 guest：guest 租约 = 顶层工作名（proxy 树 = 代理根名），multi_node 节点 / proxy 根与其子工作的工具租约都指向它（proxy 根自己的 shell / 文件工具也在这台 guest 里执行）；主机围栏租约仍按子会话（`FencePlan.lease` 与客机租约分开：客机租约在装配期经 `sandbox::api::OpenRequest.lease` 交给执行句柄）。
- 环境属于主会话：执行环境声明（策略 id + `params.guest` + `pins`）由人建主会话时决定，子会话只读继承；核心代理的 `create_session` 不接受模型自选环境。
- 出站网络是会话事实（`AccessPlan.net`，由执行环境策略与权限档编译），不是全局开关：虚拟机档决定 guest 网卡；本机档由平台围栏决定（Windows `internetClient`、macOS `network-outbound`、Linux `net=false` 用 seccomp 拒绝非本地 socket；Linux `net=true` 不装网络过滤器，不限制入站 / 绑定）；`online` 要求策略声明 `net_public`，Windows 只放行公网出站，不授 private network / loopback。
- guest 装配按整棵树聚合：plan / 沙箱 / 包冲突 / 定版取作用域根与整棵子树的并集；新子会话的包已被运行 guest 装载就直接加入，引入新包时要求树空闲后按新装配重建，不做运行包动态加载。
- 建 / 改配 / 删除会话都分两段：核心线程只做校验、占名与出计划，起停 guest 在调用方线程上跑，核心不陪着等 guest。
- 就绪项 `guest` 按平台验收数据表（`VERIFIED_HOSTS` = linux / windows）放开，并带上本平台已实现的组合。

<!-- BEGIN:platform-status -->
> 已真机验收：Linux、Windows；未验：macOS（缺口见 `tests/macos/gaps.yaml`）。
<!-- END:platform-status -->

- 组合：Linux QEMU/KVM + virtiofs（virtiofsd 不在场或不能执行时退 9p）；Windows QEMU/WHPX + SMB guestfwd（缺 smbd 时虚拟机档不可用，先补齐，不降级）。
- Windows 的 SMB/cifs 共享盘用 `mfsymlinks` 模拟符号链接（Minshall+French 链接，宿主侧看到的是普通文件）、`file_mode=0755` 合成带 x 的权限位（全体文件可执行；`chmod` 不逐文件生效，逐文件 mode 要另做 metadata 层）。Linux 宿主的 virtiofs / 9p 直接透传宿主文件模式，不套这组参数。
- Windows 验收前提：硬件加速（WHPX）可用——`accel` 取 `whpx`（`src/units/business/vm/detail/qemu.rs:26`）；取不到时虚拟机档就绪项判否，启动如实报「本平台没有可用的硬件加速：虚拟机档只走硬件加速（KVM / WHPX / HVF），不退回软件模拟」（`src/units/business/vm/detail/qemu.rs:236`），不降级。
- guest 内诊断入口：CLI 交互命令 `diagnose <会话>` 造一次 `guest_diagnose` 动作（`各单元的 commands.yaml`，人的命令面，参数 `session_id` 必填非空）——只读列出 guest 进程表（pid / ppid / 状态 / CPU 占用 / RSS / 运行时长 / 命令与参数）、CPU 汇总、内存、负载、挂载与内核 / 核数；诊断本身只读、不写 guest 文件（为复用既有 fenced 通道，宿主会按既有机制写一份策略临时文件，helper 读取后立即删除）、不改会话状态、不套 per-agent 围栏，guest 内走 helper 的只读诊断模式，宿主侧只用已持有的 QGA 通道（不新增外部端口，见 `src/units/business/vm/service.rs` 的 `guest_diagnose`）。
- 诊断失败如实分类：没有活 guest / 只有 Linux guest / QGA 通道不通 / guest 诊断助手不在或不支持 / guest 缺 python3 / 诊断超时 / 输出不可解析；「读不到」不说成「没有进程」（`src/units/business/vm/domain/diagnose.rs`）。
- 验收证据：T5 旅程 `vm` 段（`tests/cross-platform/e2e/driver.js`，`SOLOMNI_VM_LIVE=1` 才跑）验 guest 内工具与 shell、私沙写回宿主、按「停止」后 guest 不留残留进程、删会话销毁 guest 与共享守护进程而不动外部根；外部工作区子场景按**当次允许集**判四条——shell 读外部根被拒且回执带 EACCES（errno=13）、声明 `fs.read: workspace` 的夹具模块 `wsprobe` 读得到宿主写下的 marker（这条才证明外部根真挂进 guest）、写外部根被拒且宿主不出现该文件、写私沙落回宿主；Linux 的 9p / virtiofs 两趟与 Windows 的 SMB/cifs（含 `SOLOMNI_UNC_ROOT` 给的 UNC 外部根）均已验。虚拟根产物本身（ext4 块大小与特权位 / 属主回填）由 T4 探针 `tests/linux/probes/guest_image.rs` 用清单的同一份 `rootfs.ext4` 验（Windows 用同一份 ext4，不再有单独的 qcow2）。
- 共享后端按平台组合验：Windows 走 WHPX + SMB；Linux 走 KVM，virtiofs 与 9p 两趟各跑一次，实际档位由 guest 挂载表的 `fstype` 判（见 [rules/testing/execution-ci.md](../../rules/testing/execution-ci.md) 的「虚拟机档与真机行为（本地 opt-in）」）。
- 诊断的真机断言也在 `vm` 段里：guest 里起一个后台忙进程后，`guest_diagnose` 要列出该 pid 与 CPU / 内存 / 负载 / 挂载——那张挂载表同时就是共享档的判据。
- 多台虚拟机档会话并发时各写自己的每租约可写层（不共写基础镜像），同时台上限 `max_guests`（见「五、并发与可写层」）。
- macOS 组合：缺 QEMU 取包与 Apple vz 引擎 + 自研 agent（vsock 通道）；缺口与验收标准只记在 `tests/macos/gaps.yaml`。

## 三、判据与预检
- 判据分两层：机器能力（`vm_capability`：hypervisor / guest 后端 / 引擎 / 共享档）决定虚拟机能不能选；虚拟根是会话级参数（`SandboxDecl.params.guest`）——创建（`create_session` 的 `guest`）或会话配置里从清单选（界面给下拉，不让人填路径），保存 /「开始」时才合并成严格判据（`tier_readiness` / `tier_refusal`）。
- 会话级还会检查所选 guest 的 `clients` 有没有本平台用户档能承载的，没有就在起 guest 前拒绝并指路 `guest.yaml`。
- 静态预检在「开始」那一刻一次走完：机器能力 × 虚拟根（名字 → `data/.vm/guest/<名>`，`vmstore::api::resolve_guest`）× guest 能力画像（基础 `guest.yaml` 加已安装且 target / protocol 兼容的 `guest-tools` manifest 的 `runtimes`）× 模块声明 × `packages` 的选包计划。
- 共享档按所选 guest 的 `clients` 再判：没有本平台用户档能承载的客户端就在起 guest 前拒绝，并指路 `guest.yaml`；copy 不参与这条判据（开发 / 应急开关除外）。
- 外部工作区路径必须能在 guest 内表示：虚拟机档起 guest 前校验会话树根与（外部绑定时）外部工作区根都能经路径桥往返；Windows 的 UNC 路径经保留段编码后可表示（guest 内写成 `/solomni-host/unc/<server>/<share>/…`），虚拟机档因此支持 UNC 外部根；卷 GUID 形态与非 UTF-8 路径仍拒绝（没有单射的 guest 写法）。
- 模块工具的入口（`module.yaml` 的 `tools.<名>.command`）：相对路径入口必须在场且能跑；两档都查——虚拟机档按 guest 的 os 解析名字，跨平台还看文件形式（宿主编出来的产物在 guest 里跑不了，一样算缺）。
- 前置检测是一份逐项清单（机器能力 `vm::vm_requirements`，界面与 `--doctor` 照抄同一份）：虚拟机监视器、guest 本体、共享档、QEMU（引擎）；虚拟根（会话级）在保存 /「开始」时合并进来；每项给出"现状 + 怎么补"。
- 共享档是硬前置：用户共享链为空则虚拟机档不可用；Linux 缺 `virtiofsd` 仍可用 9p；Windows 缺 `smbd` 直接拒绝（先补齐，copy 不兜底）。
- 缺任何一项都如实拒绝、先预检再启动（不拉一台跑不了工具的 guest）：`packages::plan_guest`（`src/units/business/catalog/packages/domain/run_plan.rs`）对缺包返回问题，`diagnose_text` 给出「把包放进 `data/runtimes/`、或让镜像声明」的说法；执行计划由 `packages` 派生，本单元只按它装配挂载与软链（`src/units/business/vm/domain/guest.rs` 的 `mounts_from` / `package_setup_scripts`）。
- 本机承载不了（本机没有虚拟机监视器 / guest 后端未通过验收 / 引擎或共享档不在场）= 虚拟机档不允许创建或改入，配置界面禁用并说明缺什么——这是用户环境问题，不是选型问题。

## 四、运行包装配（消费 `PackagePlan`）
- `packages` 做选型诊断（缺包 / 定版 / 冲突），`vm` 消费它给出的 `PackagePlan` 派生装配计划（装载顺序、虚拟根）。
- 本机档：脚本直接在宿主上跑；`packages` 按宿主目标选 `prefix` 包，把包 `bin/` 前置到本次执行的 PATH，包内容根只读放行给围栏。
- 本机档就绪：运行包优先；基础能力由项目内 base profile 满足，缺失时用宿主回退——回退不是无条件可用：Windows 上还要围栏能授权（按真身安装根判：已有足够权限项、目录属主是当前用户、或当前用户对该目录有 WRITE_DAC；命令名经链接进来时容器 PATH 先换真身，链接本身不授），否则如实报不可用，不拿系统目录硬跑。
- 本机档定版只认包；多版本而没有定版 = 该模块的工具不可用并提示定版；没有包、没有 base、也没有可用回退 = 缺能力；`system` 类包不服务本机档。
- 直接动作、常驻服务、`--build` 与成员循环同一把尺子；它们没有定版入口，多版本取包库稳定序第一个；运行包集合在会话装配时固定，放入新包后重新启用会话生效。
- 虚拟机档装载（只发生在虚拟机档）：prefix 包在起 guest 后把 `<prefix>/bin/*` 软链进 `/usr/local/bin`（裸名命令因此可用）；system 包按 `provides_paths` 把只读载荷叠写进系统路径（复制合并 + "已叠"标记，失败不落标记）。
- 虚拟机档缺包 = 该模块的工具跑不了：在「开始」那一刻如实拒绝（不拉一台跑不了工具的 guest——没有工具，用户完不成工作，降级对他没有意义）；能力由两处之一满足：`data/runtimes/` 包库，或 guest 里可用（基础 `guest.yaml` 加 `guest-tools` manifest；产品基础层不再静态宣称运行能力，manifest 的 `runtimes` 才可信）。
- 选型不成立（同一能力多版本而用户没定版 / 定版指定的版本不在库里 / 两个包写进同一处路径）=「开始」那一刻如实拒绝，由用户解决选型后再开始。
- 模块工具在 guest 里只能串行（`module.yaml` 的 `tools.<名>.parallel` 不改变这一点）：同一租约一把锁、一台 guest 只有一条 QGA 命令通道；`parallel` 表达的是"可并发"的意图，在不具备并发条件的执行环境里以串行为准（不算违约）。

## 五、并发与可写层
- 每个主会话树一条 guest 租约（固定 `-m 2048 -smp 2`）；multi_node 节点子会话与 proxy 根及其子工作都共用这一条。
- 同时台上限是设置项 `max_guests`（默认 2，0 = 不限制），按主会话树计数，到上限如实拒绝；同一租约重启不占新名额（见 `rules/specs/registry.md` 与 `src/units/business/vm/domain/exec.rs` 的 `admit_guest`）。
- 会话启动时用 qemu-img 在基础镜像上建一份每租约可写层（`data/.vm/overlays/<租约>.qcow2`），删会话即丢——多台并发不同写一份基础镜像。
- 启用 = 按基础镜像重建 guest：guest 内未落到宿主挂载点（共享区 / 外部工作区 / 沙箱 / 模块目录）的改动不保留。
- 每租约还有一块 guest 本地执行卷（`data/.vm/overlays/<租约>.exec.qcow2`，8 GiB 稀疏、第二块 virtio-blk `/dev/vdb`，每次起 guest 重建并挂在 `/var/lib/solomni/work`）：**只有 shell 调用**用它上面的家目录作 `HOME`（`/var/lib/solomni/work/agents/<私沙目录名>`），`TMPDIR` / `TMP` / `TEMP` 指其 `tmp`，`PATH` 前置其 `.local/bin` 与 `bin`；模块工具的 `HOME` 仍是模块 userdata，不受影响；本地家目录里的 work 入口软链回沙箱自己的 work 目录，`solomni work` 仍走受控端点（`crates/work/src/endpoint.rs` 的 `CONFIG_REL`）。helper 在 Landlock restrict 前建好这棵家目录并纳入该次允许集（rw）。它只补 guest 本地的可写可执行的 POSIX 面，不是宿主共享工作树的替代——工作树仍以宿主挂载为准。
- root 只有磁盘镜像一种（qcow2 / raw ext4；`sandbox::api::classify_base` 只认这个）：会话每次叠一份每租约可写层，谁也不写基础镜像；有内核就直启（`root=/dev/vda`），没有就靠镜像自带引导。
- 还原到初始状态：设置 → 存储空间 / `solomni --provision --reset=<虚拟根> --yes` 会删掉 `data/.vm/guest/<名>` 再按清单重装（不备份、不可撤销）；成功后同时清该虚拟根的构建缓存；它不是删除虚拟根：基础镜像仍会重建出来；有活跃 guest 或构建锁时拒绝。
- guest 内 per-agent 能力租约（capability lease）：宿主把当次 `FencePlan` 翻成 `GuestAccess`（带会话 lease id、agent、rw/ro/ro_tree/private/exec_home、net、超时），随执行下发一次；guest helper 在内核用 Landlock + no_new_privs 逐次强制。没有“每条命令回宿主问权限”的 RPC：shell 里继承同一份 Landlock，本地 filetools 也走同一份租约；`work` 等宿主数据操作仍需一次合并的宿主端点请求。helper 缺失或装不上时 fail-closed，不回退到无围栏执行。
- per-agent 围栏只支持 Linux guest；Windows / macOS guest 未适配，按不支持处理；同 guest 内仍是同一 UID/root，per-agent 进程信号、`/proc` 与 `system` 包的全局可见性不在承诺内。
- 本次隔离覆盖文件系统可达范围，并对齐本机 Linux 的只读基线（与本机共用 `crates/kernel/src/kernel/contracts/fence.rs` 的 `LINUX_READ_ONLY_BASELINE`，含 DNS 配置与 Debian / RHEL 的 CA 路径）、解释器目录（PATH 名的解释器所在安装根，并沿 shebang / `env` 的下一跳把真身安装根一起放行；cwd 里直接执行的相对脚本也按它的 shebang 追解释器）、`cwd`、env 白名单、按 `GuestRun.timeout_secs` 超时杀整棵进程树与输出体积护栏（传输/内存用，1M 字符；模型可见的 16k 由宿主预算统一收口）。只读基线里的 `/dev/null` 例外给写权（标准重定向要能丢弃输出，`2>/dev/null` 不能 EACCES）。guest 通道产出与本机同形的正文与状态行（`[shell]` 收尾四态；cwd·耗时尾行由工具层追加）：超时 / 信号由 `src/units/business/vm/detail/guest_helper.rs` 的机器标记（`solomni-guest-fence: timeout` / `solomni-guest-fence: signal`）表达、用户停止按宿主取消旗判定，通道翻译成状态行、不写人读句（装配见 `crates/kernel/src/kernel/domain/receipt.rs`）。
- 网络按 per-call `GuestAccess.net`：false 时 helper 在子进程前 `unshare(CLONE_NEWNET)`，失败 fail-closed；guest 网卡随会话 `AccessPlan.net`，没有 VM 级全局开关。
- 用户在生成中按停止：host 置取消旗后经 QGA 给 guest helper 发 SIGTERM，helper 杀掉子进程组并退出；`timeout_secs` 仍照常收口。
- 稳定挂载根：共享 guest 只挂三个稳定根——会话树根（各 agent 私沙与 `.work` 的父目录，rw）、外部工作区根（仅根会话绑定外部工作区时，rw）、模块树根（rw）；内部布局下共享区在会话树内、不重复挂，外部绑定时会话树根与外部根互不包含、各挂一条。新 agent 沙箱按会话树根出现、新模块目录按模块树根出现，不逐项枚举挂载；具体某个 agent 能看什么由当次围栏决定。外部工作区根挂 rw：`src/units/business/vm/service.rs` 会把只读挂载无条件并入每次调用的允许集，只读会让它绕过按次授权；**版本化工作区的共享主副本默认不进按次允许集**——`shell` 调用永远拿不到它（判据在 `src/tests/permission.rs` 的 `workspace_read_grant_follows_the_module_declaration`），只有声明 `permissions.fs.read: workspace` 的那个模块、它那一次调用拿到只读授予（`src/units/business/tools/domain/fence.rs` 的 `for_call`）；容器里的进程要读没声明的共享文件先由工作树工具检出到当前沙箱，写一律走宿主侧 `work_add` / `work_commit` / `work_push`；plain 工作区没有分离的主副本，共享树就是可写 `home`、整棵进允许集。挂载只是可见范围的管道：读不到共享区里的文件是围栏在拒（EACCES），不是没挂上（ENOENT）——两条判据都在 T5 旅程 `vm` 段的外部工作区子场景里各钉一次。
- 运行包集合仍是启动期装配：新子会话只加模块、不加新包时直接加入运行中的 guest；包集合变化按新计划重建共享 guest（要求树空闲）；`system` 包仍按 guest 全局叠写，per-agent 只保证文件可达范围，不承诺系统包隔离。
- 宿主侧一次性程序（`qemu-img`、镜像初始化、构建与复制）受 `settings.yaml` 的 `limits.processes` / `limits.processes_per_owner` 约束（后台车道，满则排队）；长驻 QEMU 与共享守护不占这份配额，它们由 `max_guests` 与进程账约束。
- 每个 QEMU 与共享进程起时记账（`data/state/` 的 `processes.json`，`crates/kernel/src/kernel/detail/procs.rs`：用途 + 归属 + 标记），销毁时注销。
- 共享守护进程（`virtiofsd` / SMB helper）由对应共享后端按租约起停：起时进同一份进程账并绑父死子亡，释放时清理（`virtiofsd` 按进程组）。
- 父死子亡：核心被强杀也不留孤儿攥着镜像；三平台机制见 `docs/kernel/README.md` 的「长驻子进程的账与回收」。
- 起停本身不在核心线程上跑（两段式见 `docs/runtime/README.md` 的「长步骤的边界」）。
- 执行路径上 guest 表锁只用来取租约，`exec` 在该租约自己的锁下跑：跨租约并行、同一租约串行；工作区版本库的写闸同理按工作分。

## 六、依赖、虚拟根与构建期自证

- 依赖由 `provision` 单元按清单（`dependencies.yaml` + `links.yaml`，需用户同意、只写项目内）装进 `data/.vm/`。
- 依赖（QEMU / `virtiofsd` / SMB helper / 镜像）不预置、不分发（解归档的入口程序装完补可执行位——便携包里的 zip 常常不带 unix 权限位），由 `provision` 单元在 Linux / Windows 上按 `dependencies.yaml` + `links.yaml` 下载并解包进项目内 `data/.vm/`（需用户同意；入口 `solomni --provision --ensure --yes`；下载后按台账核对 sha256——自托管资产在清单条目里（`release:<tag>/<资产>` + `sha256:`）、链接类在 `links.yaml` 里成对，不 pin 的源如实不校验）。
- 产品检测、指路并给出补齐入口；`qemu_path` / `virtiofsd_path` / `smbd_path` 可登记（配置界面的「外部工具」写这三项，登记值优先，写空 = 回自动发现）。
- **两平台共用一份 guest 虚拟根 `debian-13`**：基础条 `vm.guest.debian-13`（`os: any`、`kind: archive`）从 `guest/debian-13-<快照>` 的 release 下载 `debian-13-amd64-<快照>.tar.xz` 解到 `data/.vm/guest/debian-13`——`rootfs.ext4` + 通用内核 `vmlinuz` + `initrd.img` + `guest.yaml`。构造只在 Linux 构建机（隐藏模式 `solomni --build-guest-image`）做：固定 Debian 快照 → 通用内核 → qemu-guest-agent → initrd → 基础共享客户端 → 禁用 cloud-init → ext4 → 属性回填；不烘 Python / Node / GCC / TypeScript，不放 `solomni-mini` / guest helper。
- 运行能力是独立的 **guest-tools 层**：Linux 构建机运行 `solomni --build-guest-tools` 从基础 rootfs 解树、装并自证工具链、写 manifest，产出 `data/.vm/guest/debian-13/tools/<version>/guest-tools.qcow2`（backing = 基础 `rootfs.ext4`）+ `guest-tools.json` + `SHA256SUMS`，tools/current.json 指当前版本。此层不再装 `solomni-mini` / guest helper；独立 `.github/workflows/solomni-mini.yml` 把 mini 与协议耦合的 helper 发到单一滚动 release `solomni-mini/linux-x86_64`，宿主起会话 guest 时经 QGA 注入 `/opt/solomni/bin/solomni`。宿主 `classify_base` 只合并 target / protocol 兼容的已安装 manifest；起 guest 时把工具层 qcow2 作为 `image.disk` 再叠每租约可写层。细节见 [docs/provision/README.md](../provision/README.md)。
- guest 更新频道：固定 `guest.tools.channel` 指向只滚动覆盖的 `guest-tools-channel` release 的 `stable.json`。manifest 的 `schema: 1` / `generation` 之外，分三区：`targets`（guest-tools 的 target/version/url/sha256/size/base_abi/protocol/min_host/manifest_*）、`guests`（基础虚拟根的 version/url/归档 sha256/size）、`solomni_mini`（version/url/归档 sha256/size/可执行文件 `binary_sha256`）。`guest-image.yml`、`guest-tools.yml`、`solomni-mini.yml` 每次发布都会读改写同一份 manifest，只改自己那一段并递增 generation（三者在同一 concurrency 组串行，避免互相覆盖）。`build-guest-cli.js` 只是本地开发/构建入口，不是正常运行时流程。
- 更新检查与显式升级：产品启动时只做只读检查——交互式 CLI 调 `guest_tools_update::startup` 读统一频道 hash 状态（24h 限频缓存 `data/.vm/update-check.json`，后台刷新，不阻塞），有缓存结论时在 stderr 提醒；Web 外壳启动时读 `/api/guest-tools` 并显示顶部 `update-banner`。同一份状态比较：guest-tools 的已装 manifest sha256、基础虚拟根的 `dependencies.yaml` sha256 pin、solomni-mini 的本地可执行文件 sha256 与频道 `binary_sha256`。设置 `check_updates` 默认开，设置 → 安装与更新的复选框可关（关闭后启动不检查）。启动检查只提醒、不下载、不安装。用户显式运行 `solomni system update [all|guest-tools|solomni-mini]`：缺 `--yes` 只列可用更新，`--yes` 才经统一频道 sha256/size 校验安装 guest-tools / solomni-mini；基础虚拟根的新快照只提示、随产品依赖 pin 升级，不在 `system update` 中替换。Web 的 设置 → 安装与更新 是同一能力的可视化入口（确认后安装）。
- Windows 与 Linux 一样走 `-kernel` / `-initrd` / `-append console=ttyS0 root=/dev/vda rw` 直启（`-drive if=virtio` 指向每租约可写层）：不再有单独的 Windows qcow2、cloud-init 首启或运行期 apt 装包。
- Linux 基础镜像由 `unshare -r` + `mke2fs -d` 打成普通 ext4 磁盘根（镜像里的属主才是 root）；打包后按源镜像回填特权位与 uid/gid——rdump 与 mke2fs 都拿不到它们。C/C++ 走 guest-tools 层里 Debian 包的 `/usr/bin/gcc`、`/usr/bin/g++`（以及 gdb / pkg-config / cmake / ninja-build / autoconf / automake / patch / zip / unzip / git / python3-pip / python3-venv / python3-dev 等常用开发工具），Node 走官方发行包的固定 URL + sha256；这些都在独立工具层，不在基础镜像。
- 虚拟根 = 项目内 `data/.vm/guest/<名>` 的一格目录：一份磁盘镜像（`rootfs.ext4` / `rootfs.qcow2` / `disk.qcow2` / `disk.raw` / `rootdisk.qcow2`）——会话的每租约可写层叠在它上面；可选 `vmlinuz` / `initrd.img`（有内核就直启并传 `root=/dev/vda`，没有就靠镜像自带引导）。
- 一格目录里的 `guest.yaml` 声明基础画像（`id` / `arch` / `os` / `agent` / `clients`）；产品基础镜像的 `runtimes` 为空。宿主 `classify_base` 再把已安装且兼容的 guest-tools manifest 的 `runtimes` 并入能力画像，选型诊断据此不必再要 `data/runtimes/` 包。自定义镜像的 `guest.yaml` 缺省按目录名与 Debian 默认（os 缺省 linux），不认识的值如实拒收。
- 清单（`dependencies.yaml`）给每条 guest 条目一个 `guest:` 名（当前只有一条 `debian-13`，两平台同一份）；名字按 guest 的「发行版-大版本」取，不按宿主平台取。界面读 provision 的虚拟根清单，不自己看盘。
- 真机验收的门槛：总闸 `SOLOMNI_VM_LIVE=1`（旅程段与平台探针都读它，缺省打 `[探针]` 跳过，不算通过）；`SOLOMNI_VM_QEMU` / `SOLOMNI_VM_VIRTIOFSD` 是夹具登记进 `settings.yaml` 的**工具路径**，登记与否决定这一趟算哪一共享档——Linux 要跑两趟：装了 virtiofsd 并登记它跑 virtiofs，本机确实没有 virtiofsd 时跑 9p；`SOLOMNI_VM_GUEST` 点名虚拟根，不设就取清单里装齐的那个（名字不写死在测试里）；`SOLOMNI_UNC_ROOT` 给第二个外部根。Windows 的 smbd 没有环境变量入口，走清单补齐或登记的 `smbd_path`。完整约定见 [rules/testing/execution-ci.md](../../rules/testing/execution-ci.md) 的「虚拟机档与真机行为（本地 opt-in）」。
- 共享边界的读写验收按**当次允许集**判，不另设只读挂载档的探针（判据见本文「稳定挂载根」）：`vm` 旅程段的外部工作区子场景钉四条——只读授予写不进且宿主目录不出现新文件、可写挂载的写入实时落回宿主，另两条分辨「不给读」（EACCES，errno=13）与「没挂上」（ENOENT）。Linux 的 9p / virtiofs 两趟与 Windows 的 SMB/cifs（含 UNC 外部根）均已拿到证据。
- 取消的真机证据在 `vm` 旅程段里：一条长命令跑着时按「停止」，回执要 `[shell] 用户停止`、guest 内不留残留 `sleep`、会话不再在跑——判决以无孤儿 + 快速返回为准（不依赖共享后端）。`timeout_secs` 到点的超时回执与「两台 guest 共用一份基础镜像而互不写坏」的并发可写层当前没有等价用例，记在 `tests/gaps.yaml` 的 `vm.live-overlay-and-timeout`。
- 直调通道只到状态行，cwd·耗时尾行由工具层在端到端 shell 回执里追加（见 [tools-and-roles.md](../tools/tools-and-roles.md) 的「执行类系统工具：shell」）。
- macOS 保持检测 + 指路（缺口见 `tests/macos/gaps.yaml`）；产品侧构造链当前只有 Debian 配方，其它 Linux 发行版可用预构造镜像 + `guest.yaml`。

## 七、多平台组合与路径桥
- 宿主 / 引擎 / guest / 通道 / 共享五轴都可插——"统一 Debian guest"只是默认实例，不是硬约束。
- 端口职责（适配器默认在前）：`VmEngine` 探测可用性、拉 / 停 VM、加速器、磁盘、网卡 → `QemuEngine`（三平台）；`GuestImage` 镜像描述：id / arch / os / 磁盘镜像 / kernel / initrd / agent / 声明的共享客户端与运行能力 → 虚拟根 `debian-13`（默认，画像 id `debian-13-genericcloud-amd64`）、用户自备；`GuestChannel` 在 guest 里执行、文件读写、销毁 → `QemuHandle`（QEMU + QGA）；`ShareBackend` 宿主↔guest 共享，声明支持的引擎与 guest → `VirtioFsShare`（Linux 默认）、`NinePShare`（Linux 回退）、`SmbShare`（Windows 默认，guestfwd + 用户态 smbd helper）、`CopyShare`（仅开发 / 应急）、`NoneShare`（内部无共享，供给编排）。
- 各平台用户共享链（性能优先）：Linux QEMU + virtiofs（默认；缺 virtiofsd 时退 9p）+ `accel=kvm`，链路 virtiofs → 9p；macOS QEMU（未通过验收，缺口见 `tests/macos/gaps.yaml`）+ 9p + `accel=hvf`；Windows QEMU + smb（已验，硬前置）+ `accel=whpx`。
- copy 不在任何用户链里；只有进程级开发 / 应急开关（`SOLOMNI_VM_SHARE=copy`）会把它作为该进程 VM 会话的唯一候选，并在日志里警告性能不可用；自定义 guest 没有声明本平台可承载的客户端时，`tier_readiness` 在起 guest 前拒绝。
- 模块构建也能落 guest（创建会话前自动补编；手动入口是 `solomni --build=<模块 id> --guest=<虚拟根>`），细节见 `docs/builds/README.md`。
- 包库在 `packages` 单元：契约、扫描与选包都在那里；`vm` 只消费 `PackagePlan` 做挂载 / 软链 / 叠写，不再持有 `PackageSource`。
- 就绪检测按组合逐项报"现状 + 怎么补"；"验过没有"是数据表（`VERIFIED_HOSTS`），不是平台 `cfg`。
- 路径桥（`crates/kernel/src/kernel/domain/path_bridge.rs`，宿主与 `sandbox` 共用同一份）：宿主路径 ↔ guest 路径只有一座桥；同方言时恒等（宿主路径原样在 guest 里成立）；跨方言时编进镜像根（宿主 `D:\a\b` → POSIX guest `/solomni-host/d/a/b`；POSIX 宿主 → Windows guest `C:\solomni-host\…`，非法字符转义）；UNC 根编成保留段（宿主 `\\server\share\a` → `/solomni-host/unc/server/share/a`，盘符段只可能是单字母，两种段不会撞）；宿主文件系统自己的错误（例如 Windows 对 `<>` 这类非法文件名的错误码）会原样出现在 guest 的回执里——这是共享盘语义，不是 guest 内核的判定。
- 挂载表优先：宿主路径落在某个已挂稳定根 / 包根内时用该挂载的 guest 点，表外才退镜像根；外部工作区根同样由桥给挂载点（内部布局下共享区在会话树内，不额外挂）。
- 挂载点与命令装配（`cwd` / 路径型 `env`）都走路径桥；反向也走它：系统工具跑在宿主侧，靠它把模型给的 guest 写法译回宿主路径（`PathCodec`，见 `docs/tools/tools-and-roles.md` 的「路径模型」）。起 guest 前校验每个稳定根都能经桥往返（`check_stable_roots`）；UNC 经保留段编码后往返成立（虚拟机档因此支持 UNC 外部根），卷 GUID 与非 UTF-8 如实拒绝。
- 工作环境提示词按**事实**分发（`prompts/shared/tools.yaml` 的 `envs` / `env_shared` 的 `when`）：`sandbox`（host / vm）与 `os` 选中平台块——虚拟机档给出的路径就是 guest 内路径；`shared`（direct / versioned）单独选中共享区说明。系统工具与模块工具同一套写法（路径规矩只在提示词册的 `path_rules` 里说一次，核心在寻址前翻译）。
- 补齐入口是界面里的一个动作：虚拟机档不可用、或选中的虚拟根未装齐时，配置面板与创建向导给出「补齐虚拟机依赖」（先看清单与体积、再确认下载、按进度长轮询）；CLI `solomni --provision --ensure --yes` 是没有界面时的等价路径。
- 两件外部工具（QEMU + 本平台共享 helper）的位置只有一个解析器：`provision::api::vm_tools` 把设置登记值与项目内补齐那份收成一份 `VmTools`，判据、启动装配与 `--doctor` 都读它，界面不另算一套。
- 三条路与优先序：登记值 → 项目内补齐 → PATH。登记了就以登记的为准（登记值不在场判否，不偷偷改用项目内那份；文案会说清项目内那份在哪、清空登记即可改用）。每次判据取用时现算，装完即生效，不必重启。
- 现状报表：`provision::api::vm_tools_report` 把两件工具收成 `ToolReport`（登记值 / 项目内那份 / 这次实际用哪份 / 来源 / 状态），界面的「外部工具」小节与 `--doctor` 读同一份，不各自拼路径。
- 共享后端也在此列：用户档在装配期持有，哪一档在起 guest 那一刻按 `share_chain` 的候选挑——装完 virtiofsd / smbd，下一次启动就用上。
- 开发 / 应急 copy：进程启动时设 `SOLOMNI_VM_SHARE=copy`，该进程的 VM 会话强制走 copy（QGA 复制），日志打警告；它不在用户链、不进用户界面；只在开发 / 运维细则里出现，普通进程不装配它。

## 改动本单元时必须同步
- `rules/specs/runtime.md` → 包契约；`docs/builds/README.md` → 构建；本单元的用例测试在 `src/tests/vm/`。
- 改虚拟根构造 / guest-tools / 统一产物 → `docs/provision/README.md`（构造与构建入口）；改 `GuestSpec.seed` / `guest_wait_agent` 契约要同步那里的编排说明。
- 新增端口或替身 → `rules/testing/doubles.md` 的端口矩阵。
- `rules/specs/registry.md` → `max_guests` 等设置字段；`docs/tools/tools-and-roles.md` → 路径模型与系统工具寻址。

## 本目录
| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
