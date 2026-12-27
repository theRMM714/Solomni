# versions（版本化工作区）

> 定位：产品侧版本化适配——把工作区/会话/沙箱映射到 `work` 一级资源，并暴露 `work_*` 工具与视图。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/versions/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；目录在哪儿问 [`docs/workspace`](../workspace/README.md)；版本控制语义在 [`crates/work/README.md`](../../crates/work/README.md)；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)，测试规范见 [TESTING.md](../../TESTING.md)。

## 管什么 / 不管什么

- 管：**产品适配**——`VersionService` 持 `Workspace` 与 `solomni-work::WorkService`，把旧入站面的 `(work 树, agent, session)` 翻成 work 实例：
  - 主 work：实例目录 = 工作区 `.work`，本分支根目录 = 共享区（产品内 `work/` 或外部根）；`work_import_root` / `work_sync` / `work_auto_commit` / `work_commit_user_file` 都落在主 work。
  - 会话 work：实例目录 = `.works/<树>/<agent>/.work`，本分支根目录 = 该 agent 私有沙箱；上游 = 工作区主 work。首次使用时自动拉取上游当前头。`work_add` / `work_commit` / `work_push` / `work_push_squash` / `work_pull` / `work_status` / `work_diff` / `work_restore` 都落在会话 work。
  - 消息锚点与 fork：锚点用 crate 的 `snapshot` 把会话工作树拍成不移动 head 的提交，索引落工作区 `.anchors/<session>.json`；fork 用 `fork_from` 从锚点提交派生新树的新 work。
- 管：**版本工具**的处理器与回执：`work_add` / `work_commit` / `work_push` / `work_push_squash` / `work_ignore` / `work_pull` / `work_sync` / `work_restore` 与只读组 `work_status` / `work_log` / `work_show` / `work_diff`。工具名与回执文本由 `src/units/business/versions/domain/work_tools.rs` 渲染；是否进面由会话模式工具组与工作台策略的 `tools()` 决定，不硬编码工具面。用户动作 `work_history_targets` / `work_history_page` / `work_history_squash` 不在 agent 工具组里；通用 `work history squash` 受控 `ScopedBackend` 也拒绝它。
- 管：**工作台策略**：`versioned`（独立工作树：共享区只读、围栏需求必填，给版本工具挂执行者）与 `plain`（共享工作树：共享区可写，`SharedDriver::after_batch` 在工具批次结束后自动提交主 work）。
- 管：**锚点索引与按工作树历史**：产品侧按工作区保存会话锚点；`work_log` 只读主线；`work_history_targets` 列当前会话树可选工作树（主线 + 各 agent work）；`work_history_page` 只读所选那一棵 work，`view` 也绑定目标。历史页在新建视图时取一次单 work 快照并缓存轻量条目，之后按 `page` / `page_size` / `view` 返回稳定页并带 `total_pages`，不把主线与各会话 work 合并在一起。`work_show` 按提交号跨候选 work 找这条提交的详情（同号提交详情相同）。
- 不管：**版本控制语义与存储**——配置、对象库、提交、三方合并、冲突暂停与续做、上游同步都在 [`crates/work`](../../crates/work/README.md)；本单元不再嵌自己的版本库。
- 不管：**目录在哪儿**——布局、沙箱、外部根绑定在 `workspace`；本单元只问根并写产品侧 `.works` / `.anchors`。

## 入站契约与状态归属

- 入站面：`api::Versions`（产品版本用例全集）与共享 DTO（`api.rs` / `src/units/business/versions/domain/types.rs`）；`WorkHandler` / `work_handlers`、`versioned_policy` / `shared_policy`。
- **JSON 提交号**：`work_*` 动作回执、前端与 `solomni work --json` 里的提交号统一是十进制字符串（`solomni_work::api::commit_id`），入站提交号也只收十进制字符串；内部仍用 `u64`，避免 JavaScript 在 2^53 以上丢精度。
- 出站依赖：`solomni_work::WorkService`（`Backend` 契约的实现由组合根注入，生产是本地后端，状态目录收在产品 `data/.work-state`）；`workspace::api::Workspace`（根与布局）。
- 状态归属：版本库状态（对象、提交、暂存、冲突续做、上游）归 work 实例；主 work 归工作区（`.work`），每个会话树每个 agent 一份会话 work（`.works/<树>/<agent>/.work`）。产品侧只额外持有消息锚点索引（工作区 `.anchors/`），由本单元读写；删顶层会话树时，该树的 `.works/<树>` 与 `.anchors/<树>.json` 随 `Workspace::discard_layout` 一并回收。工作区布局必须由真实文件系统承载（`Workspace::layout_is_persistent`）；内存替身不执行版本操作。
- **共享工作树**：工具批次（`shell` / 模块工具 / `solomni filetools`）写共享区后，`SharedDriver::after_batch` 调 `work_auto_commit` 把改动并成主 work 提交；工具面不发版本读写组。共享区的提交历史仍可在 Web / 动作面只读查看（`work_log` / `work_show`）；版本写动作（`work_add` / `work_commit` / `work_push` / `work_sync` / `work_restore` / `work_ignore` / `work_pull`）继续按 plain 拒绝。
- **大资产**：主 work / 会话 work 的对象库按资产引用存（`b:` 单对象，`m:` 分块清单，见 [`crates/work`](../../crates/work/README.md)）；单文件上限 16 GiB，超过 64 MiB 走 8 MiB 分块。用户投喂经 `work_commit_user_file` 从落盘文件流式写共享区并做 user 提交；上传由 session_ops 的可续传分片协议推进，暂存在工作区 `.uploads/`。
- **独立工作树**：首用时把上游（主 work）当前树拉到会话 work 与其沙箱；`work_add` 暂存、`work_commit` 提交到会话 work 的本地分支、`work_push` 把同步基线之后的本地提交逐个重放到主 work 并更新共享区；`work_pull` 把上游变化重放到会话 work 而不发布。**同步基线**是会话 work 自己保存的上次对齐提交，不靠找上游共同祖先；因此用户在主 work 上重建历史不需要先处理会话 work。`work_push_squash` 把基线之后的净改动一次三方合并成主 work 一个新提交，然后让两边 HEAD、工作树与可见历史完全相同并清掉旧本地提交；冲突时主线不动、报冲突路径。冲突时 crate 写冲突标记与重放状态（`crates/work/src/local.rs`），解决后用 `work_add` 暂存冲突路径再重试。
- **用户重建历史**：工作区菜单“重建历史…”调用 `work_history_squash`，对主 work 当前 HEAD 的整条连续历史做 `history squash --all`。它不改工作树、不改会话 work 的同步基线；重建后主线 work 只剩新的一条，旧主线提交被替换、之后旧页码视图失效。会话 work 的旧链仍归它自己的 work 历史页，不再混进主线页。
- **过滤名单**：每份 work 实例有自己的 `.workignore`；`work_ignore` 读写主 work 并同步到已存在的会话 work，新会话 work 创建时继承主 work 当前名单。播种名单位于 [filter.rs](../../src/units/business/workbench/domain/filter.rs) 与 [rules.rs](../../crates/work/src/rules.rs)：VCS 元数据、依赖/构建缓存、clone scratch，以及运行期 HOME/工具缓存/临时材料（`AppData`、`npm-cache`、`node-compile-cache`、`.tmp`、`.solomni` 等）——它们不进工作区内容，也不触发自动提交。语法与发现语义在 `solomni-work`。
- **工作树快照**：`solomni work clone [--label <名>] [--paths <路径>…] [--clean]` 由 `work_cli_clone` 经 `work_cli_handler` 调用 `crates/work/src/clone.rs` 的 clone 功能（命令声明在 `commands.yaml`），把 upstream 的当前工作树（含未跟踪依赖与点文件，不剪 `.workignore`）忠实拷进当前 work 的 `.clone/<label>`；全量上界估算后要留 15% 磁盘余量，`--clean` 永久删该副本，不写提交 / refs。
- **独立 work CLI 的命令层**：`solomni work <子命令>` 的 17 条命令声明在 `src/units/business/versions/commands.yaml`（`work_cli_*`），由 `presentation/cli.rs::work_cli_dispatch` 在取根前按统一 Op 解析；执行层 `src/units/business/versions/work_cli.rs` 调 `solomni_work::WorkService`，`solomni-work` crate 不再自带 CLI / `cli_schema`。
- 会话 work 的 `.workconfig` 指向主 work 作为上游；产品内核的会话 work CLI 经**受控端点**执行：`src/entry/work_endpoint.rs` 为每个版本化会话树/agent 沙箱启动端点（沙箱 HOME 下 `.work` 里的 `endpoint.json` + Unix socket / Windows 命名管道 + `.work` 里的 `endpoint-mailbox`，token 按沙箱隔离）；`solomni work` 无 `--home` 时自动把命令交给宿主，由 `VersionService::work_cli` 的 `ScopedBackend` 按该席共享区归属收口，并拒绝 `--home`、`init`、改上游与无路径整树同步。铺会话树时在沙箱 `.work/bin` 先放等待入口，真实客户端由 entry 后台复制；文件清单与用量跳过 `.work`。沙箱围栏仍阻止 agent 直接改主 work。
- 虚拟机 guest 内没有宿主核心：宿主把按 commands 声明选编的 Linux `solomni-mini`（`node build-guest-cli.js` 只是开发入口；正常流程是产品启动时只读检查并在 设置 → 安装与更新 或 `solomni system update --yes` 确认后，把已校验的发布产物装到 `data/.vm/guest-cli/solomni`）复制到沙箱 `.work/bin/solomni-linux`，guest helper 每次起 guest 时经 QGA 上传到 `/opt/solomni/bin/solomni`（`solomni-mini` 软链同指它），端点走共享目录邮箱；`solomni work …` 仍按同一 Op 合同转发，`filetools …` 则在 guest 内本地执行；没有该产物时 guest 内本地 CLI 不可用，宿主侧端点不受影响。
- 版本资源的一级 CLI 是 `solomni work <动词>`（17 条 `work_cli_*` 声明在 `commands.yaml`，由 `work_cli_dispatch` 根前适配）。`work_*` 是同一资源在会话 tool 面的操作，shell-only 时投影为同一个 `solomni work <动词>` 路径；`try_remote` 仍按端点配置判断走本地 WorkService 还是会话端点。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`workspace`、`workbench`（`Bench` / `BatchDone` / 策略形状）、`exec_model`、`permission`；crate 依赖 `solomni-work`。
- 谁在用我：`session_ops`、`runtime`，以及组合根与呈现层（策略表装配）。
- **不向外暴露版本库存储类型**：`api` 不再导出 `WorkStore` / `FsWorkStore` / `Commit` 等实现形状。

## 改动本单元时必须同步

- `docs/workspace/README.md` → 会话 work 与锚点目录、主 work 初始化的布局口径。
- `docs/session/session-model.md` / `PRODUCT.md` → 版本化的用户口径与工具面。
- `tests/specs/versions.yaml` → 用例声明的文件清单与用例名。
- `docs/tools/tools-and-roles.md` → `work_*` 工具回执与授权口径。
- `crates/work/README.md` → 版本控制语义 / CLI / 后端契约变更。
- `docs/workflow/single-agent.md` 与 `各单元的 commands.yaml` → `session work` 已移除，`solomni work` 是独立资源。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
