# 单元地图 · sandbox

> 定位：sandbox（执行环境策略）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/sandbox/api.rs`

> 本文是 **sandbox** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/sandbox.rs` | 单元根：只写目的 / 管 / 不管 / 联动与 `api` / `domain` / `service` 的 mod 声明 |
| `src/units/business/sandbox/api.rs` | 入站面：重导出声明与事实、就绪判定（`Requirement` / `Readiness` / `Machine`）、执行端口（`ExecKind` / `ExecRequest` / `ExecOutcome` / `Sandbox` / `refused`）、客机词汇（`GuestArch` / `GuestOs`）、镜像契约与派生（`GuestImage` / `GuestClients` / `GuestAgent` / `classify_base` / `guest_platform` / `write_image` / `guest_image_of` / `guest_platform_of` / `guest_os_of` / `guest_runtimes_of` / `path_codec_of`）、策略契约 `SandboxPolicy` 与注册表 `SandboxPolicies`（其它单元与呈现层只准用这里） |
| `src/units/business/sandbox/domain.rs` | 纯定义的入口：声明 `access` / `capability` / `decl` / `env` / `exec` / `facts` / `fence` / `guest` / `guest_tools` / `host_exec` / `image` / `policy` / `readiness` 十三个概念子模块 |
| `src/units/business/sandbox/domain/decl.rs` | `SandboxDecl`（策略 id 必填 + 定版 + 不透明参数 + `acknowledge`）与声明到选型的换算 `target(&facts)`；策略 id 常量 `HOST_POLICY` / `NONE_POLICY` / `VM_POLICY`，`host()` / `of()` 是测试与系统任务的显式构造 |
| `src/units/business/sandbox/domain/facts.rs` | `SandboxFacts`（策略 id / 哪一侧 / 客机名与系统架构，`host` / `none` / `guest` 三态）与策略自我介绍 `PolicyDecl`（id / 名字 / 短提示 / 长说明 / 能力清单 / 参数声明） |
| `src/units/business/sandbox/domain/policy.rs` | 策略契约 `SandboxPolicy`：`decl` / `check` / `facts` / `open`（开一席的执行句柄）四个必答，加 `access`（把声明、事实与权限档编译成 `AccessPlan`）及 `machine` / `readiness` / `provided` / `refusal` / `machine_refusal` 五个带默认的判据（措辞与缺什么留在实现里），`OpenRequest` 带会话、租约、声明、事实与运行期路径；组合根把实现登记进注册表 |
| `src/units/business/sandbox/domain/readiness.rs` | 就绪判定词汇：`Requirement`（一项前置：id / 成不成立 / 这次的细节 / 怎么补）、`Readiness`（一次判定的清单，`ready` / `unmet` / `missing`）、`Machine`（与某条会话无关的机器能力，`absent` 给未登记的策略一条如实的不满足项） |
| `src/units/business/sandbox/domain/exec.rs` | 执行端口：`ExecKind`（`Shell` / `FileTools` / `Module`）、`ExecRequest`（cwd、围栏、超时、可问的前端、取消旗、回执预算）、`ExecOutcome`（回执 + 围栏准备耗时）、`trait Sandbox`（`precheck` 自检 + `run` 真跑）与 `trait Executor`（宿主模块工具 / 一次性 shell 的执行与围栏释放）；`Refusing` / `refused(why)` 是「执行面开不出来就拒绝一切」的兜底句柄 |
| `src/units/business/sandbox/domain/image.rs` | 镜像契约与派生：`GuestImage`（磁盘 + 可选内核/initrd + agent + 共享客户端 + 自带运行能力）、`GuestClients`（`debian()` / `names()`）、`classify_base`（按磁盘与可选 `guest.yaml` 判一份虚拟根可不可用）、画像读写 `write_image`、平台名 `guest_platform`，以及按选型取镜像的派生 `guest_image_of` / `guest_platform_of` / `guest_os_of` / `guest_runtimes_of` / `path_codec_of`；`vm` 起客机前读它，`provision` 装完写它，`packages` 按它选运行包 |
| `src/units/business/sandbox/domain/guest.rs` | 客机词汇 `GuestArch`（`Amd64` / `Arm64`）与 `GuestOs`（`Linux` / `Macos` / `Windows`，带路径方言与 `parse`）；本体从 `vm` 搬来，两侧共用这一份 |
| `src/units/business/sandbox/domain/env.rs` | 一席的执行环境：`member_env`（围栏计划 + 模块变量 + PATH 入口 + 工具链根，宿主档才带基础根；`net` 取会话 `AccessPlan.net`）；包事实以「包根 + PATH 入口」两个值进来 |
| `src/units/business/sandbox/domain/fence.rs` | 围栏描述符的派生策略与裁决卡材料（`plan_for_call` / `plan_for_session` / `plan_standalone`、`fence_ask` 与选项 id；描述符与落点判据在 `crates/kernel/src/kernel/contracts/fence.rs`） |
| `src/units/business/sandbox/domain/host_exec.rs` | 本机执行策略与执行句柄：`host_policy` / `none_policy` 交出 `HostPolicy`（`decl` 无参数、`check` 禁 `params` / `pins`、`facts` 恒本机、`open` 给 `HostSandbox`），`host_capabilities()` 是本机围栏策略声明的能力清单，`host_sandbox` 直接给句柄；`HostSandbox` 按 `ExecKind` 分派 `Executor::run_shell` / `run_module` |
| `src/units/business/sandbox/domain/guest_tools.rs` | 独立 guest-tools 层的契约：`GuestToolsManifest`（schema / version / generation / target / base_abi / protocol / min_host / runtimes / path）、`installed_guest_tools` / `installed_guest_tools_disk`（只读 current.json + manifest，版本号安全校验）、版本目录与兼容判定；固定频道 `GuestToolsChannel`（`targets` / `guests` / `solomni_mini`）与 `ChannelArtifact`（version/url/sha256/size，可选 `binary_sha256`）；`classify_base` 并入其 runtimes，起 guest 时据此叠工具盘 |
| `src/units/business/sandbox/service.rs` | 注册表 `SandboxPolicies`：按 id 取策略、`check` / `facts` / `access` / `open` 统一出口，以及 `machine` / `readiness` / `provided` / `refusal` / `machine_refusal` / `fenced` 的统一入口（调用方不按策略 id 分支）、未登记如实报错；`exec` 与 `fence` 两个子模块的入口 |
| `src/units/business/sandbox/service/exec.rs` | 执行服务 `ExecutorService`：持有 `ProcessRunner` / `FenceHost` / `FenceGate` 与模块租约，实现 `Executor`（模块工具、一次性 shell、围栏释放） |
| `src/units/business/sandbox/service/fence.rs` | 围栏裁决 `ToolFenceGate`：必要落点授不上时问用户、按裁决无围栏跑一次或拒绝；回执文案与停会话在这里 |
| `src/units/business/sandbox/domain/access.rs` | 会话级权限语义：`Isolation`（无 / 本机围栏 / 客机）、`AccessRequirements`（文件系统 / 网络 / 进程树 / 环境白名单）与 `AccessPlan`（隔离方式、是否无围栏、本次要求、网络策略 `NetPolicy`、能否降级）；`none` / `host` / `vm` 三个构造函数是策略实现编译声明时的唯一入口 |
| `src/units/business/sandbox/domain/capability.rs` | 策略能力词汇 `PolicyCapability`（`fenced` / `fs_scope` / `fs_deny` / `net_off` / `net_public` / `net_local_ports` / `net_domain_allowlist` / `process_tree` / `env_whitelist` / `vm_guest`）、稳定 id（`id()`，与序列化同名，由 `src/tests/permission.rs` 钉住）与 `has`；能力清单由策略在 `decl` 里自述，界面与创建校验只认它 |
