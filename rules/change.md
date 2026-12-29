<!-- docs-template: spec -->
# 修改类任务受理
> 定位：任务与非低级 bug 等修改类请求的受理流程：方案→闸门1→分支与 Draft PR→实施→闸门2；含共同约定。
> 效力：规范｜核对：2026-12-29｜依据：`AGENTS.md`

## 适用与判据
- 请求经 [triage.md](triage.md) 判为任务、低级 bug、非低级 bug 或不确定时按本文受理（`rules/change.md`）。
- 低级 bug 免方案审批，但仍必须先建 Draft PR 再修（`rules/triage.md`）。

## 一、受理步骤
- 选择工作流：单 agent 串行完成调查、方案、实施与收口；多 agent 并行，一个 Lead 汇总、集成并对最终结果负责。按任务初选，执行中可切换，切换写进 PR；选定后读 [../docs/workflow/single-agent.md](../docs/workflow/single-agent.md) 或 [../docs/workflow/multi-agent.md](../docs/workflow/multi-agent.md)（`docs/workflow/single-agent.md`）。
- 调查与方案：先取证汇报现状、影响、候选方案与待拍板问题；再给目标、范围（明确不做）、验收、步骤、风险、文档与 CI；用户同意后开工（闸门 1）（`AGENTS.md`）。
- 开工必须先建任务分支与 Draft PR，再写实现代码，顺序固定（`.github/pull_request_template.md`）：
```sh
git fetch origin main
git switch -c task/<简述> origin/main
git commit --allow-empty -m "chore: 开工 <任务>"
git push -u origin <分支>
gh pr create --draft --base main --head <分支>
```
- PR 正文必须按 `.github/pull_request_template.md` 写全：目标与范围、明确不做、验收标准、实施清单、风险，以及「工作流」节（`.github/pull_request_template.md`）。
- 开工自检全为是才写实现代码：分支从最新 `main` 切出并 push；空提交已推送；Draft PR 已创建；PR 正文含方案 / 验收 / 实施清单 / 明确不做（`.github/pull_request_template.md`）。
- 无法创建或访问 PR（无远程、无权限、网络不通）必须停下报告，不先干完再补（`AGENTS.md`）。
- 实施与收口：按选中工作流实施；一个阶段一个提交（代码、测试与文档同提交），每次 push 更新 PR 的实施清单、阶段记录与验收证据；收口跑全量门禁与差异自查，用户确认（闸门 2）后由用户 Ready 与合并（`AGENTS.md`）。

## 二、共同约定
- 一个任务 = 一个任务分支 + 一个 Draft PR；子分支只作集成来源，不单独开 PR，集成完成后删 worktree 与子分支（`AGENTS.md`）。
- PR 是任务进度的唯一落点：决定、证据与 CI 结论记在 PR 正文或评论（`AGENTS.md`）。
- Draft 期不跑 CI；需要他平台结论时手动派发（`docs/testing/execution-ci.md`）。
- 用户要求文档审计 / 治理时按 [../docs/workflow/docs-audit.md](../docs/workflow/docs-audit.md) 执行，不套用编程任务的实施节奏（`docs/workflow/docs-audit.md`）。
- 命令只经入口跑：`node dev.js run -- <命令…>`（环境、缓存与临时目录按 `env.js` 注入）或 `node run-tests.js`；裸 shell 敲 `cargo` 不注入环境（`dev.js`）。宿主环境必须显式：`node dev.js --ambient run -- <命令…>`，只给对照排查用，验收不认（`docs/testing/execution-ci.md`）。

## 检查
- 受理流程与闸门 → 评审判断（无机器判据）。
- 开工顺序与 PR 正文 → `.github/pull_request_template.md`。

## 路由
- 请求分类：[triage.md](triage.md)
- Git 与 CI：[git.md](git.md)
- 单 agent 细则：[../docs/workflow/single-agent.md](../docs/workflow/single-agent.md)
- 多 agent 细则：[../docs/workflow/multi-agent.md](../docs/workflow/multi-agent.md)
- 常驻硬约束：[../AGENTS.md](../AGENTS.md)