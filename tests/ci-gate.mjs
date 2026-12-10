#!/usr/bin/env node
/**
 * 验收闸门判定（CI 的 gate job 唯一逻辑；--self-test 覆盖所有分支）。
 * 管：读 CHANGES / CODE_CHANGED / DOCS_CHANGED / DOCS / STRUCTURE / WORKFLOW / QUALITY / E2E / REUSED_RUN / REUSED_LANES 环境变量，
 *     写 step summary 与 ::error:: / ::warning::，给出合并判定；--self-test 用纯输入跑 CASES 里的全部样例。
 * 覆盖率的立场：覆盖率报告不是验收闸门——它不进本判定（连告警都不出），红了也不改变 workflow 结论（test.yml 的 coverage job 是 continue-on-error）。
 * 不管：跑测试、产报告（run-tests.js / ci-merge.mjs）与规则集本身（仓库外事实，见 docs/testing/execution-ci.md）。
 * 约束：只读环境变量与（可选）GITHUB_STEP_SUMMARY；不联网、不写仓库文件；lane 名必须与 test.yml 的 job 名一一对应。
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

// lane 顺序即报告顺序。workflow 恒跑（不按变更类型跳过），所以永不允许 skipped。
const LANES = [
  { key: "docs", name: "文档审查" },
  { key: "structure", name: "结构审查" },
  { key: "workflow", name: "工作流静态检查" },
  { key: "quality", name: "质量与单元" },
  { key: "e2e", name: "端到端" },
];

/**
 * 纯判定：输入是各 job 的 result、分类结果与（可选）复用证据，输出合并结论。
 * 允许跳过的判据只有两条：本次变更本来就不跑这个 lane（分类字段显式为 "false"），或同一 sha 的既有全绿运行
 *   确实覆盖了它（`reusedRun` + `reusedLanes`，取证在 tests/ci-reuse.mjs）——两者缺一都不算复用，
 *   清单为空就是没有证据，skipped 照样判失败。
 * 分类字段缺失 / 取不到 diff（空串）按"有变更"处理，与 test.yml 的 `!= 'false'` 兜底一致。
 */
export function decide(input) {
  const env = input || {};
  const listed = (env.reusedLanes || "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  const reused = !!env.reusedRun && listed.length > 0;
  const covers = (key) => reused && listed.includes(key);
  const allowDocs = env.docsChanged === "false";
  const allowCode = env.codeChanged === "false";
  const allow = {
    docs: allowDocs || covers("docs"),
    structure: covers("structure"),
    workflow: covers("workflow"),
    quality: allowCode || covers("quality"),
    e2e: allowCode || covers("e2e"),
  };
  const lanes = LANES.map((l) =>
    Object.assign({}, l, { result: env[l.key] || "", allowSkip: allow[l.key], reused: covers(l.key) ? env.reusedRun : "" }),
  );
  const failed = lanes.filter((l) => l.result !== "success" && !(l.result === "skipped" && l.allowSkip));
  return {
    changes: env.changes || "",
    changesOk: env.changes === "success",
    lanes,
    failed,
    ok: failed.length === 0,
    reuseRun: reused ? env.reusedRun : "",
  };
}

/** 与旧内联脚本同格式的一行 step summary；复用来的 lane 标出来源运行。 */
function summaryLine(l) {
  const skip = l.allowSkip ? (l.reused ? "yes｜复用运行 " + l.reused : "yes") : "no";
  return "- " + l.name + "：" + (l.result || "（缺失）") + "（允许跳过：" + skip + "）";
}

function main() {
  const d = decide({
    changes: process.env.CHANGES,
    codeChanged: process.env.CODE_CHANGED,
    docsChanged: process.env.DOCS_CHANGED,
    docs: process.env.DOCS,
    structure: process.env.STRUCTURE,
    workflow: process.env.WORKFLOW,
    quality: process.env.QUALITY,
    e2e: process.env.E2E,
    reusedRun: process.env.REUSED_RUN,
    reusedLanes: process.env.REUSED_LANES,
  });
  if (process.env.GITHUB_STEP_SUMMARY) {
    fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, d.lanes.map(summaryLine).join("\n") + "\n");
  }
  // changes 只是路由：它失败时下游各 job 已按全量兜底（取不到 diff 也是），所以这里只告警不算失败。
  if (!d.changesOk) console.log("::warning title=验收闸门::变更分流未成功，按全量兜底核对");
  for (const l of d.failed) console.log("::error::" + l.name + " 未通过：result=" + (l.result || "（缺失）"));
  if (!d.ok) process.exit(1);
  console.log("GATE-OK");
}

const OK = "success";
const full = {
  changes: OK,
  codeChanged: "true",
  docsChanged: "true",
  docs: OK,
  structure: OK,
  workflow: OK,
  quality: OK,
  e2e: OK,
};
// changes 失败 / 取不到 diff：两个分类字段都是空串，下游两路都跑，跳过一律不合法。
const changesFailed = {
  changes: "failure",
  codeChanged: "",
  docsChanged: "",
  docs: OK,
  structure: OK,
  workflow: OK,
  quality: OK,
  e2e: OK,
};
const CASES = [
  {
    name: "纯文档：docs 跑、平台 job 跳过合法",
    input: { changes: OK, codeChanged: "false", docsChanged: "true", docs: OK, structure: OK, workflow: OK, quality: "skipped", e2e: "skipped" },
    ok: true,
    failed: [],
  },
  {
    name: "纯代码：docs 跳过合法、平台 job 必须跑",
    input: { changes: OK, codeChanged: "true", docsChanged: "false", docs: "skipped", structure: OK, workflow: OK, quality: OK, e2e: OK },
    ok: true,
    failed: [],
  },
  {
    name: "混合：两路都跑",
    input: full,
    ok: true,
    failed: [],
  },
  {
    name: "有代码变更时 quality 必须跑（workflow 恒跑，跳过同样拦）",
    input: Object.assign({}, full, { workflow: "skipped", quality: "skipped" }),
    ok: false,
    failed: ["workflow", "quality"],
  },
  {
    // 覆盖率报告不是验收闸门：传进来的 coverage 结论不进判定（连告警都不出）。
    name: "coverage 失败不参与判定：仍 GATE-OK",
    input: Object.assign({}, full, { coverage: "failure" }),
    ok: true,
    failed: [],
  },
  {
    name: "structure 恒跑：跳过即失败",
    input: Object.assign({}, full, { structure: "skipped" }),
    ok: false,
    failed: ["structure"],
  },
  {
    name: "有文档变更时 docs 必须跑：跳过即失败",
    input: { changes: OK, codeChanged: "false", docsChanged: "true", docs: "skipped", structure: OK, workflow: OK, quality: "skipped", e2e: "skipped" },
    ok: false,
    failed: ["docs"],
  },
  {
    name: "changes 失败：按全量兜底，全跑合法；兜底时跳过仍失败",
    input: changesFailed,
    ok: true,
    failed: [],
    // 兜底不是"跳过合法"：取不到分类时 workflow/quality 的 skipped 仍然要拦。
    extra: () => {
      assert.equal(decide(Object.assign({}, changesFailed, { workflow: "skipped" })).ok, false, "兜底时 workflow 跳过必须失败");
      assert.equal(decide(Object.assign({}, changesFailed, { quality: "skipped" })).ok, false, "兜底时 quality 跳过必须失败");
    },
  },
  {
    name: "cancelled：任何 lane 被判 cancelled 都不算通过",
    input: { changes: "cancelled", codeChanged: "", docsChanged: "", docs: "cancelled", structure: "cancelled", workflow: "cancelled", quality: "cancelled", e2e: "cancelled" },
    ok: false,
    failed: ["docs", "structure", "workflow", "quality", "e2e"],
  },
  {
    // 同 sha 已有全绿运行（取证在 tests/ci-reuse.mjs）：本次只跑分流 + 复用判定 + 闸门，lane 全 skipped 才合法。
    name: "复用命中：五个 lane 全 skipped 仍通过，并带出来源运行",
    input: Object.assign({}, full, { docs: "skipped", structure: "skipped", workflow: "skipped", quality: "skipped", e2e: "skipped", reusedRun: "48578471494", reusedLanes: "docs,structure,workflow,quality,e2e" }),
    ok: true,
    failed: [],
    extra: (got) => assert.equal(got.reuseRun, "48578471494", "通过结论要带出复用的来源运行"),
  },
  {
    name: "复用清单少一条：那一路的 skipped 不合法",
    input: Object.assign({}, full, { docs: "skipped", structure: "skipped", workflow: "skipped", quality: "skipped", e2e: "skipped", reusedRun: "48578471494", reusedLanes: "docs,structure,workflow,quality" }),
    ok: false,
    failed: ["e2e"],
  },
  {
    name: "只有来源运行、没有 lane 清单：等于没有证据，不接受",
    input: Object.assign({}, full, { docs: "skipped", structure: "skipped", workflow: "skipped", quality: "skipped", e2e: "skipped", reusedRun: "48578471494", reusedLanes: "" }),
    ok: false,
    failed: ["docs", "structure", "workflow", "quality", "e2e"],
  },
  {
    name: "复用不赦免失败：来源之外本次真跑的 lane 报 failure 仍判失败",
    input: Object.assign({}, full, { quality: "failure", reusedRun: "48578471494", reusedLanes: "docs,structure,workflow,quality,e2e" }),
    ok: false,
    failed: ["quality"],
  },
];

function selfTest() {
  const bad = [];
  for (const c of CASES) {
    try {
      const got = decide(c.input);
      assert.equal(got.ok, c.ok, c.name + "：ok 期望 " + c.ok + "，实际 " + got.ok);
      assert.deepEqual(got.failed.map((l) => l.key), c.failed, c.name + "：失败 lane 不符");
      if (c.extra) c.extra(got);
    } catch (e) {
      bad.push(e.message);
    }
  }
  if (bad.length) {
    for (const b of bad) console.error("自检失败：" + b);
    process.exit(1);
  }
  console.log("CI-GATE-SELF-TEST-OK（" + CASES.length + " 例）");
}

const invoked = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invoked) {
  if (process.argv.includes("--self-test")) selfTest();
  else main();
}
