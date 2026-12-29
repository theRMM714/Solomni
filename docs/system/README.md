# system（系统维护与自检）

> 定位：系统维护与自检——把「这台机器能承载什么、占了多少钱、缺什么、怎么清」做成一份可执行的结论，供启动相命令与 Web 共用。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/system/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：自检报告——平台与架构、围栏事实、外部可执行、基础工具链、进程账、虚拟机档逐条要求、存储概览。
- 管：存储报告的对外形状与回收命令的语义分派（有类别按类别、无类别整体回收）。
- 管：依赖补齐的状态查询、补齐执行与虚拟根还原的确认门槛；显式 `update` 按统一频道 hash 检查可更新项，确认后安装 guest-tools / solomni-mini。
- 管：模块构建在维护视角下的前置校验（模块存在、目标与出网开关）。
- 管：便携维护（`--setup`）——shim 落盘与用户 PATH 的追加 / 摘除 / 还原（Windows 写注册表；unix 把 PATH 标记块写进用户 shell rc，写前经呈现层的确认问答）、只读状态视图、围栏机器级预授（预授成功顺手把授权记进设置）；写入结果按一句话回执交呈现层排版。
- 不管：回收与补齐的实现（缓存回收归 `storage`、补齐归 `provision`）、构建编排（归 `builds`）、模块清单（归 `modules`）、工具链条目解析（归 `src/entry/toolchains.rs`）；版本库文件不在存储回收范围，被折叠的旧提交由 work 的显式历史重建清理（归 `versions`）。
- 不管：命令名、别名、分组与手册排版（归 `各单元的 commands.yaml` 与 `src/presentation/cli/catalog.rs`）；也不解析 argv（归 `src/presentation/cli/boot.rs`）。

## 入站契约与状态归属

- 入站面：`api::System` 的方法（自检 / 存储 / 回收 / 补齐状态 / 补齐 / 还原 / 构建 / 更新 / 作业进度 / 便携维护）与 `api::Fault`——`code` 是退出码，`message` 是给人看的一句话，呈现层只打印它、按 `code` 退出。
- 便携维护另有 `api::SetupOps` 端口（`apply` / `fence_missing` / `fence_ensure`）与 `api::SetupMode` 的模式表：`apply` 带一个确认回调——只有 unix 写用户 shell rc 前会问，呈现层按 `SOLOMNI_SETUP_YES`（只认 1/0）与入口有没有人可问给答案，答案 false 只回执不写；写入实现（注册表、shim、shell rc、ACL）在 `src/units/business/system/detail/setup.rs`，存储机制走 kernel 端口 `UserPath`（HKCU）与 `ShellRc`（rc 探测读写），`service` 只持端口；`api::FencePolicy` 是「预授成功后把授权记进设置」这一个动作的端口（`fence`/`all` 成功后才调，失败只降级成一行回执、不改退出码）；启动期对账（`src/entry/portable.rs`）也只经这些端口取缺项与预授。
- 出站端口：`storage` / `provision` / `builds` / `modules` 的 `::api`，加上装配期注入的基础工具链事实与出网开关，全部经 `SystemDeps` 注入。
- 状态归属：本单元不持有状态；自检是只读快照，回收 / 补齐 / 构建的状态归各自的 owner（`storage` 的作业与上次回收摘要、`provision` 的补齐进度、`builds` 的构建状态）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`catalog`、`exec_model`、`kernel`、`maintenance`、`provision`、`vm`
- 谁在用我：`entry`、`presentation`

## 一、命令面与执行面的分工

- 命令名、参数与确认门槛的唯一声明是 `各单元的 commands.yaml`；操作数由 `crates/cli/src/op.rs` 的 `parse` 按声明转成 JSON，`src/presentation/cli/boot.rs` 只按字段名取值、翻成 `api::System` 的一次调用并排版回执。
- 确认门槛：`ensure` / `reset` 缺 `confirm` 报 `Fault::usage`；`gc` 无类别时缺省 dry-run（返回 0 并给预览），带类别时缺 `--yes` 由呈现层按预览退出 2；`update` 缺 `--yes` 只报告可更新项（`preview:true`、退出 0），`--yes` 才下载安装，缺省组件为全部可更新部件，也可点名 `guest-tools` / `solomni-mini`。
- 退出码口径：0 成功 / 1 执行失败 / 2 用法或确认门槛不对，由 `Fault` 的两个构造器区分。
- 状态视图：`setup status` 的回执是平台 / 根 / PATH 入口 / 围栏缺项的键值块，unix 的 `path.targets` 逐条列出 shell rc 目标（file / dialect / hasBlock / current，探测失败给 error），呈现层不带 `--json` 时排成基础三行加 rc 行（`[便携]` 前缀），带 `--json` 时原样打这份 JSON。
- 机器回执：呈现层加 `--json` 时只输出一段 JSON，字段逐命令写在 `各单元的 commands.yaml` 的 `json`（本单元给的是值，排版与“加法”在 `boot.rs`）；失败时 stderr 一行 `{"error","code","domain"}`，退出码与人工模式一致。

## 二、自检报告

- `doctor` 只读：围栏事实、外部可执行（python / node / curl）、基础工具链投影、进程账、虚拟机档逐条要求、存储概览。
- `doctor_with(fence)` 让调用方注入围栏事实：启动期复用同一次能力探测，自检与启动报告不会各问一遍（用例见 `src/tests/diagnostics.rs`）。
- 虚拟机档那几条读的是组合根注入的 `VmTools`（与界面同一份位置口径：登记值 → 项目内补齐 → PATH），自检不自己拼路径，`--doctor` 与界面不会各判一套。
- 报告是机器可读契约：字段名与取值由 `src/tests/diagnostics.rs` 直接断言。

## 三、写操作的路径

- `ensure`（下载并写进项目内）、`reset`（删虚拟根内状态后重建）、`gc`（删缓存与内容对象）——三条都要求 `confirm`，缺了如实报用法错，不静默降级成只读。
- `update` 的缺省路径只读（展示 `available` 的候选 hash 版本、大小；基础虚拟根候选只提示、`actionable:false`，随产品 pin 升级）；`confirm=true` / `--yes` 才安装可更新的 guest-tools / solomni-mini，成功后清 startup 提醒缓存。
- `reset` 成功后顺带清该虚拟根的构建缓存；清缓存失败不影响还原结论。

## 改动本单元时必须同步

- `src/presentation/cli/boot.rs` → 新增或改启动相命令时同步操作数解析、回执与退出码。
- `各单元的 commands.yaml` → 命令名、分组、参数声明与确认门槛；装配期由 `src/entry/assembly_boot.rs` 的 `command_ops` 对声明做硬失败自检，表与两处分派的对齐由 `src/tests/commands.rs` 锁死。
- `src/entry/assembly.rs` → `SystemDeps` 的装配；新增端口注入只在这里落一次。
- `docs/entry/README.md` → 组合根不再执行产品命令；启动相清单以本页与命令表为准。
- 测试缺口：本单元是业务单元，缺口记在 `tests/gaps.yaml`；格式见 [rules/testing/gaps-acceptance.md](../../rules/testing/gaps-acceptance.md) 的「缺口账」。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
