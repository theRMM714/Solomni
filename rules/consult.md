<!-- docs-template: spec -->
# 咨询与审查受理
> 定位：只调查、解释、总结、评审而不修改项目的请求如何受理；不建分支、不改文件。
> 效力：规范｜核对：2026-12-29｜依据：`AGENTS.md`

## 适用与判据
- 请求经 [triage.md](triage.md) 判为「咨询或审查」时按本文受理（`rules/consult.md`）。
- 咨询或审查不得修改任何被跟踪文件、不建分支（`rules/triage.md`）。

## 一、受理步骤
- 直接取证回答：先检查会话可用的 skills、MCP 与工具，优先用能直接取证或执行的那一个（`AGENTS.md`）。
- 只调查与任务高相关的部分，避免信息过载（`AGENTS.md`）。
- 能取证先调查；证据不足且影响结果时直接问用户，不隐瞒不确定性（`AGENTS.md`）。
- 文档出现逻辑、过时、理论或专业性错误，向用户报告（`AGENTS.md`）。
- 临时材料（讨论稿、探针、日志）一律放仓库根 `.tmp/`，用完即删（`AGENTS.md`）。

## 二、与文档治理的边界
- 用户明确启动「审计文档 / 治理文档 / 清理过时描述」时属修改类，必须按 [change.md](change.md) 受理并读 [../docs/workflow/docs-audit.md](../docs/workflow/docs-audit.md)，不套用本文（`docs/workflow/docs-audit.md`）。

## 检查
- 咨询或审查不改文件 → 评审判断（无机器判据）。

## 路由
- 请求分类：[triage.md](triage.md)
- 修改类任务受理：[change.md](change.md)
- 常驻硬约束：[../AGENTS.md](../AGENTS.md)