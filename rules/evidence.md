<!-- docs-template: spec -->
# 文档效力与取证
> 定位：文档是某个提交上的断言而非权威；冲突时的取证优先级与锚点要求。
> 效力：规范｜核对：2026-12-29｜依据：`AGENTS.md`

## 适用与判据
- 查事实、判文档与代码冲突时以本文为准（`rules/evidence.md`）。

## 一、取证优先级
- 文档是某个提交上的断言，不是权威；冲突时按下表顺序取事实（高 → 低）（`AGENTS.md`）。

| 优先级 | 事实源 |
| --- | --- |
| 1 | 可执行事实：测试、命令输出、CI 报告、生成段 |
| 2 | 代码与配置（`src/`、`.github/workflows/`、`links.yaml`、`tests/gaps.yaml`） |
| 3 | 机器生成段（`<!-- BEGIN:… -->`） |
| 4 | 文档叙述（含 `AGENTS.md` 与各门户） |

- 文档与事实冲突必须以事实为准，先报告冲突再修文档；不得按文档改代码（`AGENTS.md`）。

## 二、锚点与格式
- 文档格式由 `docs/templates/` 锁定（门户 / 规范 / 参考 / 单元 / 表）；`node run-tests.js --docs` 对骨架、重复块、表头、效力行、锚点与路径做硬检查，违规即失败（`docs/templates/index.json`）。
- 每条「必须 / 不得」必须带锚点（仓库路径、测试名、命令、缺口 id、生成段）；没有锚点的判断只能写成「原则 / 建议」，不得据此改行为（`tests/docs-gov.mjs`）。

## 三、查事实先取证
- 查事实先取证，不靠读散文（`AGENTS.md`）。

| 要确认的事实 | 取证 |
| --- | --- |
| `main` 的必填检查 | `gh api repos/<owner>/<repo>/rulesets` |
| 工作流触发 / 跳过 / 汇总 | `.github/workflows/test.yml` |
| 测试入口参数 / 模式 / 车道 / 步骤 / 标记 | `node run-tests.js --list [--json]` |
| 平台支持与验收状态 | `tests/gaps.yaml`、代码里的 `VERIFIED_HOSTS` |
| 外部链接与工具链版本 | `links.yaml`、`dev-tools.js` |
| 文档与真相源的机器比对 | `node tests/docs-sync.mjs`；门禁清单以 `node run-tests.js --list` 为准 |

## 检查
- 取证优先级与锚点 → `tests/docs-gov.mjs`。
- 生成段一致 → `node tests/docs-sync.mjs`。

## 路由
- 文档分层与术语：[../docs/conventions.md](../docs/conventions.md)
- 常驻硬约束：[../AGENTS.md](../AGENTS.md)