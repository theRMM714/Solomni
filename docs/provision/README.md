# provision（依赖补齐）

> 定位：把「不预置、不分发」的依赖按清单下载、解包进产品内，并管一次补齐作业。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/provision/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：内嵌 `dependencies.yaml`（依赖清单）与 `links.yaml`（下载源台账）、本机状态（缺什么、装到哪、从哪来）、下载缓存（`data/.vm/cache`）、解包落盘（`kernel::detail::unpack`）、一次后台补齐作业（进度 / 取消），**本机有哪些长驻子进程在跑**（读 `kernel::detail::procs` 的账：用途、归属、起止），以及**宿主工具位置的取法**（`tool_location`：qemu / virtiofsd / smbd 的登记值优先、项目内补齐的那份兜底）。
- 不管：虚拟机能力的语义与就绪判定（在 `vm`）。
- 不管：构建期工具链的引导（本机档由 `env.js` 在宿主 `cc` 不可用时按同一清单装项目内 Zig；虚拟机档由 guest 的运行能力提供——都不是本单元）。
- 不管：界面怎么展示（在 `presentation`）。

## 入站契约与状态归属

- 入站契约：`src/units/business/provision/api.rs` 的 `Provision`（`status` / `guest_bases` / `processes` / `job` / `start` / `cancel` / `reset_guest` / `ensure` / `ensure_spec` / `tool_location`），以及同文件的自由函数 `vm_tools`（按平台挑共享档 helper，给出一份 `VmTools`）与 `vm_tools_report`（界面与 `--doctor` 同读的现状报表）。
- DTO：`DepStatus` / `GuestBase` / `ProcInfo` / `HostTool`（`JobState` 是 `exec_model` 的共享形状）（要取哪件宿主工具：`Qemu` / `Virtiofsd` / `Smbd`，是工具 id 与台账前缀的唯一映射）；`NoProvision` 是未接入的默认实现（如实失败，不假装可用）。
- **宿主工具位置**：`tool_location(tool, registered)` 是位置解析的唯一实现，产出 `vm::api::ToolPath`（`registered` = 设置里登记的值，trim 后非空才算数；`provisioned` = 按台账前缀 `vm.qemu.` / `vm.virtiofsd.` / `vm.smbd.` 找在场的那一条、回拼接产品根后的绝对路径）。选哪份、算不算可用由 `vm` 的判定做，本单元只给位置事实；平台差异（Windows 用 smbd、其余用 virtiofsd）只在 `vm_tools` 一处。
- **虚拟根清单**：`guest_bases` 把清单里带 `guest:` 的条目按虚拟根名归并（`ready` = 这一根的各条都按当前清单装好），一个虚拟根可由多条条目共同装；runtime 的创建向导与会话配置按它渲染下拉。
- **虚拟根名**是 guest 的身份，按「发行版-大版本」取（`debian-13`），不按宿主平台取：两个宿主装的是同一个 Debian 13，目录同叫 `data/.vm/guest/debian-13`，布局差异由 `guest.yaml` 与镜像类型表达。
- 状态归属：清单与台账的唯一真相在仓库根 `dependencies.yaml` / `links.yaml`，产品里**编译期内嵌**；作业状态是**进程内**的（不落盘，进程重启即清空）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`download`、`exec_model`、`kernel`、`sandbox`、`vm`
- 谁在用我：`entry`、`maintenance`、`presentation`、`runtime`、`system`、`session_ops`

## 一、安装方式（清单 `kind`）

| `kind` | 做什么 |
| --- | --- |
| `archive`（默认） | 解归档到 `install`。 |
| `appimage` | 自带 `--appimage-extract`，不依赖 FUSE；保持包内原布局（applet 按 `argv[0]` 找 `../shared/bin/<名>`）。 |
| `file` | 单文件直下，按 `probe` 的文件名落盘。 |
| `guest-rootfs` | 只给构建入口用的 Linux 构造配方（当前清单不用）；由 `solomni --build-guest-image` 调用，见「二」。 |
| `toolchain` | 基础工具链（Python / Node / C-C++）：装进 `.tools/toolchains/`，登记 `active.json`——布局与 `--ensure` 语义见下。 |

- 解归档的入口程序（清单 `probe` 指到的那个）装完会补**可执行位**：zip 不一定带 unix 权限位，解出来会是不能跑的 0644（例如 `virtiofsd` 的便携包）。

### 基础工具链（`kind: toolchain`）

- 清单的 `toolchain` 段是载荷：`tool`（工具 id，如 `python` / `node` / `cc`）、`version`（安装布局与 `active.json` 的版本）、`target`（可选的宿主目标名）、`bins`（相对 `install` 的目录，进 PATH）、`typescript`（可选：Node 工具链用自带 npm 装的 TypeScript 固定版本，装完 `tsc --version` 自证）。缺段或空字段在安装时如实拒绝，不猜版本或布局。
- **构建期与运行期共用同一份 Zig**：Linux / macOS 源码构建时，`env.js` 在宿主 `cc` 缺失或不能构建时，按同一条 `toolchain.cc.*` 条目把 Zig 装进 `install` 路径并前置到构建 PATH；之后 `--ensure=toolchain` 看到它已在场，只登记 `active.json`，不重复下载。包装把 `ZIG_GLOBAL_CACHE_DIR` / `ZIG_LOCAL_CACHE_DIR` 钉在安装目录内，不写 `~/.cache/zig`。macOS 链接系统框架仍需 Xcode CLT / SDK（Zig 包不含 SDK）。
- 装完（以及 `env.js` 装好构建期 Zig cc 后）由登记者以磁盘在场项为准写 `.tools/toolchains/active.json`：产品 `--provision` 时 Rust 侧按清单全量重写，`env.js` 只合并 `cc` 条目（保留已有 python / node）；格式是 `{target, profile:[工具 id], tools:[{id, version, bin:[…], env:{}}]}`（临时文件 + rename 原子提交）。启动期（`entry::toolchains`）只读这一份把项目内 `bin` 前置到 PATH，不重新扫盘。
- **组别名**：`--ensure=toolchain` 按清单的 `kind` 取**还没按当前清单装好**的条目 id，装好的不重装（260 MB 的包不重解）；一条不缺时直接打印 `toolchain：没有缺项，无需补齐`，不起作业、不联网。`--ensure=<id>`（如 `toolchain.node.windows-x86_64`）仍按 id 点名；裸 `--ensure` 是清单全量（含 QEMU / guest 等大件）；kind 与 id 不能混写（如实拒绝）。

## 二、统一 guest 虚拟根：固定快照 → 两平台同一份

- 清单里带 `guest:` 的条目现在只有一条 `vm.guest.debian-13`：`os: any`、`kind: archive`、`source: release:guest/debian-13-<快照>/debian-13-amd64-<快照>.tar.xz`，sha256 按 64 位 pin 住。归档解到 `data/.vm/guest/debian-13`，里面是 `rootfs.ext4` + 通用内核 `vmlinuz` + `initrd.img` + `guest.yaml`；Linux 与 Windows 消费同一个 sha256。
- 构建入口是隐藏模式 `solomni --build-guest-image`（`.github/workflows/guest-image.yml` 手动 workflow 调用）：输入是 `links.yaml` 的固定日期快照 `guest.debian.snapshot` 与其 `guest.debian.snapshot.sha256`（不是滚动 `latest`；`node pins.js check` 用同目录 `SHA512SUMS` 校 sha512，再对流过的同一份字节算 sha256）。构建前清掉旧虚拟根与旧 `disk.raw` / `rootfs.ext4`，不拿上次的中间物冒充这次快照。CI 在 Linux runner 上构建、打包并发布 `guest/debian-13-<快照>` 的 release；Windows 本地不造 ext4，也不需要 `unshare` / `mke2fs`。
- 构造顺序（`install_guest_rootfs`，配方按 `family: debian` 取；initrd 的差异只在 `initrd.rs` 的配方）：

1. 缓存里解开固定快照 tar，得到 `disk.raw`（GNU sparse，用系统 `tar`）。
2. `sfdisk` 读 GPT 取 root 分区，`dd` 切出 `rootfs.ext4`。
3. `debugfs rdump` 把 rootfs 解成目录树。**此时先读出一份「打包会丢」的属性清单**（特权位 setuid / setgid / sticky、非 root 属主与属组）。
4. 装通用内核。cloud 内核的 `CONFIG_NET_9P` 没编，9p 回退档用不了；只在「已装 ABI 真带 `9pnet_virtio` 模块」时沿用，否则装与 rootfs 同 Debian 大版本的**普通**通用内核（排除 `-rt-` / `-cloud-`）。
5. 装 `qemu-guest-agent`：候选按 Debian 大版本排（同代优先），每份都要在基础根里 `unshare -r` + `chroot` 跑 `qemu-ga --version` 自证；自证不过就换下一份，全不过硬失败。
6. 清掉 cloud 镜像留下的 `fstab` 与 remount 单元；补 9p / virtio 模块，在 chroot 里生成 initrd，并换 `vmlinuz` / `initrd.img` 两个稳定软链。
7. **基础层不烘默认运行能力**：只 chroot apt 装基础共享客户端 `cifs-utils`；Python / C-C++ / Node / TypeScript 与 `solomni-mini`、guest helper 都不写进 rootfs。工具链改由独立的 guest-tools 构建装进单独 qcow2 层，`solomni-mini` 与 helper 随产品独立发布（见下）。
8. 写 systemd-networkd DHCP 配置（`10-solomni.network`）并启用 `systemd-networkd` / `systemd-resolved`；`resolv.conf` 指向 slirp 的 `10.0.2.3`。这是 cloud-init 被关掉后两平台共用的配网。
9. `cloud-init clean --logs --machine-id` 清掉实例状态与 machine-id，并写 `/etc/cloud/cloud-init.disabled`（官方关闭方式）；首启不再联网、不再走 cloud-init 时序。
10. 写 `guest.yaml`：`clients: [9p, virtiofs, cifs]`、`agent: qga`；`runtimes` 留空——基础镜像不再静态宣称工具链，宿主只并入已安装且 target / protocol 兼容的 guest-tools manifest 的 runtimes。
11. `unshare -r` + `mke2fs -d` 把目录树打成 `rootfs.ext4`（4 KiB 块）；在镜像上**回填第 3 步的属性**并核对。
12. 删掉目录中间产物，只留 `rootfs.ext4`、`vmlinuz`、`initrd.img`、`guest.yaml`。

- **guest-tools 独立工具层**：Linux 构建机跑隐藏模式 `solomni --build-guest-tools`，从已装的基础 `rootfs.ext4` 解出目录树（不改基础盘），复跑 chroot 工具链配方（apt 包、Node / TypeScript、自证），只写 guest 内 /opt/solomni/guest-tools.json；不再装 `solomni-mini` 或 guest helper。经 `mke2fs -d` 成整盘，再用 `qemu-img convert -O qcow2 -b ../../rootfs.ext4 -F raw` 生成 backing 层；落点 `data/.vm/guest/debian-13/tools/<version>/`（`guest-tools.qcow2`、`guest-tools.json`、`SHA256SUMS`）。版本号 `tools-<hash>` 只由基础 rootfs sha256、schema/protocol 与工具链配方指纹派生，不含宿主产品版本；成功后只写 tools/current.json 指针，旧版本保留，失败不切指针。`.github/workflows/guest-tools.yml` 按 `dependencies.yaml` 的 base pin 安装基础层，负责发布单一滚动的 `guest-tools/linux-x86_64` release（每次发布覆盖同名资产，版本身份在 guest-tools.json 与 channel generation 里） 并把候选写入固定地址 `guest-tools-channel` release 的 `stable.json` 的 `targets` 段（generation 递增，其它段保留）。
- guest-tools manifest（schema 1）的 `runtimes` / `path` / `target` / `base_abi` / `protocol` / `min_host` 是能力与入口的事实（不再有 `commands` 字段）；guest helper 从 guest 内 /opt/solomni/guest-tools.json 的 `path` 取 PATH。宿主在起 guest 时用自带的 `HELPER_SCRIPT` 以 QGA 写入 `/usr/local/sbin/solomni-guest-fence`，并把独立 `solomni-mini` 写入 `/opt/solomni/bin/solomni`（链接 `solomni-mini`）——缺任一必要输入即 fail-closed，不再从 guest-tools 层取 helper 或 mini。
- 起 guest 时：`debian-13` 目录有兼容 `current` manifest 与工具盘 → 把 `image.disk` 换成 `guest-tools.qcow2`，再在它之上建每租约可写层；没有时仍只叠基础盘（没有运行工具层）。更新只切 `current`，不打断活跃租约。
- **solomni-mini 独立发布**：随产品版本，`.github/workflows/solomni-mini.yml` 构建 Linux `solomni-mini` 与同协议版本的 guest helper，发到单一滚动 release `solomni-mini/linux-x86_64`（固定文件名归档 + `SHA256SUMS`，每次覆盖；版本写在归档元数据/备注中）。发布同时把归档 sha256/size 与可执行文件 sha256 写入统一 ``guest-tools-channel` release 的 `stable.json`` 的 `solomni_mini` 段；Web 的 设置 → 安装与更新 可确认后下载校验并替换本地 `data/.vm/guest-cli/solomni`。启动 VM 时通过 `vm::api::guest_cli_path` 找它（或开发用 `SOLOMNI_GUEST_CLI` / 交叉构建产物），随 `GuestSpec.guest_cli` 交给 QGA 注入；它不烘进基础或 guest-tools 层。

- 构建机（只在 CI 的 Linux 侧）调用 `tar` / `sfdisk` / `dd` / `debugfs` / `ar` / `unshare` / `mke2fs` / `chroot`；guest-tools 构建另要 `qemu-img convert` 的 backing 选项。产品用户只下载并解包归档，不需要这些工具，也不需要本机有 KVM / WHPX 才能补齐虚拟根。
- 产物格式：基础镜像是 tar.xz（`archive` 解包走纯 Rust），guest-tools 是独立 qcow2 + manifest + SHA256SUMS；体积随基础快照与工具层版本变化，不在这里固定复制。
- 清单里的基线：`vm.guest.debian-13` 是基础归档，`vm.guest-tools.debian-13` 是 pin 住的 guest-tools tar.xz（含 current.json 与版本目录）；两者同 guest，`--provision --ensure` 会把缺的两条都补齐。固定发行标签与 sha256 在 dependencies.yaml；频道只用于发现更新。

## 三、统一产物的消费与画像

- 两平台消费同一条 `vm.guest.debian-13` 依赖；Windows 侧与 Linux 一样走 `-kernel` / `-initrd` / `-append console=ttyS0 root=/dev/vda rw` 直启（`-drive if=virtio` 仍是每租约可写层叠在 `rootfs.ext4` 上的根）。
- 不再有 `guest-runtime` 的「起 guest、apt 装包、写 `.runtimes-ready`」链：基础层只声明共享客户端；运行能力来自已安装且兼容的 guest-tools manifest（`classify_base` 读 tools/current.json），不把 `guest.yaml` 的静态 runtimes 当作唯一来源。
- 补齐不再需要 vm 入站面（也不再要求起 guest）；虚拟机档的可就绪性仍由 `vm` 的 tier 判据读 `guest.yaml` 与共享客户端决定。
- 工具层按版本目录并存、tools/current.json 指针切换；版本目录与 `guest-tools.json` 的 key 必须一致，当前旧版本不删除。具体体积与占用由构建产物报告，不在文档固定。

## 四、安装身份与台账

- **装好 ≠ 探针在场**：每条依赖有一个安装身份，算自清单字段、pin 的 sha256 与工具链载荷（再加一个模式版本号，安装布局或判定口径变了就加一）。身份不同的旧产物是「旧安装」，不是「装好了」。
- 台账在 `data/.vm/state/deps.json`：`{依赖 id: {identity, placement}}`——**装的是哪份内容**与**装在哪**分开记，`placement` 是清单的 `install` / `probe`（相对产品根）。每装好一条就以临时文件 + rename 写一次（后面某条失败时，前面装好的不会白装）。
- **位置变了只搬家**：清单把同一条的 `install` / `probe` 改到别处、而身份没变时，把旧落点的产物 rename 到新落点（跨卷才退化成复制 + 删源），不下载也不重解；台账落点跟着更新。这正是安装目录不算进身份的理由——位置不是内容。
- 身份变了（pin 升级、清单改内容或载荷、模式版本加一）就先清掉这条依赖自己产出的那份东西再重装：`archive` / `appimage` / `toolchain`（以及构建用 `guest-rootfs`）清整个 `install` 目录，`file` 只清 `probe`；缓存按 pin 现验：旧 pin 下缓存的那份会在下次下载时被替换一次（校验仍不符才如实报错）。
- 状态（`status` / `--provision` / 界面的「缺什么」）与 `--ensure=<kind>` 的缺项判定都走这套：`present` = 探针在**清单写的落点**在场且身份一致；探针在场但身份不符时 `stale` 为真，界面与 CLI 能分清「没装」与「装的是旧版本」。

## 五、缓存与完整性

- 缓存目录 `data/.vm/cache`。缓存里那份（复用的、刚下好的）进解包前按台账核对 sha256：
  - 自托管 release 资产读清单条目（`source: release:<tag>/<资产>` 与 `sha256:`）；
  - 链接类源读 `links.yaml` 的 `<键>.sha256`（pin 与它守护的 URL 在同一份台账里）；
  - 校验值由 `node pins.js update` 从上游校验源生成，`node pins.js check` 只读比对；不手抄。
  - 不 pin 的源如实不校验，靠解包 / 解析成功判。
- 不符时**不删缓存**：报出台账值、实际值与来源——删了会在 pin 过期时变成每次重下的死循环。

## 六、自托管依赖的 Release 版本

- 按依赖族发版：QEMU 用 `qemu/<版本>`，virtiofsd 用 `virtiofsd/<版本>`，guest 虚拟根用 `guest/debian-13-<快照>`，guest-tools 用单一滚动 `guest-tools/<target>`，solomni-mini 用单一滚动 `solomni-mini/<target>`；三者各自独立 workflow，更新节奏互不绑定，guest-tools 与 solomni-mini 不为每次构建新增 release tag。三个发布 workflow 都更新同一个固定 release ``guest-tools-channel` release 的 `stable.json`` 的对应段（基础虚拟根 / guest-tools / solomni-mini），并递增 generation。
- 清单写 `source: release:<tag>/<资产>`；`links.yaml` 的 `release.base` 只是下载根，不带具体版本。
- 每个 release 带 `SHA256SUMS`；QEMU 的 release 同时带 GPL 对应源码与打包源码，virtiofsd 的 release 带许可证副本，guest 虚拟根带 Debian 快照来源 / 许可说明（见 `dependencies/THIRD-PARTY-NOTICES.md`）。
- QEMU / virtiofsd 的旧 release 不删、不覆盖：升级时新增版本标签，旧版本保留；guest 虚拟根的 `guest/debian-13-<快照>` 每次源码快照新标签；guest-tools 与 solomni-mini 每类只留一个滚动 release tag，新版本覆盖资产并刷新统一 guest-tools channel 的对应段与 generation。
- 哈希仍由 `node pins.js update` 生成；`pins.js check` 只读比对当前 pin，不判断是否有新版本。

## 七、补齐后的生效方式

- 主程序**每次判据取用时**自动采用项目内补齐的可执行文件（`api::Provision::tool_location` 的 `provisioned` 那份；显式登记优先，取到的是拼接产品根后的绝对路径）——装完即生效，不需要重启进程。
- 共享后端全部在装配期持有，哪一档在起 guest 那一刻按候选挑（见 [docs/vm/README.md](../vm/README.md) 的「多平台组合」）。
- 补齐面不持 vm 入站面：虚拟根只是归档下载与解包，不再起 guest。

## 八、作业与进度

- 作业状态带单调 `seq`；`GET /api/setup/status?since=N&wait=1` 是长轮询（最多 20s），拿到新行即回，前端按 `seq` 增量取。
- **进度只有这一条通道**：`seq` + `lines`（留最近 200 行）——不另存「当前步骤」摘要，界面要看当前步骤就取最后一行。
- **要装什么由后端定**：`status` 的 `pending` 列出还没在场的条目 id；`ensure` 不点名时只补这些（执行核心不跳过在位项，不滤就会把已装的重下一遍、重解一遍），都装好了直接回 `{ok,deps:[]}` 且不起作业。**`--ensure=<kind>` 是组别名**（CLI 与 Web 的「补齐虚拟机依赖」同语义）：只补该 kind 的缺项，全齐时打印 `<kind>：没有缺项，无需补齐` 并退出 0。显式点名 = 逐条失败硬报（不是全量补齐那种「跳过继续」）。
- 呈现层：**Web 的「补齐虚拟机依赖」弹层**——配置面板与创建向导在虚拟机档不可用、或选中的虚拟根未装齐时给这个动作：先看清单与体积、再确认下载、然后按 `seq` 长轮询进度、最后如实说清生效范围。
- 无界面时的等价路径：CLI `--provision`（启动相命令，`--ensure[=id,…] --yes` 才真下载；命令面见 `各单元的 commands.yaml`，执行在 `src/presentation/cli/boot.rs`）。路由表见 [docs/presentation/contracts.md](../presentation/contracts.md)。

## 改动本单元时必须同步

- 改清单字段或新增依赖 → `dependencies.yaml` 与 `dependencies/THIRD-PARTY-NOTICES.md`（自托管包的许可证与对应源码）；需要新下载源时改 `links.yaml`。
- **自托管 release 资产按依赖族发版**（`source: release:<tag>/<资产>`），连 `sha256:` 一起登记（值由 `node pins.js update` 从该 release 的 `SHA256SUMS` 或 GitHub API digest 生成）；链接类源的校验值写进 `links.yaml` 的 `<键>.sha256`。升级资产时 URL 与校验值必须同一个 diff 改掉（`dependencies.yaml`）；哈希不手抄，跑 `node pins.js update` 后用 `node pins.js check` 复核。
- 改入站契约或路由 → `docs/presentation/contracts.md` 的 ROUTES 表与 `src/tests/routes.rs`（契约测试机器比对）。
- 改下载机制 → [download 单元](../download/README.md) 与 [`crates/download`](../../crates/download/README.md)；解包 → kernel 的 `unpack` 单元地图。
- 改基础 guest 构造 / 共享客户端 / 画像 → [docs/vm/README.md](../vm/README.md) 与 `src/units/business/provision/detail/guest_image.rs`；改 guest-tools 工具链配方、manifest 或切换 → 同时改 [docs/vm/README.md](../vm/README.md) 与 `src/units/business/provision/detail/guest_tools.rs`；改 Windows 直启看 `src/units/business/vm/detail/qemu.rs` 的 `engine_args`。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
