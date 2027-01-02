# workspace（工作区）

> 定位：工作区的布局与组装——在哪儿、怎么铺、这一席拿到哪份工作面。
> 效力：规范｜核对：2026-12-29｜依据：`src/units/business/workspace/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；共享区版本化在 [`docs/versions`](../versions/README.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：**工作区台账**（`create` / `ensure` / `ensure_default` / `list` / `remove` / `by_root` / `rename` / `rebind_root` / `root_missing`：记录落在 `data/workspaces/<id>/workspace.yaml`；`id` 是内部存储键，建后不变；无根会话落固定 id `default` 的默认工作区（不按会话名另建）；显示名 `name` 只给人看、允许重名；**一个根只对应一个工作区**，create 与 ensure 都按根复用或拒同根另开；一个工作区可以挂多棵会话树，删工作区只在它下面没有树时允许；`rename` 只换显示名、`rebind_root` 把外部根换绑到新路径、`root_missing` 标记外部根不可达）、按会话树铺局（`ensure_layout` / `discard_layout`）、共享区落文件（上传）、文件视图与用量、根（共享区根 / 工作区根 / 会话树根 / 各 agent 私沙根）与外部根策略。
- 管：**工作面清单的唯一构造点**（`src/units/business/workspace/domain/seats.rs` 的 `seat_benches`）：调用方只交「每席要什么」（agent 名、模块目录、生效权限面、工作台声明链），本单元算出每席的私有根、模块目录、模块私有区与共享区归属，产出 `workbench::api::Benches`；缺私有根就地报「工作区没有给出 agent <名> 的工作面路径」。代理会话与普通会话走同一条路。
- 管：**work 实例的布局**——工作区主 work 在 `.work/`（本分支根目录=共享区，建工作区时由 `solomni-work` 初始化）；每棵树每个 agent 的会话 work 在 `.works/<树>/<agent>/.work`（本分支根目录=私沙，上游=主 work，铺树时初始化并设上游）；消息锚点索引在 `.anchors/<会话>.json`，可续传上传的暂存在 `<工作区>/.uploads/`（每个上传一份 `<id>.json` 元数据与 `<id>.part` 分片文件，完成 / 放弃后清理）。这些路径只由 `topology` 拼，版本语义不在这里。
- 管：**共享区可写性对工作面的事实**：共享工作树会话沿用同一片共享区（`shared_writable`，私有根就是共享根）；工作台策略与自动提交由 `versions` 单元提供，本单元只按会话的 `worktree` 开关算出工作面的 `shared_writable`。**工作区不保存策略**；是否独立工作树在会话创建时一次选定，同一工作区可以混合两类会话。**围栏需求×能力匹配**：`fence_requirement()`（`src/units/business/workbench/domain/policy.rs`，由 `shared_writable` 派生）与执行环境能力位（`Fenced` / `FsScope` / `TargetAcls`）在 `resolve_place` 匹配：独立工作树共享区只读、要求围栏；共享工作树共享区可写、无沙箱与带围栏都能配。
- 管：**共享区归属的求值**（`src/units/business/workspace/domain/scope.rs` 的 `scope_from`）：缺省范围 → 根覆盖 → 逐层收窄 → 额外硬黑名单；会话只在 `SessionMeta.workspace.params` 里存自己那层声明（`edit_of` / `edit_params` 是读写它的唯一入口）。
- 不管：**版本化**——work 实例内的对象、分支、合并、推送、冲突续做、锚点快照与 fork，语义与存储在 [docs/versions](../versions/README.md) 与 [`crates/work`](../../crates/work/README.md)；本单元只回答「在哪儿」并铺出 work 实例布局，不持版本库状态。
- 不管：**建工作**——工作名、通道、guest 与两段事务都在 `session_ops`（`prepare_work` / `commit_work` / `abort_work`），本单元只按已有会话把目录铺出来，不产生会话也不决定工作名；不管模块清单与 `module.yaml`（在 `modules`，本单元只消费它给的模块事实）、不执行工具（`tools`）、不写会话流水（`session`）、不决定谁能用哪些工具（`tools` 的总表与会话能力的段与角色）。

## 入站契约与状态归属

- 入站面：`api::Workspace`——台账 `create`（新建：写记录、铺目录骨架，恒含版本库目录）/ `ensure`（按根身份复用：规范化路径或落点身份 `root_locus` 认出已有工作区就加入，同根另开被拒）/ `ensure_default`（产品内默认工作区：固定 id `default`、内部根，所有无根会话共享；已存在就复用；身份是固定 id，不进 `by_root` 索引）/ `by_root`（按根反查工作区）/ `rename`（只改显示名，id 不动）/ `rebind_root`（外部根换绑：同路径或同 locus 无缝、异身份须显式 confirm、一根一工作区）/ `root_missing`（外部根不可达标记，记录仍在）/ `shared_root`（共享区寻址：外部根 = 根本身、产品内 = `<工作区>/work`，失联如实报错）/ `list`（清点，呈现层的工作区清单按它画）/ `remove`（删：上面还有会话树时拒绝；撤授权、删目录、销台账，**绝不碰外部根**）；记录 `top` / `record`（只给测试装配补台账）；树布局 `ensure_layout`（铺 `trees/<树>/` 与各 agent 私沙）/ `discard_layout`（删一棵会话树的全部树级落点：`trees/<树>/`、`.works/<树>/` 与 `.anchors/<树>.json`；也用于回滚未完成的铺树，共享区与主 work 不动）/ `trees` / `tree_top`（反查树属哪个工作区）/ `roots`；共享区 `is_external` / `shared_lock_path`（跨会话写闸的锁文件路径，锁由 `versions` 取）/ `work_has` / `write_work`（共享区落文件）/ `write_work_from`（把落盘暂存文件流式写进共享区，上传完成用）/ `read_work`（读共享区一个斜杠相对路径：按组件拼、只认普通文件，返回**整份指纹** + 上限内的正文 + 完整大小；不在 = `None`，写法不合法或读不动 = 如实报错，不静默当成没有）/ `files` / `usage`。
- 装配侧另有 `api::seat_benches` / `api::scope_from`（工作面清单与共享区归属的唯一派生点，入参只收每席计划与会话声明链）；`api::ref_roots` 把 `Benches` 转成提示词侧的引用根。
- 状态归属：工作区布局（`data/workspaces/<工作区>/` 下的 `workspace.yaml`、共享区 `work/` 或外部根、主 work `.work/` 与会话 work `.works/` 的目录、会话树 `trees/<树>/<agent>/`、上传暂存 `.uploads/`）由本单元的落盘适配 `FsWorkspace` 持有；主 work 与会话 work 内的对象、提交、单分支头、暂存、冲突重放与锁属于 `solomni-work` 实例；锚点索引 `.anchors/` 的内容属于 `versions`；会话目录（`data/session/<会话>/` 的 `meta.yaml` / `transcript.jsonl` / `children/`）属于 `conversation`。删一棵会话树时，`trees/<树>/`、`.works/<树>/` 与 `.anchors/<树>.json` 三处树级落点由 `discard_layout` 一并回收。工作区布局必须由真实文件系统承载（`Workspace::layout_is_persistent`），内存替身不执行版本操作。
- 工作区记录不保存策略；**是否独立工作树是会话属性**（`SessionMeta.worktree`），会话 meta 只记工作区 id 与自己那层归属参数（`WorkspaceDecl` 的 `params`，不透明 JSON）；本单元不认识会话元信息的形状：参数到生效归属的映射由 `turn` 取好事实后交给 `seat_benches` 与本单元的 `scope_from`。
- 用量统计（`usage`）有短时内存缓存（写路径不做逐写失效），统计时**不跟随**目录链接 / 联接——链接本身按一个文件计，避免重复计数与成环（`src/units/business/workspace/detail/fs_workspace.rs`）。
- **展示读模型**：`WorkspaceService::list` / `top` / `by_root` / `trees` / `is_external` 与 `SessionOps::workspaces` / `workspace_state` 走同一份版本化不可变 `WorkspaceSnapshot`（`src/units/business/workspace/detail/workspace_model.rs`），写操作成功后更新并提升版本、失败不动；`FsWorkspace::list` / `read` / `trees`、`WorkspaceService::list_workspaces` / `tree_top` 仍直接权威读盘，只供建 / 删 / 铺树 / 版本动作前判断，不成为 `/api/state` 的高频展示读；任何会写或依赖当前根的动作（`shared_root`、`write_work*`、`contracts` / `place` / `config` / `rebuild` 等）走 fresh 读；`root_missing` 保留实时目录元数据复核。
- 工作区文件清单与用量**跳过 `.work`**：它是 work 实例 / 会话 work 受控端点的私有目录，不是工作区内容。铺会话树时在沙箱 `.work/bin` 预放端点等待入口（`solomni` / `solomni.cmd`），真实客户端由 `entry::work_endpoint` 随后后台复制；命令在客户端落盘前会等待，不会出现“目录还没铺好”的竞态（`src/units/business/workspace/detail/fs_workspace.rs`、`src/entry/work_endpoint.rs`）。
- 外部根：**外部根是工作区的属性**（`workspace.yaml` 的 `root`），会话不带根——换根等于换 / 改工作区，加进已有工作区时根由那个工作区决定。新建工作区时可以绑产品目录之外的绝对路径；CLI 启动时把**启动目录**当工作区根候选（`ambient` 与 `resolve` 共用一条阶梯，但启动目录不探可写），建会话先按根查复用（`by_root` / `workspace_at`）、命中即加入；未命中先在交互终端里问一次是否信任并创建（默认 N，非交互回退默认工作区），答 y 才以它为外部根新建；判定不过或 `--no-workspace` 关闭时根为空，会话落产品内默认工作区（`ensure_default`，固定 id `default`）并打印原因。Windows 上外部根不能选本机围栏档（工作区授权只对自己拥有的树写 ACE，外部目录不归本产品）。外部根与产品根的互不包含按**落点身份**（卷 + 文件 id）判，同一物理目录的 UNC / 盘符两种写法不会被当成两处；跨会话写闸也用它做键（`src/units/business/workspace/service/roots.rs`、`src/units/business/workspace/detail/fs_workspace.rs`）。`workspace.yaml` 另记 `root_locus`（根的落点身份文本）：同卷移动 / 改名后路径失配但 locus 不变，`ensure` / `by_root` 仍认出旧工作区；跨卷移动 locus 变，按不同根对待。外部根在产品外被改名 / 移动后旧路径失联（`root_missing` 标记，记录与会话绑定不受影响），`rebind_root` 换绑到新路径：同卷移动 locus 不变即无缝，跨卷或换到另一个目录须显式 confirm。「在文件夹显示」经 `shared_root` 寻址后由 `kernel::api::reveal` 拉起宿主文件管理器（fire-and-forget，不看退出码）；失联时如实报错、不拉管理器。绑定外部根的动作要求 `confirm: true`：CLI 的信任门、显式 `workspace create` 与 Web 选目录对话框负责问，agent 不走这条入口。工作区的显式管理命令是 `workspace list|create|delete`（删除有确认门槛）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`exec_model`、`permission`、`prompt`、`workbench`
- 谁在用我：`session_ops`、`turn`、`versions`、`turn_state`、`runtime`、`main`（拼策略表）

## 改动本单元时必须同步

- `src/units/business/turn/turn/service/facts.rs` → 改 `seat_benches` 的入参形状要同步这里的唯一取事实处（`rebuild.rs` 的代理会话同一份计划）。
- `tests/specs/workspace.yaml` → 用例声明的文件清单与用例名。
- `docs/versions/README.md` → 共享区版本化的口径，两页不许各说一半。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |