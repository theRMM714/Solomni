# AGENTS.md

> 全仓常驻规则：只放始终生效的约束、请求分类路由与文档路由；工作方法细则在 `rules/`，项目地图在 `docs/`。

## 一、效力与优先级

- 本文件在全仓生效。
- 与其它文档冲突：以本文件为准，并向用户指出。
- 与用户要求冲突：先说明冲突和影响，用户明确确认后才执行。
- 解决问题的方式禁止使用临时方案，不需要考虑时间和修改成本，必须考虑社区实践的最佳做法，并保证可根治，可维护，可持续开发。
- 文档出现逻辑、过时、理论或专业性错误，向用户报告。
- 不隐瞒不确定性：能取证先调查；证据不足且影响结果时直接问用户。
- 开始调查用户请求前，先检查当前会话可用的 skills、MCP 与工具，优先用能直接取证或执行的那一个。
- 只调查与任务高相关的部分，避免信息过载。

## 二、项目不变量

- 使用简体中文交流。
- GREEN FIELD：本项目是高速迭代的开发期产品，没有真实用户，只维护最新唯一实现；禁止为旧版本、旧格式、旧资产、已删除实现或假设中的其它仓库保留兼容层、废代码或历史说明。<!-- hygiene-ignore -->
- 不擅自引入版本迁移、版本号规划或兼容策略。
- 工具链与环境用最新稳定版；落后时说明并获授权后更新。
- 默认同时支持 Windows、macOS、Linux；设计先确认跨平台成立。
- 发行版二进制为纯 Rust，用户开箱即用，不装环境。
- git 推送前检查并脱敏；代码、文档、注释不含用户相关信息或与项目无关的内容。

## 三、请求分类（路由）

受理任何请求前先读 `rules/triage.md` 分类，再按类读对应受理细则；本文只指路，不复述判据与流程。

| 请求类型 | 受理细则 |
| --- | --- |
| 分类判据与补充规则 | `rules/triage.md` |
| 咨询或审查（不改项目） | `rules/consult.md` |
| 任务 / 低级 bug / 非低级 bug / 不确定（修改类） | `rules/change.md` |
| 分支 / 提交 / PR / CI | `rules/git.md` |
| 路径与代码文档约束（修改前必读） | `rules/constraints.md` |
| 文档效力与取证 | `rules/evidence.md` |

## 四、文档路由

专项要求具有强制性；工作涉及多个领域时，必读文档累加。

**先读门户，再按需读细则。** 完整单元与横向索引见 `docs/README.md`。

| 工作内容 | 门户 |
| --- | --- |
| 项目概括和快速开始 | `README.md` |
| 项目概括和快速开始（English） | `README_EN.md` |
| 架构、分层、端口、状态与落盘、业务边界判据、IO 面与依赖地图、硬要求（R1–R20）、注释契约、Rust 规范 | `docs/architecture.md`（细则在 `docs/architecture/`） |
| 产品行为、运行流程与用户旅程 | `docs/product.md` |
| 项目方向、承诺与判据 | `docs/philosophy.md` |
| 模块开发或修改 | `rules/specs/module.md` |
| 模块产物的构建（创建前自动补编、目标环境、缓存、失败） | `docs/builds/README.md` |
| 存储空间、缓存回收与虚拟根还原 | `docs/storage/README.md` |
| 系统工具、角色、路径模型、回报与验收 | `docs/systool.md` |
| 待实现的系统工具清单与方案 | `docs/systool.md` → `systool_gaps.yaml` |
| 运行包开发或修改 | `rules/specs/runtime.md` |
| providers、models、agents、settings 登记处 | `rules/specs/registry.md` |
| 任意测试、测试替身、质量门禁、缺口账或测试报告 | `rules/testing.md` |
| 任务受理 / 开工 / 共同约定（单 / 多 agent 选择） | `rules/change.md` |
| 请求分类 | `rules/triage.md` |
| 咨询或审查（不改项目） | `rules/consult.md` |
| Git 与 CI | `rules/git.md` |
| 单 agent 流程细则 | `rules/workflow/single-agent.md` |
| 多 agent 流程细则 | `rules/workflow/multi-agent.md` |
| 用户启动文档审计 / 治理 | `rules/workflow/docs-audit.md` |
| 文档分层 / 术语 / 引用 | `rules/conventions.md` |
| Rust 源码布局 / 格式 / 静态检查 / unsafe / 跨平台机制 / 依赖 | `rules/architecture/rust-dev.md` |
| 全部单元与横向细则 | `docs/README.md` |

新增根 `*.md` 必须进本表；临时工作清单按 `tests/gates/docs/root-router.js` 的白名单处理。