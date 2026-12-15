# 单元地图 · versions

> 定位：versions（版本化工作区）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-11-27｜依据：`src/units/business/versions/api.rs`

> 本文是 **versions** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/versions/api.rs` | 入站面：`Versions`（版本化工作区的用例：提交 / 推送 / 拉取 / 状态 / 差异 / 外部采纳 / 恢复 / 自动提交 / 过滤名单 / 版本视图 / 消息锚点 / fork）与共享 DTO；另导出 `WorkHandler` / `work_handlers`、`versioned_policy` / `shared_policy`、资产契约（`FileVersion` / `MAX_ASSET_BYTES` / `VERSION_TEXT_LIMIT` / `media_hint`）；写门禁、过期读取与约定文档不在本单元（见 `context`） |
| `src/units/business/versions/ports.rs` | 出站端口：`WorkStore`（流式资产原语 + 按 `.workignore` 剪枝的清单 `list_visible` + 版本库小文本读 `read_text` / 写 `write_text` + 跨根复制 + 内容寻址对象 + 提交记录 + 命名引用 + 暂存区 + 消息锚点 + 待恢复事务 + 提交号 + 跨进程锁；提交与对象只增不删） |
| `src/units/business/versions/service.rs` | 门面与底座：`WorkStore` 只在这里（R12）；`VersionService` 的构造、实例级 gate、树回溯、恢复事务、提交号预留、待恢复事务与跨会话写闸 `shared_guard`（锁文件路径问 `Workspace`） |
| `src/units/business/versions/service/facade.rs` | `Versions` 的唯一 trait 实现：逐条转发到同级子模块（Rust 不允许 trait impl 分块） |
| `src/units/business/versions/service/branch_push.rs` | 会话分支推送与拉取族：`work_pull_branch` 复用同一套重放只移动分支 / 暂存 / 沙箱（不动 main 与共享区）；`work_push_branch` 把 `heads/<session>` 的提交逐条 rebase 到 `main`；冲突时写 `Stage.rebase`（含按原始提交号携带的手解）、冲突标记与原始副本并校验解决结果保留主线内容；解决期间 main 前进按冲突文件判失效——未被改动则携带手解从新主线头重放，被改动才作废并点名路径；解决后继续重放并用 `Pending::FastForward` 快进 main 与分支并重置暂存 |
| `src/units/business/versions/service/commit.rs` | 提交族：对象落盘、`refs/heads/<session>`（会话分支）的读写、树铺设与用户投喂提交；会话分支提交在 `stage.rs` / `branch_push.rs` 中构造 |
| `src/units/business/versions/service/sync.rs` | 同步族：外部采纳（`work_sync`，author=external）、共享工作树自动提交（`work_auto_commit`）与外部根首次导入，共用 `shared_commit` 写入路径 |
| `src/units/business/versions/service/status.rs` | 状态族：`work_status` 的四参照状态（沙箱 / 暂存 / 分支头 / main 头）、ahead/behind 链计数、rebase 冲突态摘要与外部脏路径清单 |
| `src/units/business/versions/service/diff.rs` | 差异族：`work_diff` 四范围（working / staged / branch / commit）的文件级差异，文本经 `workbench::line_diff` 渲染，二进制 / 过大只给元信息 |
| `src/units/business/versions/service/restore.rs` | 恢复族：`work_restore` 按路径把沙箱内容恢复成会话分支头那一版（只动沙箱；冲突态与不在分支里的路径拒绝） |
| `src/units/business/versions/service/history.rs` | 历史族：提交日志、单次提交视图与单文件内容 |
| `src/units/business/versions/service/lifecycle.rs` | 生命周期族：事务恢复与主线 head |
| `src/units/business/versions/service/ignore.rs` | 过滤名单族：`work_ignore` 的 list / add / remove、逐条越界校验、行数与字节上限、整份规则的可编译校验与原子写回（只动版本库目录里的 `.workignore`） |
| `src/units/business/versions/service/driver.rs` | 共享工作树回合边界：`SharedDriver` 在工具写入/批次后自动提交 main；独立工作树没有自动存档，提交由 agent 显式 `work_commit`；写门禁见 `context` |
| `src/units/business/versions/service/policies.rs` | 两种工作树的工作台策略实现（`BenchPolicy`）：`versioned`（能力位 `VERSIONS_CAP`、共享区只读、围栏需求 `required=true`、给只读版本组与带 `shared-write` 时的写版本组挂执行者，没有自动存档驱动）与 `plain`（能力位为空、共享区可写、不给版本执行者、给出 `SharedDriver`）；工具可见性不在这里决定 |
| `src/units/business/versions/service/anchor.rs` | 消息锚点与 fork 检出：`work_anchor_lines` 给本轮每条新消息行共用一次不可变工作副本提交并保存会话暂存区（不移动分支），`work_anchor_at` 按消息行查提交号，`work_fork` 用锚点提交建新会话分支、检出沙箱并复制暂存区 |
| `src/units/business/versions/service/stage.rs` | 显式暂存族：`work_add`（首次从 main 建会话分支并检出空沙箱、按路径暂存 / 暂存删除）与 `work_commit_staged`（以暂存树为准写 `refs/heads/<session>` 分支提交，没有暂存改动拒绝） |
| `src/units/business/versions/service/work_tools.rs` | 成员侧工作工具执行者：`WorkHandler` 认领全部 `work_*`（只读组要读权限、写组要提交权限），参数解析与路径权限在这里收口；`work_handlers` 按工作台策略给出的工具名单现取执行者 |
| `src/units/business/versions/domain.rs` | 纯逻辑模块根：`asset` / `work_tools` / `workstore` 三个子模块与跨会话写闸持有物 `SharedGuard` |
| `src/units/business/versions/domain/asset.rs` | 通用资产纯逻辑：分块扫描（指纹 / 大小 / NUL 与 UTF-8 判定 / 受限预览）、`FileVersion`、扩展名媒体类型提示与单文件上限 |
| `src/units/business/versions/domain/work_tools.rs` | 全部 `work_*` 的回执渲染纯逻辑（双 face 共用）：工具名清单（`is_work_tool`）与各工具回执文本 |
| `src/units/business/versions/domain/workstore.rs` | 版本化工作区纯逻辑的入口：`record` / `path` / `merge` / `status` 四个子模块的声明并重导出调用面 |
| `src/units/business/versions/domain/workstore/record.rs` | 版本库记录形态：`Tree` / `Change` / `Commit` / `Ref` / `CommitSummary` 与待恢复事务 `Pending`（含 `Pending::FastForward`） |
| `src/units/business/versions/domain/workstore/path.rs` | 路径纯逻辑：相对路径清理、批量校验、拼接、展开与丢失条目判定 |
| `src/units/business/versions/domain/workstore/merge.rs` | 三方合并与冲突：`Conflict` / `ConflictAt` / `MergePlan`、`plan_merge` / `merge_attempt` |
| `src/units/business/versions/domain/workstore/status.rs` | 暂存与回执：`Stage`、rebase 暂停态 `RebaseState` 与手解携带 `Resolution`、消息锚点 `Anchor`、暂存 / 提交 / 推送 / 同步 / 拉取 / 恢复报告、状态与差异 DTO（`WorkStatus` / `DiffRequest` / `DiffReport`）及纯推导（`tree_changes` / `working_changes` / `status_parts`） |
| `src/units/business/versions/detail.rs` | 落盘适配的模块根：`fs_workstore` 与 `walk` |
| `src/units/business/versions/detail/fs_workstore.rs` | `WorkStore` 的落盘实现：流式扫描 / 写入 / 复制（含跨根备份复制）、按规则剪枝的目录列举、版本库小文本读 `read_text` / 原子写 `write_text`、跨进程锁、版本库对象（只增不删）、提交记录、命名引用、暂存区、消息锚点、待恢复事务与提交号计数器；目录刷新经 `fs_meta::sync_dir` |
| `src/units/business/versions/detail/walk.rs` | 目录遍历的实现：递归列文件、逐层按名字排序、给了 `.workignore` 规则就整棵剪掉被忽略的子树、按条数上限截断（与 `src/units/business/workspace/detail/walk.rs` 各自一份：跨单元 detail 不可见） |
