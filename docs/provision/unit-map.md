# 单元地图 · provision

> 定位：provision（依赖补齐）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/provision/api.rs`

> 本文是 **provision** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

> 依赖补齐单元：清单 / 台账解析、本机状态、下载缓存、解包落盘、后台作业，以及统一 guest 虚拟根的固定快照构建（`--build-guest-image`）。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/provision.rs` | 单元入口：分区声明（`api` / `detail` / `domain` / `ports` / `service`）与两处 `#[cfg(test)]` 重导出；装配工厂在组合根（`src/entry/assembly.rs` 的 `provision`） |
| `src/units/business/provision/api.rs` | 入站契约：`Provision` trait（状态 / 虚拟根清单 / 进程账 / 作业 / 起停 / 还原 / 补齐 / `tool_location` 宿主工具取法）+ `DepStatus`（含 `stale`：探针在场但装的不是当前清单那版）/ `GuestBase` / `ProcInfo` / `HostTool` DTO（`JobState` 在 `exec_model`）+ `NoProvision` + 自由函数 `vm_tools` / `vm_tools_report` / `fixer`（把 `Provision` 包成 `exec_model::api::Fixer`，交给策略自己登记） |
| `src/units/business/provision/fixer.rs` | `ProvisionFixer`：`Fixer` 的实现——`plan` 把 `status` 里缺的条目翻成 `FixStep`（不点名 = 列现在缺的，点名 = 逐条硬报），`start` 直通 `Provision::start`；进度仍由呈现层读 `setup.status` |
| `src/units/business/provision/domain.rs` | 清单语义：`dependencies.yaml` / `links.yaml` 解析、按本机筛选、安装身份（只算内容，不算落点）、落点 `Placement` 与台账条目 `Entry`、pin 与 guest 画像 `GuestProfile` |
| `src/units/business/provision/ports.rs` | 出站端口：`Fetcher`（取数）/ `HostFs`（宿主落点）/ `Ledger`（台账与在场判定、位置变了只搬家 `relocate`）/ `Installers`（按 kind 落盘）/ `GuestImage`（rootfs 镜像构造）/ `Procs`（进程台账） |
| `src/units/business/provision/service.rs` | 编排：状态与台账快照、依赖选择（`split_ensure_spec` / `pending_of_kinds`）、每条的装 / 验 / 记、作业与取消、身份没变只改落点时先搬家再记账；只经端口触达 IO |
| `src/units/business/provision/detail.rs` | 适配器入口：登记六个实现模块 |
| `src/units/business/provision/detail/fetch.rs` | `HttpFetch`：ureq 取文本、流式 sha256；下载委派 download 单元（选源与续传不在本文件） |
| `src/units/business/provision/detail/host.rs` | `RealHost`：存在性、建目录、原子写、删除、执行位；以及 `symlink` / `run_tool` / `write_exe` 等宿主原语（平台文件原语经 `kernel::api` 的 `fs_meta`） |
| `src/units/business/provision/detail/ledger.rs` | `FileLedger`：`data/.vm/state/deps.json` 读写（`{identity, placement}`）、探针在场判定、装好登记与清旧、旧落点产物 rename 到新落点（跨卷退化复制 + 删源）、`active.json` 的工具链登记 |
| `src/units/business/provision/detail/install.rs` | `HostInstallers`：归档解包、单文件复制、AppImage 自解包、Zig 包装脚本、Node 自带 npm 安装 TypeScript 并自证 |
| `src/units/business/provision/detail/guest_image.rs` | `Ext4Images` 适配器与 `build_guest_image_artifact`：`install_guest_rootfs` 的多步构造（镜像 tar → rootfs 目录 → 内核 → initrd → agent → 运行包 → ext4）、基线打包、`guest.yaml` 画像 |
| `src/units/business/provision/detail/guest_tools.rs` | 独立 guest-tools 构建：从基础 rootfs 解树、装并自证 Python/Node/C-C++ 工具链、写 manifest、mke2fs + qemu-img backing 产出 `tools/<version>/guest-tools.qcow2`，随后切 `current.json`；不改基础 rootfs |
| `src/units/business/provision/guest_tools.rs` | 频道候选的已确认安装：先验 manifest 与 qcow2 的 sha256/size/字段，再写 `tools/<version>/` + SHA256SUMS，最后原子切 `current.json`；同时提供 service 用的无 HostProbe manifest 读取；不改活跃租约 |
| `src/units/business/provision/detail/guest_image/runtime.rs` | 构建期烘默认运行能力：chroot apt 装 Python / C-C++ / bash / 常用开发工具、Node 固定版与 TypeScript、gcc/g++ 包装与自证；systemd-networkd 配网、禁用 cloud-init 与 machine-id 清理 |
| `src/units/business/provision/detail/guest_image/deb.rs` | deb 与内核 / agent 的选型、解包与落位：分区定位、版本比较、`ar` 解包、ABI 判定、`vmlinuz` / `initrd.img` 软链 |
| `src/units/business/provision/detail/guest_image/initrd.rs` | initrd 配方与生成：`GuestFamily` 表、initramfs-tools 配置与脚本、模块去重合并、`unshare` + `chroot` 执行、失败输出尾 |
| `src/units/business/provision/detail/guest_image/image.rs` | ext4 属性与调试工具：`GuestAttr` 回填、`debugfs` 命令拼装、目录占用统计、保留清单之外的清理 |
| `src/units/business/provision/detail/procs.rs` | `BookProcs`：进程台账条目映射与 `guest` 是否在跑 |
