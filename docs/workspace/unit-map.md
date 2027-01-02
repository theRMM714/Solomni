# 单元地图 · workspace

> 定位：workspace（工作区）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/workspace/api.rs`

> 本文是 **workspace** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/workspace/api.rs` | 入站面：`Workspace`（建 / 加入 / 清点 / 删 / 改名 / 换根工作区，外部根失联 `root_missing`，记录与共享区寻址（`shared_root`），布局是否真实承载文件系统 `layout_is_persistent`，会话树布局 `ensure_layout` / `discard_layout` / `trees` / `tree_top`，跨会话写闸路径，共享区落文件）、入参 `WorkspaceSpec`（`name` 为可选显示名）/ `PlaceCtx`、按根反查 `by_root`、产品默认工作区 `ensure_default`（固定 id `DEFAULT_WORKSPACE_ID`）、实体与布局转出（`WorkspaceTop` / `topology`）、组装入口 `seat_benches`、共享区归属 `scope_from` / `edit_of` / `edit_params`、`ref_roots`、外部工作区根策略（`product_root` / `policy` / `resolve` / `ambient` / `recheck`）；工作区不保存策略，工具面、版本化能力与自动提交不在这一面（在 `workbench::api` 与 `versions::api`） |
| `src/units/business/workspace/service.rs` | 门面：`WorkspaceStore` 端口只在这里（R12）；`WorkspaceService` 只做「在哪儿」的转发——台账、记录、会话树布局、文件视图、用量、外部根判定、跨会话写闸路径、共享区落文件；策略表不进字段（建工作区由调用方传） |
| `src/units/business/workspace/service/ops.rs` | 台账用例的实现：建 / 加入 / 清点 / 删一个工作区——**一根一工作区**（create 拒同根另开、ensure 与 `by_root` 按规范化路径 + `root_locus` 认出复用）、内部键 id 取根目录 basename 或人给名并静默 `dedup_suffix`（保留 `default` 不被用户同名占用）、默认工作区 `ensure_default_workspace`（固定 id `default`、内部根，已存在就复用）、显示名经 `validate_label`（允许重名）、外部根经 `roots::resolve` 解析并记 `root_locus`、改名只换显示名（id 与会话绑定不动）、换根 `rebind_root`（同路径或同 locus 无缝、异身份须显式 confirm、拒已被占的根与产品内工作区）、写记录、铺目录骨架（恒铺版本库目录）、删除前「还有会话树」守卫；删工作区只撤自己的目录与记录，不碰外部根 |
| `src/units/business/workspace/service/roots.rs` | 外部工作区根的策略：按执行侧（host / guest）判网络路径 / 共享根 / 文件系统根 / UTF-8 与产品根的互包含（文本 + 落点身份），并做目录与可写探测；创建走 `resolve`，CLI 启动目录走 `ambient`（同一条阶梯、不探可写），加载复检走 `recheck`，三种用法共用同一份 `policy` 与 `check_bounds` |
| `src/units/business/workspace/service/facade.rs` | `Workspace` 的唯一 trait 实现：全部用例直接委托 `WorkspaceStore`（Rust 不允许 trait impl 分块） |
| `src/units/business/workspace/ports.rs` | 出站端口：`WorkspaceStore`（布局是否真实持久 `persistent`、工作区记录、目录布局与会话树、外部根判定与失联判定、共享根寻址（`shared_root`）、文件清单与用量、跨会话写闸路径、共享区落文件） |
| `src/units/business/workspace/detail/workspace_model.rs` | 展示读模型：版本化不可变 `WorkspaceSnapshot`（top / trees / root_missing / damaged）、单飞对账与 watcher 窄过滤（只认 `workspace.yaml` 与 `trees` 相关变化）；写成功后增量更新并升版本，失败不动；不缓存文件清单 / 用量等按需大 IO |
| `src/units/business/workspace/domain/entity.rs` | 工作区实体的形状 `WorkspaceTop`（`workspace.yaml` 的唯一形状）：内部存储键 `id`（`data/workspaces/` 下目录名，建后不变）、显示名 `name`（只给人看、允许重名）、外部根 `root` 与落点身份 `root_locus`、创建时刻；会话 meta 只按 `id` 引用它 |
| `src/units/business/workspace/domain/topology.rs` | 一个工作区目录的内部布局，路径只在这里拼：`workspace.yaml`、`work/`（产品内共享区）、`.work/`（主 work 实例）、`.works/<树>/<agent>/.work`（会话 work 实例）、`.uploads/`（可续传上传暂存）、`.anchors/`（锚点索引）、`trees/<树>/<agent>/`，以及外部根生效时的共享区落点 |
| `src/units/business/workspace/domain/seats.rs` | 工作面清单的唯一构造点 `seat_benches`：每席计划（agent 名 / 模块目录 / 生效权限面 / 工作台声明链 / 共享区可不可写）→ 私有根、模块目录、模块私有区与共享区归属，产出 `workbench::api::Benches`；策略声明共享区可写（不版本化）时私有根就是共享根（单树直写）；缺私有根当场点名报错 |
| `src/units/business/workspace/domain/scope.rs` | 策略参数的唯一解释处：`edit_of`（参数 → 一层覆盖）/ `edit_params`（反向）/ `scope_from`（缺省范围 → 根覆盖 → 逐层收窄 → 额外硬黑名单，链为空报错）；归属规则与值类型在 `permission` 的 `shared_scope` |
| `src/units/business/workspace/detail/fs_workspace.rs` | `WorkspaceStore` 的落盘实现：`data/workspaces/<工作区>/` 下的 `workspace.yaml`、`work/` 或外部根共享区、主 work `.work/`、会话 work `.works/<树>/<agent>/.work` 与 `trees/<树>/<agent>/` 沙箱；建工作区时经 `solomni-work` 初始化主 work，铺会话树时初始化每个 agent 的会话 work 并设上游=主 work，同时在沙箱 `.work/bin` 预放会话 work 端点的等待入口（真实客户端由 `entry` 后台复制）；记录按 `workspace.yaml` 读写，外部根失联（`root_missing`）与共享根寻址（`shared_root`）同按目录元数据可达性判（失联如实报错，记录与绑定仍在），树名在全部工作区里唯一；跨会话写闸的锁文件路径按落点身份做键（锁本身由调用方取）；铺树与撤树经同一份布局；`discard_layout` 删 `trees/<树>`、`.works/<树>` 与 `.anchors/<树>.json` 并回报未删掉的说明；用量统计带 2 秒内存缓存且不跟随目录链接 |
| `src/units/business/workspace/detail/walk.rs` | 目录遍历的实现：递归列文件、逐层按名字排序、始终跳过 `.work`（work 实例 / 端点私有目录）、给了 `.workignore` 规则就整棵剪掉被忽略的子树、按条数上限截断；`fs_workspace` 的清单用它（版本库遍历由 `solomni-work` 自己的实现承担） |