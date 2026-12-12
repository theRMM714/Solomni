# 单元地图 · versions

> 定位：versions（版本化工作区）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-11-27｜依据：`src/units/business/versions/api.rs`

> 本文是 **versions** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/versions/api.rs` | 入站面：`Versions`（版本化工作区的全部用例：拉取 / 提交 / 推送 / 同步 / 状态 / 过滤名单 / 版本视图 / 差异 / 冲突解决 / 回退 / 备份恢复 / 回档 / 回收 / 留档 / 删除）与共享 DTO；另导出 `WorkHandler` / `work_handlers`、`versioned_policy` / `versioned_driver` / `SessionWriteGate`、资产契约（`FileVersion` / `MAX_ASSET_BYTES` / `VERSION_TEXT_LIMIT` / `media_hint`）、内容指纹与读取事实（其它能力只准用这里） |
| `src/units/business/versions/ports.rs` | 出站端口：`WorkStore`（流式资产原语 + 按 `.workignore` 剪枝的清单 `list_visible` + 版本库小文本读 `read_text` / 写 `write_text` + 跨根复制 + 内容寻址对象 + 提交记录 + 拉取基线 + 待恢复事务 + 提交号 + 跨进程锁 + 对象枚举 / 删除） |
| `src/units/business/versions/service.rs` | 门面与底座：`WorkStore` 只在这里（R12）；`VersionService` 的构造、实例级 gate、树回溯、恢复事务、提交号预留、待恢复事务、外部工作区冲突核校，以及跨会话写闸 `shared_guard`（锁文件路径问 `Workspace`） |
| `src/units/business/versions/service/facade.rs` | `Versions` 的唯一 trait 实现：逐条转发到同级子模块（Rust 不允许 trait impl 分块） |
| `src/units/business/versions/service/commit.rs` | 提交族：`commit_locked` 的两条线分派与对象落盘、`refs/agents/<agent>`（发布线）与 `refs/agents/<agent>/saves`（存档线）的读写、归档点、树铺设、归档清理、存档提交与用户提交 |
| `src/units/business/versions/service/diff.rs` | 差异族：`work_diff` 取两侧树（工作线头 / 指定提交 / 沙箱扫描）、按对象与沙箱文件取文本、组装 `DiffReport` |
| `src/units/business/versions/service/sync.rs` | 同步族：pull、沙箱采纳、过期读取、双向同步、导入根、跟踪同步 |
| `src/units/business/versions/service/history.rs` | 历史族：状态盘点、日志、单次提交视图、单文件差异、版本列表 |
| `src/units/business/versions/service/resolve.rs` | 冲突解决族：`ResolvePlan`、拒绝对话渲染、`work_resolve` 的选边、备份与未合并守卫 |
| `src/units/business/versions/service/reset.rs` | 回退族：`work_reset` 的祖先链校验、`paths` 形态按基线铺回 / 删除、`to` 形态移线与重铺工作线跟踪的路径、覆盖前备份进 `lost/` |
| `src/units/business/versions/service/lifecycle.rs` | 生命周期族：丢失文件、恢复、回收、回滚、归档、删除、归档恢复、还原点、提交后丢弃 |
| `src/units/business/versions/service/ignore.rs` | 过滤名单族：`work_ignore` 的 list / add / remove、逐条越界校验、行数与字节上限、整份规则的可编译校验与原子写回（只动版本库目录里的 `.workignore`） |
| `src/units/business/versions/service/driver.rs` | 回合边界的版本化动作与写门禁：`VersionedDriver`（`BenchDriver` 的实现，门禁 / 写前拦 / 写后自动存档 / 批末采纳与回执 / 过期读取判定）与门禁 `SessionWriteGate`（`WriteGate` 的实现：要观察过才准覆盖、压缩后失效） |
| `src/units/business/versions/service/policies.rs` | `versioned` 工作台策略（`BenchPolicy` 的实现）：声明 `name` / `hint` 与布局 `BenchLayout::store()`、能力位 `VERSIONS_CAP`、共享区只读、围栏需求 `required=true`（缺省 `fence_requirement` 由 `shared_writable=false` 派生）；带 `shared-write` 能力组时按 `SHARED_TOOLS` 整组发 11 个 `work_*` 并给出执行者与 `VersionedDriver` |
| `src/units/business/versions/service/work_tools.rs` | 成员侧工作工具执行者：`WorkHandler` 认领 `work_pull` / `work_commit` / `work_push` / `work_sync` / `work_status` / `work_ignore` / `work_versions` / `work_diff` / `work_resolve` / `work_reset` / `work_lost`，参数解析与路径权限在这里收口；`work_handlers` 按工具面发放的 `allowed` 现取执行者 |
| `src/units/business/versions/domain.rs` | 纯逻辑模块根：`asset` / `freshness` / `work_tools` / `workstore` 四个子模块与跨会话写闸持有物 `SharedGuard` |
| `src/units/business/versions/domain/asset.rs` | 通用资产纯逻辑：分块扫描（指纹 / 大小 / NUL 与 UTF-8 判定 / 受限预览）、`FileVersion`、扩展名媒体类型提示与单文件上限 |
| `src/units/business/versions/domain/freshness.rs` | 读取判决纯逻辑：读过的行在新版本里是否原样还在（按内容找连续行窗口，不看行号与时间），结论分 `SameVersion` / `Shifted` / `Changed` 三态 |
| `src/units/business/versions/domain/work_tools.rs` | 成员侧工作工具的回执渲染纯逻辑：工具名清单（`is_work_tool`）、拉取 / 提交 / 推送 / 同步 / 状态 / 过滤名单 / 三方视图 / 差异 / 解决 / 回退 / 备份恢复的回执文本 |
| `src/units/business/versions/domain/workstore.rs` | 版本化工作区纯逻辑的入口：`record` / `path` / `merge` / `resolve` / `status` / `diff` / `reset` 七个职责子模块与内联单测 `tests` 的声明，并向 `api.rs` / `service` 重导出同一个调用面 |
| `src/units/business/versions/domain/workstore/record.rs` | 版本库记录形态：`Index` / `Tree` / `Change` / `Commit` / `Ref` 与待提交、对象信息、GC 报告 |
| `src/units/business/versions/domain/workstore/path.rs` | 路径纯逻辑：相对路径清理、批量校验、拼接、展开与丢失条目判定 |
| `src/units/business/versions/domain/workstore/merge.rs` | 三方比较与冲突：`Conflict` / `PullVerdict` / `Unchanged` / `CommitPlan`、`plan_commit` / `pull_verdict` |
| `src/units/business/versions/domain/workstore/resolve.rs` | 版本预览与解决判定：`VersionView` 族、`local_take_verdict`、备份与丢失报告 |
| `src/units/business/versions/domain/workstore/status.rs` | 状态与回执：`StatusState` / `status_of`、拉取 / 提交 / 同步 / 状态报告 |
| `src/units/business/versions/domain/workstore/diff.rs` | 文本差异纯逻辑：Myers 行级差分、带上下文的 hunk 归并、单文件上限与 `DiffRequest` / `DiffReport` 形态 |
| `src/units/business/versions/domain/workstore/reset.rs` | 回退请求与报告形态：`ResetRequest` / `ResetReport` |
| `src/units/business/versions/domain/workstore/tests.rs` | workstore 纯逻辑单测：路径清理、提交规则、拉取不覆盖本地、解决判定、丢失与备份 |
| `src/units/business/versions/detail.rs` | 落盘适配的模块根：`fs_workstore` 与 `walk` |
| `src/units/business/versions/detail/fs_workstore.rs` | `WorkStore` 的落盘实现：流式扫描 / 写入 / 复制（含跨根备份复制）、按规则剪枝的目录列举、版本库小文本读 `read_text` / 原子写 `write_text`、跨进程锁、版本库对象与对象枚举 / 删除、提交记录、基线、待恢复事务与提交号计数器；目录刷新经 `fs_meta::sync_dir` |
| `src/units/business/versions/detail/walk.rs` | 目录遍历的实现：递归列文件、逐层按名字排序、给了 `.workignore` 规则就整棵剪掉被忽略的子树、按条数上限截断（与 `src/units/business/workspace/detail/walk.rs` 各自一份：跨单元 detail 不可见） |
