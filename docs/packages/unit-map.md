# 单元地图 · packages

> 定位：packages（运行包）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/catalog/packages/api.rs`

> 本文是 **packages** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/catalog/packages/api.rs` | 入站面：`Packages` 用例 trait（包库 / 依赖文件夹）、`PackagePlan` / `PlannedPackage` / `Problem` 与执行计划派生的重导出 |
| `src/units/business/catalog/packages/service.rs` | 用例与端口持有者：持 `PackageSource`（R12），交出包库快照与目录 |
| `src/units/business/catalog/packages/ports.rs` | 出站端口：`PackageSource`（扫描 `data/runtimes/` 包清单） |
| `src/units/business/catalog/packages/domain/manifest.rs` | 包契约（package.yaml）校验、去重、系统路径冲突预检与平台分包选择（纯逻辑） |
| `src/units/business/catalog/packages/domain/plan.rs` | 选型诊断、按能力选包、装载顺序、构建期包计划与不可用能力汇总（纯逻辑）；宿主探测经只读端口 `ExecProbe`（适配器 `HostExec`） |
| `src/units/business/catalog/packages/domain/run_plan.rs` | 执行计划派生（纯逻辑）：`ExecPlan` 形状、`plan`（入口问题先于档位）、`plan_summary` / `diagnose_text_for` 的文案、`library_for` / `host_plan_for` / `plan_for_spec`（宿主与客机的选包收口）、`unavailable_modules` |
| `src/units/business/catalog/packages/detail/fs_packages.rs` | `PackageSource` 的磁盘实现：扫描 `data/runtimes/<id>/<version>/package.yaml` 两层布局，拒收旧平铺/目录名不符；`inspect_dir` 供安装暂存包用同一份校验 |
