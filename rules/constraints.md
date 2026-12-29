<!-- docs-template: spec -->
# 路径与代码文档约束
> 定位：始终生效的路径硬约束与代码/文档约束；修改项目前必读。
> 效力：规范｜核对：2026-12-29｜依据：`AGENTS.md`

## 适用与判据
- 任何修改项目的任务开工前必读本文（`rules/change.md`）。
- 路径与代码文档约束以本文为准（`rules/constraints.md`）。

## 一、路径硬约束
- 项目内路径必须以仓库根为基准，用相对路径；禁止盘符、用户目录等机器绝对路径（`AGENTS.md`）。
- 代码必须用路径组件拼接（如 `root.join(".home").join("providers.yaml")`），不得把 `/` 或 `\` 写进字符串再拼路径（`AGENTS.md`）。
- 仓库内文件引用写 `README.md`、`modules/<id>/module.yaml` 等相对形式（`AGENTS.md`）。
- 依赖、工具链、配置默认收敛在项目目录内；确需项目外目录时先说明原因并获同意（`AGENTS.md`）。
- 临时材料（讨论稿、探针脚本、日志）一律放仓库根 `.tmp/`——`.gitignore` 已忽略、用完即删；不得散落到根目录或已跟踪目录（`.gitignore`）。
- 例外：`.gitignore` 行首 `/` 和 `**/` 的 Git 语义；URL 路径；以产品根为锚、可整体迁移的 `.home/` 与模块 `userdata/`（`AGENTS.md`）。

## 二、代码与文档约束
- 遵守 DIP，高内聚低耦合，按业务功能垂直切分；业务之间通过 API 契约协作，不依赖其它业务内部实现（`docs/architecture/boundaries.md`）。
- 任意行为与实现必须通过 `rules/testing.md` 规定的适用测试；不可测试的行为记为设计或测试缺口（`rules/testing.md`）。
- 注释只描述当前功能、约束和联动模块；文件头与行内注释按 `docs/architecture/comments.md` 的注释契约写（格式由 T0 判，内容卫生另报）（`docs/architecture/comments.md`）。
- 长期文档只写当前状态，不写过程、旧实现复盘或变更历史；历史归 Git、PR、issue、CI（`AGENTS.md`）。<!-- hygiene-ignore -->
- 根门户只做路由，细则在 `docs/`；一个事实只有一处权威；改文档必须同次同步相关门户、引用与机器比对段（`docs/conventions.md`）。
- 术语以 `docs/conventions.md` 为唯一口径；常用：agent、模块、单元、能力、共享区、转录（`docs/conventions.md`）。
- 引用用仓库相对路径 + 文件/标题，不写深层节号；不生产没有约束、行为或使用价值的文档（`docs/conventions.md`）。

## 检查
- 路径与机器绝对路径 → 结构审查（`tests/gates/structure/root-entries.js`）。
- 注释契约 → `tests/gates/structure/comments.js`。
- 文档同步与术语 → `node run-tests.js --docs`。

## 路由
- 修改类受理：[change.md](change.md)
- 注释契约：[../docs/architecture/comments.md](../docs/architecture/comments.md)
- 文档约定：[../docs/conventions.md](../docs/conventions.md)
- 常驻硬约束：[../AGENTS.md](../AGENTS.md)