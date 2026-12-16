# provision（依赖补齐）

> 定位：把「不预置、不分发」的依赖按清单下载、解包进产品内，并管一次补齐作业。
> 效力：规范｜核对：2026-11-28｜依据：`src/units/business/provision/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)，测试规范见 [TESTING.md](../../TESTING.md)。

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

- 经 `::api` 用到：`exec_model`、`kernel`、`sandbox`、`vm`
- 谁在用我：`entry`、`maintenance`、`presentation`、`runtime`、`system`、`session_ops`

## 一、安装方式（清单 `kind`）

| `kind` | 做什么 |
| --- | --- |
| `archive`（默认） | 解归档到 `install`。 |
| `appimage` | 自带 `--appimage-extract`，不依赖 FUSE；保持包内原布局（applet 按 `argv[0]` 找 `../shared/bin/<名>`）。 |
| `file` | 单文件直下，按 `probe` 的文件名落盘。 |
| `guest-disk` | 单文件（Debian cloud qcow2）+ `guest.yaml` 基础画像；镜像已在场时**不覆盖**（运行期状态在里面）。 |
| `guest-rootfs` | Debian 虚拟根多步构造，见「二、guest-rootfs」；构造配方按清单 `family` 取。 |
| `guest-runtime` | 虚拟根的运行期编排，见「三、guest-runtime」。 |
| `toolchain` | 基础工具链（Python / Node / C-C++）：装进 `.tools/toolchains/`，登记 `active.json`——布局与 `--ensure` 语义见下。 |

- 解归档的入口程序（清单 `probe` 指到的那个）装完会补**可执行位**：zip 不一定带 unix 权限位，解出来会是不能跑的 0644（例如 `virtiofsd` 的便携包）。

### 基础工具链（`kind: toolchain`）

- 清单的 `toolchain` 段是载荷：`tool`（工具 id，如 `python` / `node` / `cc`）、`version`（安装布局与 `active.json` 的版本）、`target`（可选的宿主目标名）、`bins`（相对 `install` 的目录，进 PATH）。缺段或空字段在安装时如实拒绝，不猜版本或布局。
- **构建期与运行期共用同一份 Zig**：Linux / macOS 源码构建时，`env.js` 在宿主 `cc` 缺失或不能构建时，按同一条 `toolchain.cc.*` 条目把 Zig 装进 `install` 路径并前置到构建 PATH；之后 `--ensure=toolchain` 看到它已在场，只登记 `active.json`，不重复下载。包装把 `ZIG_GLOBAL_CACHE_DIR` / `ZIG_LOCAL_CACHE_DIR` 钉在安装目录内，不写 `~/.cache/zig`。macOS 链接系统框架仍需 Xcode CLT / SDK（Zig 包不含 SDK）。
- 装完（以及 `env.js` 装好构建期 Zig cc 后）由登记者以磁盘在场项为准写 `.tools/toolchains/active.json`：产品 `--provision` 时 Rust 侧按清单全量重写，`env.js` 只合并 `cc` 条目（保留已有 python / node）；格式是 `{target, profile:[工具 id], tools:[{id, version, bin:[…], env:{}}]}`（临时文件 + rename 原子提交）。启动期（`entry::toolchains`）只读这一份把项目内 `bin` 前置到 PATH，不重新扫盘。
- **组别名**：`--ensure=toolchain` 按清单的 `kind` 取**还没按当前清单装好**的条目 id，装好的不重装（260 MB 的包不重解）；一条不缺时直接打印 `toolchain：没有缺项，无需补齐`，不起作业、不联网。`--ensure=<id>`（如 `toolchain.node.windows-x86_64`）仍按 id 点名；裸 `--ensure` 是清单全量（含 QEMU / guest 等大件）；kind 与 id 不能混写（如实拒绝）。

## 二、guest-rootfs：Debian 虚拟根的多步构造

- 一条 `guest-rootfs` 的构造配方由清单的 `family` 显式指定；当前只有 `debian`（Debian 13 cloud 镜像），配方只描述 initrd 这一步（配置路径 / 模块写法 / 构建命令 / 产物）。内核 / agent / 系统清理 / 运行期编排仍是 Debian 专用。别的发行版可以走预构造镜像 + `guest.yaml`（不经过这条构造链）；要由产品构造时再补同形状的配方，不运行时嗅探、不回落 Debian，没声明或不认识的 `family` 如实拒绝。
- 一条 `guest-rootfs` 条目按顺序做这些事，只写项目内：

1. 缓存里解开 cloud 镜像 tar，得到 `disk.raw`（GNU sparse，用系统 `tar`）。
2. `sfdisk` 读 GPT 取 root 分区，`dd` 切出 `rootfs.ext4`。
3. `debugfs rdump` 把 rootfs 解成目录树。**此时先读出一份「打包会丢」的属性清单**（特权位 setuid / setgid / sticky、非 root 属主与属组）——随后要装内核与 agent，目录树不再与源镜像一一对应。
4. 装通用内核。cloud 镜像自带内核的 `CONFIG_NET_9P` 没编（`# CONFIG_NET_9P is not set`），共享回退档 9p 就用不了；所以只在「已装 ABI 真带 `9pnet_virtio` 模块」时沿用，否则装与 rootfs 同 Debian 大版本的**普通**通用内核（排除 `-rt-` / `-cloud-`）。
5. 装 `qemu-guest-agent`：候选按 rootfs 的 Debian 大版本排（`debian_major` 读 `/etc/debian_version`，同代的排前），**每一份都要在基础根里 `unshare -r` + `chroot` 跑一次 `qemu-ga --version` 自证**，起不来的直接换下一份。原因：`deb.debian.org` 的 `pool/main/q/qemu/` 跨 suite 共用一个目录，只看"数字最新"会拿到 sid 的 RC——它按更新的 liburing 符号版本链接（`LIBURING_2.10`），在 stable 镜像里每次启动就被 `ld.so` 判死，guest 的 agent 单元烧光 systemd 的重启预算后永不再起，表现是「等 guest 里的 qemu-guest-agent 超时」。全部候选都自证不过就硬失败，不把跑不起来的 agent 交出去。
6. 清掉 cloud 镜像留下的 `fstab` 与 remount 单元（root 由内核命令行给出），按配方的配置路径与写法补 9p / virtio 模块，在 chroot 里生成 initrd（执行器固定 guest PATH，失败带退出码与输出尾部），并把 `vmlinuz` / `initrd.img` 两个稳定软链换指。
7. 写基础 `guest.yaml` 画像。
8. `unshare -r` + `mke2fs -d` 把目录树打包成 `rootfs.ext4` 磁盘镜像（4 KiB 块）；镜像里的属主才是 root。
9. 在镜像上**回填第 3 步读出的属性**并核对：rdump / mke2fs 拿不到特权位与 uid/gid。
10. 写 `.qga-ready`（agent 已进镜像），删掉目录中间产物，只留镜像 + 内核 + initrd + `guest.yaml`。

- 调用的系统工具：`tar` / `sfdisk` / `dd` / `debugfs` / `ar` / `unshare` / `mke2fs` / `chroot`。
- 重跑时：缓存里的 `disk.raw` / `rootfs.ext4` 与已解出的目录树直接复用；打新镜像前先删掉上一次的 `rootfs.ext4`（否则那份旧镜像会被一起打进新镜像）。

## 三、guest-runtime：虚拟根运行期编排

- 经 `vm::api` 起一次 guest，装运行包并**逐个自证**，只把自证过的能力写进 `guest.yaml` 的 `runtimes`：
  - Windows 虚拟根：首启经 cloud-init 种子装 `qemu-guest-agent`，落 `.qga-ready`。
  - Linux 虚拟根：agent 由 `guest-rootfs` 装进镜像，`.qga-ready` 让编排跳过首启；维护启动先按 QEMU 用户网络配网。
  - 维护启动两端同一条路：整份刷新 apt lists、装 python3 与 C-C++（gcc / g++ / make / libc6-dev），并从固定版本官方二进制装 Node（Windows 另加 cifs-utils，客户端声明写成 cifs；Linux 保持镜像声明的 9p/virtiofs）。
  - 自证命令是 `python -V`、`node --version` 与一次最小 C++ 编译：三者都通了才声明；通过后写 `.runtimes-ready`，失败不写（下次重试）。
  - 当前基础镜像按 2.3 GB 构造（留 1.5 GB 余量）；不是这个基线的虚拟根**不在支持范围**，不自动修补——删除 `data/.vm/guest/<名>` 后重新 `--provision --ensure --yes`。
  - 全量补齐时这一条失败只如实跳过并继续；显式点名才硬失败——它依赖本机能起 guest。

## 四、安装身份与台账

- **装好 ≠ 探针在场**：每条依赖有一个安装身份，算自清单字段、pin 的 sha256 与工具链载荷（再加一个模式版本号，安装布局或判定口径变了就加一）。身份不同的旧产物是「旧安装」，不是「装好了」。
- 台账在 `data/.vm/state/deps.json`：`{依赖 id: {identity, placement}}`——**装的是哪份内容**与**装在哪**分开记，`placement` 是清单的 `install` / `probe`（相对产品根）。每装好一条就以临时文件 + rename 写一次（后面某条失败时，前面装好的不会白装）。
- **位置变了只搬家**：清单把同一条的 `install` / `probe` 改到别处、而身份没变时，把旧落点的产物 rename 到新落点（跨卷才退化成复制 + 删源），不下载也不重解；台账落点跟着更新。这正是安装目录不算进身份的理由——位置不是内容。
- 身份变了（pin 升级、清单改内容或载荷、模式版本加一）就先清掉这条依赖自己产出的那份东西再重装：`guest-disk` / `guest-rootfs` / `archive` / `appimage` / `toolchain` 清整个 `install` 目录，`file` / `guest-runtime` 只清 `probe`；缓存按 pin 现验：旧 pin 下缓存的那份会在下次下载时被替换一次（校验仍不符才如实报错）。
- 状态（`status` / `--provision` / 界面的「缺什么」）与 `--ensure=<kind>` 的缺项判定都走这套：`present` = 探针在**清单写的落点**在场且身份一致；探针在场但身份不符时 `stale` 为真，界面与 CLI 能分清「没装」与「装的是旧版本」。

## 五、缓存与完整性

- 缓存目录 `data/.vm/cache`。缓存里那份（复用的、刚下好的）进解包前按台账核对 sha256：
  - 自托管 release 资产读清单条目（`source: release:<tag>/<资产>` 与 `sha256:`）；
  - 链接类源读 `links.yaml` 的 `<键>.sha256`（pin 与它守护的 URL 在同一份台账里）；
  - 校验值由 `node pins.js update` 从上游校验源生成，`node pins.js check` 只读比对；不手抄。
  - 不 pin 的源如实不校验，靠解包 / 解析成功判。
- 不符时**不删缓存**：报出台账值、实际值与来源——删了会在 pin 过期时变成每次重下的死循环。

## 六、自托管依赖的 Release 版本

- 按依赖族发版：QEMU 用 `qemu/<版本>`，virtiofsd 用 `virtiofsd/<版本>`；不走一个包住所有依赖的 `deps` 大包。
- 清单写 `source: release:<tag>/<资产>`；`links.yaml` 的 `release.base` 只是下载根，不带具体版本。
- 每个 release 带 `SHA256SUMS`；QEMU 的 release 同时带 GPL 对应源码与打包源码，virtiofsd 的 release 带许可证副本。
- 旧 release 在仍被 Solomni 版本引用时**不删、不覆盖**；升级时新增 tag，旧 tag 保留。
- 哈希仍由 `node pins.js update` 生成；`pins.js check` 只读比对当前 pin，不判断是否有新版本。

## 七、补齐后的生效方式

- 主程序**每次判据取用时**自动采用项目内补齐的可执行文件（`api::Provision::tool_location` 的 `provisioned` 那份；显式登记优先，取到的是拼接产品根后的绝对路径）——装完即生效，不需要重启进程。
- 共享后端全部在装配期持有，哪一档在起 guest 那一刻按候选挑（见 [docs/vm/README.md](../vm/README.md) 的「多平台组合」）。
- 补齐面与会话面是**两份 vm 入站面**：补齐面只持内部 `none`（运行期编排只经 QGA，不挂载），会话面只持用户档；`none` 不进用户候选链——否则 `clients` 为空的 guest 会被静默当成无共享启动。

## 八、作业与进度

- 作业状态带单调 `seq`；`GET /api/setup/status?since=N&wait=1` 是长轮询（最多 20s），拿到新行即回，前端按 `seq` 增量取。
- **进度只有这一条通道**：`seq` + `lines`（留最近 200 行）——不另存「当前步骤」摘要，界面要看当前步骤就取最后一行。
- **要装什么由后端定**：`status` 的 `pending` 列出还没在场的条目 id；`ensure` 不点名时只补这些（执行核心不跳过在位项，不滤就会把已装的重下一遍、重解一遍），都装好了直接回 `{ok,deps:[]}` 且不起作业。**`--ensure=<kind>` 是组别名**（CLI 与 Web 的「补齐虚拟机依赖」同语义）：只补该 kind 的缺项，全齐时打印 `<kind>：没有缺项，无需补齐` 并退出 0。显式点名 = 逐条失败硬报（不是全量补齐那种「跳过继续」）。
- 呈现层：**Web 的「补齐虚拟机依赖」弹层**——配置面板与创建向导在虚拟机档不可用、或选中的虚拟根未装齐时给这个动作：先看清单与体积、再确认下载、然后按 `seq` 长轮询进度、最后如实说清生效范围。
- 无界面时的等价路径：CLI `--provision`（启动相命令，`--ensure[=id,…] --yes` 才真下载；命令面见 `systools/commands.yaml`，执行在 `src/presentation/cli/boot.rs`）。路由表见 [docs/presentation/contracts.md](../presentation/contracts.md)。

## 改动本单元时必须同步

- 改清单字段或新增依赖 → `dependencies.yaml` 与 `dependencies/THIRD-PARTY-NOTICES.md`（自托管包的许可证与对应源码）；需要新下载源时改 `links.yaml`。
- **自托管 release 资产按依赖族发版**（`source: release:<tag>/<资产>`），连 `sha256:` 一起登记（值由 `node pins.js update` 从该 release 的 `SHA256SUMS` 或 GitHub API digest 生成）；链接类源的校验值写进 `links.yaml` 的 `<键>.sha256`。升级资产时 URL 与校验值必须同一个 diff 改掉（`dependencies.yaml`）；哈希不手抄，跑 `node pins.js update` 后用 `node pins.js check` 复核。
- 改入站契约或路由 → `docs/presentation/contracts.md` 的 ROUTES 表与 `src/tests/routes.rs`（契约测试机器比对）。
- 改下载 / 解包机制 → kernel 的 `io::net` / `unpack` 单元地图。
- 改 guest 运行期编排 → [docs/vm/README.md](../vm/README.md) 与 vm 的 `GuestSpec.seed` / `guest_wait_agent` 契约。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |