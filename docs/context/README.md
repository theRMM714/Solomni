<!-- docs-template: unit -->
# context（上下文管理）
> 定位：上下文判定与护栏——读事实的过期判定、先读后写门禁、约定文档变化；只看当前工作树内容，不依赖版本库。
> 效力：规范｜核对：2026-12-15｜依据：`src/units/business/context/api.rs`

## 管什么 / 不管什么

- 管：读事实的过期判定（SameVersion / Shifted / Changed）、写入门禁（按观察事实判未读/过期/未读全文）、约定文档变化判定与摘要。
- 管：`Context` / `ContextHooks` 端口与 `ContextRoots`（共享工作树 / 私有工作树根）；`SessionWriteGate` 是当前实现。
- 不管：版本库、提交、分支、对齐（在 `versions`）；工具落盘、参数校验（在 `tools`）；消息发送、压缩与转录（在 `agentloop` / `conversation`）。

## 入站契约与状态归属

- 入站面：`api::Context`（按会话工作树根造视图）、`api::ContextHooks`（`gate` / `stale_reads` / `doc_state`）、`api::ReadVerdict`、`api::DocState`；共享事实形状与门禁形状由 `workbench::api` 提供。
- 出站端口：`ports::ContentReader`（当前进度 `FileContent`）。组合根注入 `detail::content::FsContentReader`；测试用内存盘或内存工作区替身。
- 状态归属：本单元不持久化状态；读台账与观察事实随转录由 `tools` / `agentloop` 保存，过期只是按当前内容派生的结论。
- **判定只看当前工作树**：读事实对照读发生时所在的工作树根，写入门禁只比对批前观察与即将被覆盖的当前版本；不读取版本库历史对象。
- **写入门禁不看 tracked**：已存在的文件一律要求当前版本的观察，新文件不拦；拒绝时按路径与错误码记 `warn` 审计（不含文件正文），门禁不持有版本库锁（`src/units/business/context/service.rs`）。
- **行窗口按内容指纹**：读事实保存读到的那段行窗口摘要，版本变化后凭摘要判断原文是否还在，不依赖旧版本正文。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`workbench`（门禁形状、读事实与观察事实）与 `kernel`（内容指纹）。
- 谁在用我：`agentloop`（发送视图的过期替换、约定文档同步）、`tools` / `engine`（写入门禁）；组合根 `entry` 注入实现。

## 改动本单元时必须同步

- `docs/workbench/README.md` → 门禁与读事实的归属说明。
- `docs/session/session-model.md` → 写门禁、过期占位符、约定文档的判定口径。
- `docs/versions/README.md` → 删除版本库实现读事实/门禁/过期判定的描述。
- `tests/specs/context.yaml` → 行为用例与模块路径。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
