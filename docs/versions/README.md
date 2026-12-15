# versions（版本化工作区）

> 定位：共享区版本化——提交记录、会话分支、消息锚点与 fork、`work_*` 用例与工具处理器。
> 效力：规范｜核对：2026-11-27｜依据：`src/units/business/versions/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；目录在哪儿问 [`docs/workspace`](../workspace/README.md)；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)，测试规范见 [TESTING.md](../../TESTING.md)。

## 管什么 / 不管什么

- 管：**共享区版本化**——内容寻址的提交记录、主线与会话分支、推送时的文件级三方合并与冲突手解、消息锚点与 fork、过滤名单的维护；提交记录与内容对象只增不删。
- 管：**版本工具**的处理器与回执（双 face：用户经命令面、agent 经 `open_commands` 进入工具面后调用，同一份用例与回执）：写版本组 `work_add` / `work_commit` / `work_push` / `work_ignore` / `work_pull` / `work_sync` / `work_restore`（需 `shared-write`），只读版本组 `work_status` / `work_log` / `work_show` / `work_diff`；`WorkHandler` 认领全部 `work_*`，回执文本由 `src/units/business/versions/domain/work_tools.rs` 渲染；`work_handlers` 按策略给出的工具名单现取执行者，是否挂处理器由工作树类型与能力组决定。人的入口经 `work` 单元解析会话上下文（`versioned_work_root` + 名单首个 agent），写动作在整棵工作树生成中拒绝。
- 管：**回合边界的版本动作**——只有 `SharedDriver`（共享工作树：工具写入与工具批次后调 `work_auto_commit` 直接记入主线）；独立工作树没有回合驱动，提交由 agent 显式 `work_add` / `work_commit`；写门禁、过期读取与约定文档判定不在本单元，见 [`context`](../context/README.md)。
- 管：**独立工作树的工作台策略 `versioned`**（`src/units/business/versions/service/policies.rs`）：能力位 `versions`、共享区只读、围栏需求 `required=true`（只能配带围栏的执行环境）；为 `work_clone`（内置快照工具，处理器在 `tools` 单元）与只读版本组（`VERSION_READ_TOOLS`）挂执行者，带 `shared-write` 能力组时整组追加写版本组（`SHARED_TOOLS`）的执行者。它不决定工具面——工具是否可见由 `open_commands` 决定。会话按 `SessionMeta.worktree` 取它，工作区不保存策略。
- 管：**共享工作树的工作台策略 `plain`**（`src/units/business/versions/service/policies.rs`）：能力位为空、共享区可写、没有版本驱动；工具写入与工具批次后由 `SharedDriver` 自动提交 main。工具面同样由 `open_commands` 决定。会话按 `SessionMeta.worktree` 取它；同一工作区可混合两类会话。
- 不管：**目录在哪儿**——布局、沙箱、根、外部绑定投影全在 `workspace`；本单元只经 `api::Workspace` 问「共享区根 / 会话树根 / 各 agent 私沙根」与「这会话是不是外部工作区、锁文件放哪」。
- 不管：建工作（`work`）、模块清单（`modules`）、工具面归属与授权（`tools` / `agentloop` 的流程段与角色）、会话流水（`session`）。

## 入站契约与状态归属

- 入站面：`api::Versions`（版本化用例全集）、`api::WorkHandler` / `api::work_handlers(&Arc<dyn Versions>, &Sandbox, &[String])`（工作台策略 `plan` 时按它选定的版本工具名单现取执行者），以及共享 DTO（`Change` / `CommitDetail` / `ChangeView` / `CommitFileView` / `WorkLog` / `WorkStatus` / `DiffRequest` / `DiffReport` / `PullRequest` / `PullReport` / `SyncReport` / `RestoreReport` 等；读事实与门禁形状在 `workbench` / `context`）。
- 出站端口：`api` 之外的 `ports::WorkStore`（版本库落盘的流式原语、内容寻址对象、提交记录、命名引用、暂存区、消息锚点、待恢复事务、提交号、跨进程锁）**只由 `service.rs` 持有**（R12）；布局侧经 `workspace::api::Workspace`。
- 状态归属：提交记录、暂存区、待恢复事务、消息锚点、提交号与跨进程锁由本单元持有；消息锚点把当前可见工作副本拍成提交并保存暂存区（`work_anchor_lines`，本轮每条新消息行共用一次快照），不移动分支；提交记录与内容对象只增不删（没有 GC，旧提交可被消息锚点继续引用）；「目录在哪」与「外部根是谁」由 `workspace` 持有；会话与沙箱清单由调用方传入。
- **线与提交**：独立工作树没有自动提交（写工具只写沙箱，提交由 agent 显式 `work_add` / `work_commit`）；首次 `work_add` 时若会话分支为空，会以当前 `main` 为起点建分支 `refs/heads/<session>`，并在空沙箱里检出 `main` 的树；`work_add` 把工作副本的路径放进会话暂存区（文件按当前内容，不存在 = 暂存删除）；`work_commit` 只把暂存区相对会话分支头的差异落进 `refs/heads/<session>`（父链在自己的线上，本地提交不做别人基线的准入）；`work_push` 才把会话分支的每条提交逐条 rebase 到当前 `main`（base = 提交父树、mine = 该提交树、theirs = 当前重放头），全部重放成功就快进 `refs/main` 到分支头并物化共享区；冲突时 main 与会话分支都不动，工作副本切到当前冲突提交的合并态，按冲突路径 `work_add` 后继续。净改动为零时如实回执空推送。冲突期间暂存区记下当前冲突提交要重放的剩余提交与按原始提交号携带的手解（`Stage.rebase`），非冲突路径有未提交暂存则拒绝推送；已解决的冲突提交会重放，然后继续后续提交。解决期间 main 前进按冲突文件判失效：冲突文件未被主线改动就携带手解从新主线头重放整条分支链（不能接旧前缀续推，那会回滚主线在解决期间的新内容）；冲突文件被主线改动才作废手解，回执点名主线改动路径与受影响的冲突文件。`work_pull_branch` 把同一套重放用在**不发布**的拉取上：只移动会话分支引用、暂存基线与沙箱未改路径，main 与共享区不动；冲突复用同一暂停态，续做走 `work_add` → `work_push`。`work_sync` 把共享区磁盘与 head 的差异采纳成一条 author=external 的主线提交（与自动提交同一条写入路径），解除外部改动对推送的拒绝。`work_restore` 按路径把沙箱内容恢复成分支头那一版（只动沙箱）。所以独立工作树的「共享区当前内容」只由 `work_push_branch` 决定；共享工作树由 `work_auto_commit` 在工具写入/批次后直接把共享区差异记成主线提交。
- **推送冲突与校验**：冲突时工作副本拿到 diff3 风格标记（main / base / session），沙箱 `.clone/.conflicts/<session>/` 保存 base/main/mine 原始副本（二进制或超过 256 KiB 只存副本）；`work_add` 续推会拒绝仍含冲突标记的文件，并校验解决结果没有丢掉主线相对 base 的改动，失败时逐条列出缺失内容，确需放弃主线内容要走 `work_push` 的显式 `accept_main_loss`。通过校验后直接快进主线，不引入额外的复核等待态。
- **通用资产契约**：共享区里的一切都是**字节资产**，文本 / 图片 / 视频 / 二进制没有存储语义上的区别：每份资产以全文 SHA-256 为 `hash`、全文字节数为 `size`，文本 / 二进制只是**呈现判定**；提交详情与文件预览带 `media_type`，`FileVersion` 带 `text` / `truncated` / `too_large`；文本预览最多 `VERSION_TEXT_LIMIT`（16 KiB），已知媒体扩展名不读内容、不给文本；任一方 `truncated` 或 `too_large` 时回执要明确警告「预览不完整」并指引用 `read` 读全文；单文件进共享区上限 `MAX_ASSET_BYTES`（64 MiB），超限**整次拒绝**并点名路径、大小、上限（`src/units/business/versions/api.rs`、`src/units/business/versions/domain/asset.rs`）。
- **内容 IO 一律分块流式**（`WorkStore` 的 `stat_under` / `scan_under` / `stat_object` / `scan_object` / `ingest_under` / `copy_object_to_under`）：commit 边读边算指纹边写对象，消息锚点与 fork 检出也走流式复制（`src/units/business/versions/detail/fs_workstore.rs`）。
- **写事务与恢复**：提交 / 推送 / 同步 / 物化先写 `.work/` 的 `pending.json`，再改主副本、提交记录、head 与基线；任一步失败由下一次操作幂等重放。元数据与对象用同目录临时文件 + rename；`.work/next-id` 只增不复用；`.work/lock` 是跨进程写闸（`src/units/business/versions/service.rs`）。
- **外部工作区**：工作区磁盘是外部内容的真相——外部根首次导入把现有文件记成初始提交；物化只删**当前 head 树里目标树没有**的路径，未跟踪文件永不自动删。多个会话绑同一外部根时共用一个工作区写锁（锁文件路径问 `workspace`，锁在这里取）。
- **过滤名单只有一份**：版本库目录里的 `.workignore`（语法同 `.gitignore`）。**内容面**（首次导入、`work_add` / `work_commit` 的文件夹展开）与**检索面**（内置 `grep` 的默认剪枝）都按这一份名单判「哪些路径算工作区内容」；`.gitignore` 只参与检索面。显式点名单个文件仍然生效（同 `git add -f`），已跟踪文件不会因新规则消失；list / add / remove 是唯一维护入口（`src/units/business/versions/service/ignore.rs`、`src/units/business/workbench/domain/filter.rs`）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`workspace`（只问「在哪儿」：根、外部根、写闸路径）
- 谁在用我：`main`（拼策略表）、`work`、`lifecycle`、`system`、`provision`、`maintenance`；引擎侧只经 `workbench::api::BenchDriver` 拿到驱动，不直接依赖本单元

## 改动本单元时必须同步

- `docs/workspace/README.md` → 版本化口径搬走后两页不许各说一半；「目录在哪」的判据只写在 workspace。
- `tests/specs/versions.yaml` → 用例声明的文件清单与用例名（版本化搬来时一并搬）。
- `docs/tools/tools-and-roles.md` → `work_*` 工具的回执与授权口径变了要同步（处理器由 `versioned` 策略的 `SHARED_TOOLS` 决定，工具可见性由 `open_commands` 决定，工具面不硬编码）。
- `docs/workbench/README.md` → 策略契约（`BenchPolicy` / `BenchDriver`）变了要同步。
- `docs/workspace/README.md` → 工作区不保存策略；`plain` 只是共享工作树会话的工作台策略。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
