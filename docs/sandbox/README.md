# sandbox（执行环境策略）

> 定位：会话只写「用哪个执行环境策略 + 不透明参数」，解释权在实现方——本单元同时是契约、host/none 策略实现、围栏派生与宿主执行服务的家。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/sandbox/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：**执行环境声明** `SandboxDecl`（策略 id + 定版 `pins` + 不透明 `params` + 无沙箱风险确认 `acknowledge`）与解析出来的**事实** `SandboxFacts`（`policy` / `side` / `guest` / `guest_os` / `guest_arch`）。
- 管：**策略契约** `SandboxPolicy`（自我介绍 `decl`、声明校验 `check`、事实求值 `facts`、开一席执行句柄 `open`，以及机器能力 `machine`、这条会话就绪不成立 `readiness`、自带运行能力 `provided`、拒绝对不对 `refusal` / `machine_refusal`、把声明与权限档编译成 `AccessPlan` 的 `access`）与**注册表** `SandboxPolicies`（按 id 取策略、判据统一出口、未登记如实报错；没有缺省回落）。
- 管：**策略能力矩阵** `PolicyCapability`（`fenced` / `fs_scope` / `fs_deny` / `net_off` / `net_public` / `net_local_ports` / `net_domain_allowlist` / `process_tree` / `env_whitelist` / `vm_guest`）：策略在 `decl.capabilities` 里声明实现了哪些，界面与创建校验据此列出能力、参数与说明；没实现的不列出（如没有声明任何网络能力的策略不显示网络档位）；`net_local_ports` 这类**按本机**判的能力，本机落不下去时同样不列出——
`PolicyDecl.capabilities` 只有能力清单，没有逐项的「可用性 + 原因」字段，要标不可用得先扩这个结构（`src/units/business/sandbox/domain/facts.rs`）。
- 管：能力清单的机器可读出口：`--print-host-capabilities`（`src/entry/probes/capabilities.rs` 转调 `sandbox::api::host_capabilities`，与 `decl` 同一份）。落不下去时的原因与出路不写进能力表，走启动报告与回执说明（见 [permission 门户](../permission/README.md)）。
- 管：**会话级权限语义** `AccessPlan` / `AccessRequirements` / `Isolation`：策略在创建会话时把「用哪个隔离、文件 / 网络 / 进程 / 环境要求、`NetPolicy`、能否降级」编译成一份不可变事实，落进 `meta.yaml` 的 `access`，后续执行只读它；`unfenced` 只由 `none` 产生。
- 管：**就绪判定** `Requirement` / `Readiness` / `Machine`——「缺什么、怎么补」由策略自己说；`session_ops` / `turn` / `system` 只问注册表，不认策略 id、不拼判据。
- 管：**镜像契约与派生** `GuestImage`（磁盘 + 可选内核 / initrd + agent + 共享客户端 + 自带运行能力）、`classify_base`（按磁盘与可选 `guest.yaml` 判一份虚拟根可不可用）、`write_image`（按自证过的事实回写画像），以及按 `TargetSpec` 取镜像的 `guest_image_of` / `guest_platform_of` / `guest_os_of` / `guest_runtimes_of` / `path_codec_of`——`vm` 起客机前读它，`provision` 装完写它，`catalog` 的 `packages` 按它选运行包、`modules` 按平台判入口。
- 管：**执行端口** `Sandbox`（`precheck` 自检 + `run` 真跑，`ExecKind` 分 shell、filetools 与模块命令）与 **`Executor`**（宿主模块工具 / 一次性 shell 的执行与围栏释放）——一席的 shell 与模块工具都从这里走，`agentloop` 不再认识 `vm`；执行面开不出来时用 `refused(why)` 拒绝一切调用。
- 管：**本机/none 策略实现与执行服务**：`src/units/business/sandbox/domain/host_exec.rs` 的 `HostPolicy` / `HostSandbox` / `host_policy` / `none_policy` / `host_capabilities`；`src/units/business/sandbox/service/exec.rs` 的 `ExecutorService` 是 `ProcessRunner` / `FenceHost` / `FenceGate` 与模块租约的唯一持有者；`src/units/business/sandbox/service/fence.rs` 的 `ToolFenceGate` 做围栏裁决；`src/units/business/sandbox/domain/fence.rs` 从沙箱与模块事实派生 `FencePlan`；`src/units/business/sandbox/domain/env.rs` 派生 `member_env`（围栏、PATH、工具链根、模块注入）。
- 不管：**具体环境怎么起**——本机侧隔离在内核围栏（`kernel`），虚拟机侧在 `vm`；本单元只认「哪一侧、客机是谁」这些事实，并实现 host / none。
- 不管：**会话怎么选它**（`session_model` 只存声明与事实快照）、**装配怎么用事实派生计划**（`session_ops` / `vm`）、**呈现层怎么列可选策略**（`session_ops` 的 `SandboxChoices`）。

## 入站契约与状态归属

- 入站面：`api`——`SandboxDecl` / `SandboxFacts` / `PolicyDecl` / `SandboxPolicy` / `SandboxPolicies` / `PolicyCapability` / `AccessPlan` / `AccessRequirements` / `Isolation` / `Requirement` / `Readiness` / `Machine` / `HOST_POLICY` / `NONE_POLICY` / `VM_POLICY`，执行端口 `ExecKind` / `ExecRequest` / `ExecOutcome` / `Executor` / `Sandbox` / `refused`，围栏派生 `plan_for_call` / `plan_for_service` / `plan_for_session` / `plan_standalone`，运行环境 `MemberEnvFacts` / `member_env`，host/none 策略 `host_policy` / `none_policy` / `host_capabilities`，客机词汇 `GuestArch` / `GuestOs`，镜像契约与派生 `GuestImage` / `GuestClients` / `GuestAgent` / `classify_base` / `guest_platform` / `write_image` / `guest_image_of` / `guest_platform_of` / `guest_os_of` / `guest_runtimes_of` / `path_codec_of`。
- 登记三个策略：`host`（本机围栏）与 `none`（无沙箱）在本单元（`src/units/business/sandbox/domain/host_exec.rs`，经 `sandbox::api::host_policy` / `none_policy` 取实例），`vm` 在 `vm`（`src/units/business/vm/domain/policy.rs`，经 `vm::api::vm_policy` 取实例）；组合根按 host / none / vm 顺序登记进 `SandboxPolicies`，**没有缺省项**，创建会话必须显式选一个。
- 状态归属：会话的**声明与事实**落在 `meta.yaml`（`SessionMeta.sandbox` / `SessionMeta.facts` / `SessionMeta.access`，由 `session_ops` 在新建与改配时同一次重算）；本单元自身无状态（注册表是装配期构造的只读表）。
- **`side` 复用 `pure` 的那一份**：`Side`（`host` / `guest`）与派生选型 `TargetSpec` 在 `exec_model`，本单元不另立副本（R15）；`SandboxDecl::target(&facts)` 是声明到选型的唯一换算。
- **参数不透明**：`params` 是策略自己的对象，本单元只校验「是不是给这个策略的」，字段含义在各策略实现里（虚拟机策略只认 `guest`，本机策略没有参数——`null` 与空对象同义，向导与会话配置发的是空对象）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`exec_model`（`Side` / `TargetSpec`）、`registry_model`（`Param` / `ParamType`）、`workbench`（`Bench` 与模块访问事实）、`i18n`（围栏裁决文案）、`kernel`（围栏、策略端口与宿主探针）。
- 谁在用我：`session_model`（存声明与事实）、`session_ops`（建会话与改配时求事实、派生计划）、`vm`（登记客机策略）、`agentloop`（装配期从 `SandboxPolicies` 开一席的执行句柄，引擎只认 `Sandbox`）、`runtime` / `lifecycle`（持有 `Executor`）、`residents` / `turn`（围栏派生与运行环境）、`presentation`（配置界面列可选策略）。

## 改动本单元时必须同步

- `docs/session/session-model.md` → `meta.yaml` 的 `sandbox` / `facts` / `access` 三段口径（声明是唯一真相，事实与计划是创建时快照）。
- `docs/vm/README.md` → 虚拟机策略只是「一种执行环境」：档位词汇改成策略词汇时两边不许各说一半。
- `rules/specs/registry.md` → `settings.yaml` 只剩 `sandbox.machine.windows.write_acl`（机器授权），默认执行环境已删除、创建必选。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
