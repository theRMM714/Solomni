<!-- docs-template: spec -->
# Git 与 CI
> 定位：分支、提交、PR 与 CI 的工作方法；main 保护、任务分支命名、中文约定式提交。
> 效力：规范｜核对：2026-12-29｜依据：`AGENTS.md`

## 适用与判据
- 一切修改类任务的分支、提交与 PR 操作以本文为准（`rules/git.md`）。
- 受理流程与闸门见 [change.md](change.md)（`rules/change.md`）。

## 一、分支与 PR
- `main` 是唯一长期分支，有保护：不得直接提交、不得 push；一切经任务分支 + PR，合并由用户进行（`AGENTS.md`）。
- 任务分支必须从最新 `main` 切；分支名用 `task/<简述>`，`<简述>` 只用 ASCII 小写字母、数字与 `-`（提交信息仍用中文）；合并后删除（`AGENTS.md`）。
- 提交前必须检查 `.gitignore`，用 `git status` 确认没有意外跟踪文件或无关修改；不得覆盖、删除或提交用户已有且不属于本次范围的修改（`AGENTS.md`）。
- agent 不得自行 Ready、不得自行合并（`AGENTS.md`）。
- CI 触发、报告读取与判定见 [../docs/testing/execution-ci.md](../docs/testing/execution-ci.md)（`docs/testing/execution-ci.md`）。

## 二、提交信息格式
- 使用中文 commit message，采用约定式提交（Conventional Commits）的中文版（`AGENTS.md`）：
```text
<类型>(<范围>): <简要描述>

<详细说明（可选）>

<关联信息（可选）>
```

## 三、类型对照
- 类型按上表选取，范围用业务名（`AGENTS.md`）。

| 类型 | 含义 | 示例 |
| --- | --- | --- |
| feat | 新功能 | feat(用户): 新增手机号登录功能 |
| fix | 修复 Bug | fix(支付): 修复微信支付回调重复处理的问题 |
| docs | 文档变更 | docs: 更新 API 接口文档 |
| style | 代码格式 | style: 统一缩进为 2 个空格 |
| refactor | 重构 | refactor(订单): 拆分订单服务，提取公共逻辑 |
| perf | 性能优化 | perf(列表): 虚拟滚动优化长列表渲染性能 |
| test | 测试 | test(auth): 补充登录模块单元测试 |
| chore | 构建/工具 | chore: 升级 Node.js 至 v20 |

## 检查
- main 保护与分支命名 → 评审判断 + GitHub rulesets（`gh api repos/<owner>/<repo>/rulesets`）。
- CI 触发与判定 → `docs/testing/execution-ci.md`。

## 路由
- 修改类受理：[change.md](change.md)
- CI 细则：[../docs/testing/execution-ci.md](../docs/testing/execution-ci.md)
- 常驻硬约束：[../AGENTS.md](../AGENTS.md)