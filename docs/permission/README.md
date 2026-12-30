# permission（权限）

> 定位：独立于会话的一类纯领域规则——只回答「这个会话能不能出站」。
> 效力：规范｜核对：2026-12-29｜依据：`src/units/pure/permission/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：网络档位（`offline` / `online`）的解析、根 ceiling 与子会话 narrowing 的合并；生效态 `PermissionSet` 只承载这一个开关。
- 不管：文件可达范围。沙箱、模块目录、工具链都是**固定授予**，不参与判定（见「二、固定授予」）；模块清单里的 `permissions`（`rules/specs/module.md`「五、权限」）也由工作台的围栏派生与执行档消费，不经过这里的档位判定。
- 管：共享区路径归属的规则与值类型——`ScopeMode` / `SharedScope` / `SharedEdit` 与命中、收窄（`src/units/pure/permission/domain/shared_scope.rs`）。
- 不管：共享区怎么落盘与寻址（在 `workspace` 的策略）；策略参数里那份不透明字段怎么解释在 `src/units/business/workspace/domain/scope.rs`（见「三、共享区归属」）。
- 不管：不认会话、不碰文件系统、不持端口、不持有状态。落盘的声明只在会话 `meta.yaml`（`permission.ceiling` / `permission.narrowing`），生效态每次现算；全局没有权限默认值。

## 入站契约与状态归属

- 入站面：`api`——重导出 `PermissionSet` / `PermissionDefaults` / `PermissionLayer` / `PermissionOverride` / `ProfileId` / `ProfileSpec`，以及共享区 `ScopeMode` / `SharedScope` / `SharedEdit` 与 `hit` / `normalize` / `validate_entry`。
- 出站端口：无（纯领域，不自持端口）。
- 状态归属：不持有状态；生效态由 `turn` 的 `service::facts::permissions_for` 经 `session_model::api::permissions` 沿权限链现算（`src/units/business/turn/turn/service/facts.rs`），装配进 `workbench` 的 `Bench.permissions`（`src/units/business/workbench/domain/bench.rs`）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（纯领域，不依赖别的单元）
- 谁在用我：`catalog`、`proxy`、`runtime`、`session_model`、`turn`、`versions`、`session_ops`、`workbench`、`workspace`

## 一、只有网络是权限

| id | 标签 | 出站 |
| --- | --- | --- |
| `offline` | 离线（默认） | 否 |
| `online` | 联网 | 是，取决于所选执行环境是否声明 `net_public` |

- 两档只差一个开关：`PermissionSet { profile }`，`allows_network()` 是它唯一的行为。
- 出站的上限是**会话创建时选的执行环境策略**：`online` 要求策略在 `PolicyDecl.capabilities` 里声明 `net_public`；没声明的（如 `none`）在创建、切档与编辑权限时统一拒绝，文案含「不支持出站网络」（`ensure_online_allowed`，`src/units/business/session_ops/service.rs`）。
- 策略**没有声明任何网络能力**（`net_off` / `net_public` 都没有，例如 `none`）时，创建向导、会话配置与状态栏都不显示网络档位：完全信任的执行环境不做网络围栏，档位没有可执行的语义；向导与保存也不提交 `permission` 字段。
- 策略在创建时把「权限档 + 策略能力」编译成 `AccessPlan` 落进 `meta.yaml`：`AccessPlan.net` 就是这一趟围栏用的 `NetPolicy`。改档会重算 `AccessPlan`，不靠运行时读全局设置。
- 代理不特殊、不默认联网：未显式选择档位时用 `PermissionDefaults::default()` 的 `offline`，与普通会话同一条创建路径、同一套校验（`ProxySeed.profile = None` 表示用默认档）。
- 独立模块工具、常驻服务与构建没有会话策略可依：它们按显式 `FenceRunPolicy` 跑，不读任何全局网络开关。常驻服务缺省与模块工具同档（`permissions.run` 缺省 `fenced`）：经模块作用域固定授予（模块目录只读、自己的私有区可写、运行包/工具链只读、默认断网），停/崩溃与按租约回收会释放本容器授权；需要宿主权限或联网时清单显式 `run: full`（宿主权限例外，与 `fs`/`net` 互斥，见 `src/units/business/catalog/modules/domain/module.rs` 的 `check_permissions`）。常驻服务没有会话/工作区上下文：`fs.read: workspace` 与 `fs.*: agent` 在 `fenced` 服务上启动时如实拒收；执行期缺口验收见 `tests/gaps.yaml#residents.service-fence`。
- 模块可以只收窄网络：声明 `permissions.net: off` 的模块，它那次调用的 `FencePlan.net` 被收到 `Off`——会话放行网络时也照样断网。
- 档位名不描述「能读哪里」——没有那样的档位，也没有逐工具决定。
- `FencePlan.net` 还有第三态 `Local { ports }`：它**不是档位**，而是一次调用的显式例外——`shell` 的 `local_ports` 只放行那几个宿主回环端口，清单外连不上，产品自己监听的端口一律拒（判据与中继在 `crates/kernel/src/kernel/detail/container/relay.rs`）。
- Windows 与 Linux 后端把 `Local` 落得下去；`Confine::local_relay` 答不出 `true` 就在守门进程里拒绝执行，**不**降级成回环全通（`crates/kernel/src/kernel/detail/confine/job.rs`）。
- 建不出非特权命名空间的机器拿不到「仅回环」这一档（Linux 上 AppArmor 可挡住未受约束进程建 userns）。产品不降级也不静默：启动报告与回执给出原因与出路（原因词在 `locales/zh-CN.ftl` 的 `enum-reason-linux-netns`，出口在 `crates/kernel/src/kernel/detail/process.rs` 与 `src/entry/startup.rs`）；出路都要 root，由用户自己执行，产品不代改系统。
- 这一档两侧都有探针：正向 `tests/linux/probes/relay.rs`，受限现场 `tests/linux/probes/relay_restricted.rs`。

## 二、固定授予（不经权限判定）

- **私有沙箱恒可读写**：这是 agent 的工作副本，写它不需要任何档位。
- **模块目录恒只读**；模块自己的私有区（`data/modules/<id>/userdata`）只给模块工具进程写；模块工具写**调用方 agent 的沙箱**（契约见 [rules/specs/module.md](../../rules/specs/module.md)）。
- **共享区只读**（版本化工作区）只在那一个模块声明了 `fs.read: workspace` 时、只对它的调用授一次；写共享主副本谁都做不到，改动走 `work_commit` / `work_push`（或一次合成发布的 `work_push_squash`）。plain 工作区共享区就是可写工作树（见「三」），带围栏时整棵进可写面。
- 会话的只读面只有自己的沙箱、模块目录与工具链；要读外部目录先把它纳入当前工作树工作副本，或绑成工作区的外部根（工作区是一等实体，见 [workspace/README.md](../workspace/README.md)）。
- **项目工具链与运行包**恒只读（可信执行基座，机器级一次性预授，与档位无关，见 [kernel/README.md](../kernel/README.md) 的围栏落点说明）。
- 因此「读模块源码」「读写共享区」「执行落点在哪」都不是权限项：可达范围由固定授予与围栏决定（模块目录只读、私有沙箱 rw、版本化主副本不进围栏），执行落点恒为私有沙箱（见「四」）。

## 三、共享区归属（规则在本单元，落盘与解释在 workspace）

- 共享区在**版本控制工作台**里是主副本：不进 shell 围栏，agent 只写沙箱，改动经 `work_add` / `work_commit` / `work_push`（或 `work_push_squash` 合成一次发布）。**不版本化（plain）**时共享区就是唯一工作树：`shell` 与 `solomni filetools` 直接写它（在围栏内），`SharedScope` 不约束它们。
- 「这次会话能读 / 能写共享区的哪些路径」是 `SharedScope`（本单元的值类型：三态 all / none / 路径数组 + 黑名单）；声明写在 `meta.yaml` 的 `workspace.params`（会话只搬声明，参数由工作台单元解释）。没有全局默认范围，也没有全局硬黑名单——根用 `apply_root`，子用 `apply_narrowing`。
- 它约束的是**版本化工作工具**（`work_*` 与受控 `work` CLI）的路径归属（谁能读、谁能直写、谁能拉、谁能提交），不是围栏里的 ACL，也不约束 `shell` / `solomni filetools` 的可达范围——因此没有任何按会话的 ACL 授予与对账（依据见 [docs/workspace/README.md](../workspace/README.md)）。
- 语义与校验在本单元 `src/units/pure/permission/domain/shared_scope.rs`；`workspace` 的 `scope_from` 只把策略参数读成 `SharedEdit` 再交给 `apply_root` / `apply_narrowing`（`src/units/business/workspace/domain/scope.rs`）。

## 四、执行落点恒为私有沙箱

- shell 的每次调用都用同一套授予：cwd = 私有沙箱，私有沙箱 rw；模块目录、基础 / 项目工具链只读；`net` 取会话 `AccessPlan.net`（显式给 `local_ports` 时改成只放行那几个本机回环端口，见「一」的第三态）。**调用参数里没有范围旋钮**，也没有第二条「外部落点」的路。
- 要够到沙箱外的东西只有一条路：先在自己的工作树沙箱里操作（编辑发布走 `work_add` / `work_commit` / `work_push`，跑测试走 `solomni work clone` 拷一份含未跟踪依赖的忠实快照）；版本化工作区的主副本永不进围栏（plain 工作区共享树就是可写 `home`），模块 `userdata` 不可写，模块 secrets 不注入。
- 带围栏的执行环境装不上就拒绝（`allow_degraded=false`），不回退到无围栏执行；只有创建时显式选了 `none` 并确认风险的会话才不做 OS 围栏（`AccessPlan.unfenced`）。
- 没有工具级确认：权限侧不产生裁决卡，也没有「本轮放行」这类开关；需要人定夺的是核心自己的关卡（建会话、验收、定版）与工具层的围栏裁决（授不上必要落点时问一次「无围栏跑 / 放弃」，见 [tools-and-roles.md](../agentloop/tools-and-roles.md)）。

## 五、围栏派生

- `FencePlan::for_call` / `FencePlan::for_session`（`crates/kernel/src/kernel/contracts/fence.rs`）派生同一套固定并集：私有沙箱可写 + 模块目录只读 + 该模块私有区可写，`net` 取 `AccessPlan.net`；会话 base 的撤销走会话租约（`release_by_lease`）。
- VM guest 的 per-call 断网由 guest helper 按策略里的 net 做，失败 fail-closed。
- guest 与本机 Linux 共用 `crates/kernel/src/kernel/contracts/fence.rs` 的 `LINUX_READ_ONLY_BASELINE`：含运行库、解释器、DNS 配置与 Debian / RHEL 两系的 CA 路径；缺路径由消费者跳过。
- Windows 的容器身份 = `会话租约 + agent`：`home`、`cwd`、每条授予与网络档位都不进身份；模块私有区按每模块数据能力 `solomni.module.<id>.data` 收口。
- 机器级授权（`sandbox.machine.windows.write_acl`）是运行期事实，不是启动快照：运行中开关即时生效，关授权不撤已授 ACL、丢掉在世会话，有会话在生成时拒绝切换；`SOLOMNI_FENCE_WRITE` 生效时授权被锁定，运行中不能改。

## 六、根 ceiling + 子会话逐层收窄

- 根写 `permission.ceiling`，子写 `permission.narrowing`；effective = `PermissionDefaults::default()`（离线）→ 根 ceiling → 沿祖先链每层 narrowing。
- 子只能换更低档：`apply_narrowing` 用 `rank()` 比较，比父宽即报错（`src/units/pure/permission/domain/permission/base.rs`）。
- 共享区的收窄与档位无关：`SharedEdit` 的 `apply_root` / `apply_narrowing`（`src/units/pure/permission/domain/shared_scope.rs`）独立校验，`workspace` 的 `scope_from` 只把策略参数读成它（`src/units/business/workspace/domain/scope.rs`）：子只能更窄，父编辑只改 ceiling、不覆盖子收窄。
- 档位切换是根级动作：整棵 work tree 有会话在生成时拒绝（先停再切）；切换从下一次求合并起生效。切到 `online` 还要过执行环境能力：检查发生在写 `meta.yaml` 之前，被拒时会话保持原档且没有落盘副作用；成功时同一次重算 `meta.access`，保留租约与已授 ACL，只丢常驻会话（下次调用按新档取令牌）。

## 七、安全验收

- 只有两档，且两档只差网络（`profiles_are_two_tiers_that_differ_only_in_network`，`src/tests/permission.rs`）。
- 根可换档、子只能收窄、空层不改生效态（`permission_set_root_and_narrowing_only_touch_the_tier`，`src/tests/permission.rs`）。
- 围栏的固定并集：私有沙箱（`home`）+ 该模块私有区可写、模块目录只读子树、`net` 取 `AccessPlan.net`（`fence_spec_grants_fixed_surfaces`）。
- 共享区三态与黑名单：序列化、交集、收窄不放大（`shared_scope_narrowing_never_widens`、`shared_scope_serde_and_merge_edges`，`src/tests/permission.rs`）。
- 工作工具的路径过滤跟着读写范围走（`src/tests/permission.rs` 的写范围与读范围用例）；`write=none` 时提交 / 推送被拒（`no_write_scope_refuses_commit_and_push`）。
- 工具面只由工具面决定，档位不裁剪（`profile_does_not_change_the_tool_face`，`src/tests/tools/shell.rs`）。
- Linux 只读基线含 DNS 与 Debian / RHEL 的 CA 路径（`linux_baseline_covers_dns_and_ca_paths`，`src/tests/permission.rs`）。
- 策略不支持出站时切不到 `online`，且会话仍是 `offline`；换成支持出站的执行环境后 `online` 与随后的 `offline` 都能成功（`set_permission_profile_requires_a_policy_that_can_reach_the_network`，`src/tests/api/session.rs`）。
- 策略不支持出站时创建联网档被拒且不留会话（`creation_rejects_online_profile_when_policy_cannot_reach_network`，`src/tests/session/tree.rs`）。
- 策略不支持出站时从“更多会话设置”编辑成联网档同样被拒，会话仍是离线（`edit_rejects_online_profile_when_the_policy_cannot_reach_network`，`src/tests/session/tree.rs`）。
- 代理不默认联网；显式联网但策略不支持出站时同样被拒（`proxy_creation_follows_the_default_profile`、`proxy_creation_rejects_explicit_online_when_policy_cannot_reach_network`，`src/tests/runtime/proxy.rs`）。
- CI 的 `--fence-live` 门禁把安全探针的环境跳过记 `quality-fail`，不许当成通过（`tests/gates/steps.js` 的 `securitySkipsIn`）；`--strict-env` 没带 `--fence-live` 同样失败。
- 运行中开关机器级授权即时生效：开→授权为真且就绪，关→授权为假并丢掉在世会话；生成中拒绝切换，关授权不撤已授 ACL（`toggling_machine_authorization_takes_effect_without_restart`，`src/tests/session/edit.rs`）。
- 围栏路径的根内判定在规范化失败时拒绝含上级段的路径（`inside_root_rejects_parent_escape_even_when_canonicalize_fails`，`crates/kernel/src/kernel/detail/confine/windows/tests.rs`）。

## 改动本单元时必须同步

- 改语义 → 本页 + `rules/specs/registry.md`（settings 的 sandbox 段）+ `docs/session/session-model.md`（meta 的 `permission` 段与 `workspace.params`）。
- 改共享区归属 → `docs/workspace/README.md`、`docs/agentloop/tools-and-roles.md` 的路径模型。
- 改 `FencePlan` / `Grant` / `NetPolicy` 字段 → 三平台后端（`trait Confine` 的四个实现）与跨平台字面量门禁（`crates/kernel/src/kernel/contracts/fence.rs`）。
- 改档位 → `各单元的 commands.yaml`、`docs/agentloop/tools-and-roles.md`、Web 配置页与冒烟。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |