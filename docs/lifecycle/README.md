# lifecycle（会话历史生命周期）

> 定位：会话历史做什么——历史列表与只读打开、删除的报账与收尾、改需求后的会话重建。
> 效力：规范｜核对：2026-12-15｜依据：`src/units/business/lifecycle/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)，测试规范见 [TESTING.md](../../TESTING.md)。

## 管什么 / 不管什么

- 管：**会话重建**（`restore_session`）：按 `turn` 的 `rebuild_session` 重建并放回会话，新行续号取全量最大 id + 1、永不回退。
- 管：**历史列表与只读打开**（`history_list` / `history_open`）：列表按树序派生；打开时取内容日志的活动视图（`Content::folded_away`，见 [docs/transcript](../transcript/README.md)）。
- 管：**删除的计划、内存账、墓碑与收尾**（`delete_plan` / `delete_detach` / `retire_plan` / `delete_tail` + `spawn_delete` → `SessionDelete::run` + 启动 `sweep_retired`）：撤权的先后、常驻服务回收、移出内存与待删目录的收集；收尾段先停 guest、再删墓碑条目、最后后台撤围栏授权。
- 不管：行与事件的算术、压缩与转录读时变换（`transcript`）与落盘机制（`conversation::session` 的 `History` 端口）。
- 不管：命令队列、生成驱动与事件台——谁在什么时候重建 / 删除、结果推给谁，由 `runtime` 决定。
- 不管：沙箱与版本化机制（`workspace`）、虚拟机的起停实现（`vm` 的 `GuestStop`）；本单元只按用例顺序调用它们。

## 入站契约与状态归属

- 入站面：`api` 的 `RebuildDeps`（重建要的登记处与探针，按次传入）。
- 删除的收尾对象：`SessionDelete`（`spawn_delete` 在后台线程上 `run`，返回「目标会话是否删成功」）与撤权回调 `ReleaseByLease`。
- 状态归属：`Lifecycle` 只持其它单元的入站面（`history` / `workspace` / `tools` / `vm` / `residents` / `log`），**不自持会话状态**：会话本体、在世表与运行态归 `turn`，经形参 `&mut Turn` / `&Turn` 读写；`registry` / `probe` 经 `RebuildDeps` 按次传入（R12）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`agentloop`、`collab`、`kernel`、`residents`、`session_model`、`tools`、`turn_state`、`vm`、`workspace`
- 谁在用我：`runtime`
- **不引用 `runtime`**：两者同为 `usecase`，`runtime` 已向下指向 `lifecycle`，反向引用会成环（`units.yaml`）。

## 一、删除的四段（计划 → 内存 → 墓碑 → 后台收尾）

- 计划段（`delete_plan`，**调用方线程**）：读元信息 → 拒绝单独删子会话 → 按 meta.parent 收整棵子树 → 去重 guest 租约 → 列待删目录（子树由叶到根）。只读盘，不碰 `Turn`，不进核心队列。
- 内存段（`delete_detach`，**核心线程**）：拒绝删除仍在运行的子树节点 → 移出内存 → 忘掉裁决队。核心线程不读盘、不删目录。
- 墓碑段（`retire_plan`，**调用方线程**）：`History::retire` 把顶层会话目录原子改名进 `data/session/.trash/<名>--<时间戳>/`——从这一刻起 `list` 与按名读取都看不见整棵子树（`FsHistory` 的 `list` / `find` 跳过墓碑区）。同目录的 `<句柄>.json` 是**续删账**（子树、guest 租约、撤树信息）：进程中途死掉后，启动的 `sweep_retired` 凭它补停 guest、撤树、撤围栏（`finish_retired`）。
- 收尾段（**后台线程**）：`delete_reap_residents` 回收常驻服务租约 → `delete_tail` 组出 `SessionDelete` → `spawn_delete` 在 `session-delete` 线程 `run`：**先停 guest、再删墓碑条目**（`drop_retired`），再撤树，最后按租约撤围栏授权；失败只记日志。进程中途退出留下的墓碑条目由下一次启动的 `sweep_retired` 续删（幂等）。

## 改动本单元时必须同步

- `src/units/business/lifecycle/service/history.rs` → 删除的顺序、日志 key（`lifecycle::history_delete` / `lifecycle::session_delete` / `lifecycle::delete_timing` / `lifecycle::release_fences`）与拒绝文案是行为契约：同改 `src/tests/session/lifecycle.rs`。
- `src/units/business/lifecycle/service/restore.rs` 的 `restore_session` → 本单元重建的唯一入口：改签名必须同改 `src/units/business/lifecycle/api.rs` 的 `RebuildDeps` 与调用点。
- `src/units/business/turn/turn/service/rebuild.rs` 的 `rebuild_session` → 本单元重建的唯一入口：改签名必须同改 `src/units/business/lifecycle/api.rs` 的 `RebuildDeps` 与两处调用点。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
