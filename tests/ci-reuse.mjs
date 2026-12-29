#!/usr/bin/env node
/**
 * 复用判定（CI 的 acceptance-reuse job 唯一逻辑；--self-test 覆盖所有分支）。
 * 管：读「同一 head sha 上本工作流的历史运行 + 各运行的 job 结论」与本次的变更分类，判本次能否复用那次验收结论，
 *     并给出被复用的 lane 清单（交给 gate 判「skipped 是否合法」）；--self-test 用纯输入跑全部样例。
 * 为什么需要：Ready 触发的 run 会为必填检查 `验收闸门` 新建一条 check run，同一 sha 即便已有全绿结论也要重跑平台 lane
 *     （规则集按 head sha + context 名判定，见 rules/testing/execution-ci.md 的「规则集」）。
 * 立场（fail-closed）：证据不完整就是不复用——事件不是 pull_request / workflow_dispatch、head sha 不符、
 *     未完成、结论不是 success、那次运行的 `验收闸门` 不是 success、本次要求的 lane 在那次里没有「至少一条且全部 success」，
 *     任一条不成立都照常全跑。`workflow_dispatch` 自身永不复用（它就是去拿真机结论的入口）。
 * 不管：取数据（test.yml 的 acceptance-reuse job 用 `gh api` 抓 runs 与 jobs，写成 NDJSON 交进来）、闸门判定（`tests/ci-gate.mjs`）。
 * 约束：只读输入文件与环境变量；不联网、不写仓库文件；lane 名必须与 test.yml 的 job 名一一对应。
 * 联动：`.github/workflows/test.yml` 的 acceptance-reuse / gate 两个 job；`tests/ci-gate.mjs` 的 reusedRun / reusedLanes。
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

// lane → 那次运行里对应的 job 名前缀。矩阵 job 名带平台后缀；可复用工作流的 job 名带「调用方 / 内部 job」前缀，
// 两种形状都从同一个 lane 名前缀开始，所以按前缀配对（macOS 已移出 PR 验收，不再要求它的 job）。
const LANE_JOBS = {
  docs: "文档审查",
  structure: "结构审查",
  workflow: "工作流静态检查",
  quality: "质量与单元",
  e2e: "端到端",
};
// 复用证据必须包含的必填检查本身。
const GATE_JOB = "验收闸门";
const OK_EVENTS = new Set(["pull_request", "workflow_dispatch"]);

/**
 * 纯判定：输入是本次分类与候选运行（含 jobs），输出复用结论。
 * 参数 input：{ headSha, currentRunId, codeChanged, docsChanged, runs: [{id, event, head_sha, status, conclusion, jobs}] }。
 * 返回：{ reused, run, lanes, reason }——lanes 是那次运行确实跑绿的 lane（gate 据此判 skipped 合法）。
 */
export function decide(input) {
  const env = input || {};
  const want = {
    // 与 ci-gate 同一口径：分类显式为 "false" 才不要求这一路；取不到分类时按「要求」处理。
    docs: env.docsChanged !== "false",
    structure: true,
    workflow: true,
    quality: env.codeChanged !== "false",
    e2e: env.codeChanged !== "false",
  };
  const runs = Array.isArray(env.runs) ? env.runs : [];
  for (const run of runs) {
    const miss = reject(run, env);
    if (miss) continue;
    const jobs = Array.isArray(run.jobs) ? run.jobs : [];
    const gate = jobs.filter((j) => (j.name || "") === GATE_JOB);
    if (gate.length === 0 || gate.some((j) => j.conclusion !== "success")) continue;
    const lanes = [];
    let complete = true;
    for (const [key, prefix] of Object.entries(LANE_JOBS)) {
      if (!want[key]) continue;
      const hit = jobs.filter((j) => (j.name || "").startsWith(prefix));
      if (hit.length === 0 || hit.some((j) => j.conclusion !== "success")) {
        complete = false;
        break;
      }
      lanes.push(key);
    }
    if (!complete) continue;
    return { reused: true, run: String(run.id), lanes, reason: "" };
  }
  return { reused: false, run: "", lanes: [], reason: reasons(runs, env) };
}

/** 单个候选的硬条件；不满足时回一句原因（只用于自检与日志，不参与判定）。 */
function reject(run, env) {
  if (!run || typeof run !== "object") return "记录形状不对";
  if (String(run.id) === String(env.currentRunId)) return "就是本次运行";
  if (run.head_sha !== env.headSha) return "head sha 不符";
  if (!OK_EVENTS.has(run.event)) return `事件 ${run.event} 不作为复用来源`;
  if (run.status !== "completed") return "未跑完";
  if (run.conclusion !== "success") return `结论 ${run.conclusion}`;
  return "";
}

/** 没有可用候选时，逐条说出为什么不能用（宁可多写日志，不要静默全跑）。 */
function reasons(runs, env) {
  if (runs.length === 0) return "同一 sha 没有历史运行";
  const first = runs[0];
  const why = reject(first, env);
  return why || `${GATE_JOB} 或本次要求的 lane 未全部 success`;
}

function summaryLine(d) {
  return d.reused
    ? `复用运行 ${d.run}（同 sha 已全绿）覆盖 lane：${d.lanes.join(",") || "（无）"}`
    : `照常全跑：${d.reason}`;
}

function main() {
  const file = process.env.CANDIDATES_FILE || "";
  if (!file) {
    console.log("GATE-REUSE-SKIP reused=false reason=没有候选文件");
    process.exit(0);
  }
  let runs;
  try {
    // NDJSON：一行一个候选运行（含它的 jobs）——空文件就是没有候选，不是错误。
    runs = fs
      .readFileSync(file, "utf8")
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .map((line) => JSON.parse(line));
  } catch (e) {
    // 取数据失败 = 不知道有没有绿过，一律不复用。
    console.log(`GATE-REUSE-SKIP reused=false reason=候选记录读不动：${e.message}`);
    process.exit(0);
  }
  const d = decide({
    headSha: process.env.HEAD_SHA || "",
    currentRunId: process.env.CURRENT_RUN_ID || "",
    codeChanged: process.env.CODE_CHANGED || "",
    docsChanged: process.env.DOCS_CHANGED || "",
    runs,
  });
  const out = process.env.GITHUB_OUTPUT;
  if (out) {
    fs.appendFileSync(out, `reused=${d.reused}\nrun=${d.run}\nlanes=${d.lanes.join(",")}\n`);
  }
  if (process.env.GITHUB_STEP_SUMMARY) {
    fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, summaryLine(d) + "\n");
  }
  console.log(
    `GATE-REUSE-${d.reused ? "HIT" : "SKIP"} reused=${d.reused} run=${d.run} lanes=${d.lanes.join(",") || "-"} reason=${d.reason || "-"}`,
  );
}

const job = (name, conclusion = "success") => ({ name, conclusion });
// 当前 PR / 普通派发的形状：quality、e2e 只有 Windows / Linux 两平台（macOS 已移出 PR 矩阵与验收闸门）；
// job 名来自可复用工作流，GitHub 报成「<调用方 job 名> / <内部 job 名>」。
const green = (id, event = "workflow_dispatch") => ({
  id,
  event,
  head_sha: "abc123",
  status: "completed",
  conclusion: "success",
  jobs: [
    job(GATE_JOB),
    job("文档审查"),
    job("结构审查"),
    job("工作流静态检查"),
    job("质量与单元（ubuntu-latest） / 质量与单元"),
    job("质量与单元（windows-latest） / 质量与单元"),
    job("端到端（ubuntu-latest） / 端到端"),
    job("端到端（windows-latest） / 端到端"),
  ],
});
const base = { headSha: "abc123", currentRunId: "999", codeChanged: "true", docsChanged: "true" };

const CASES = [
  {
    name: "同 sha 的手动派发已全绿：复用五个 lane",
    input: Object.assign({}, base, { runs: [green(1)] }),
    reused: true,
    lanes: ["docs", "structure", "workflow", "quality", "e2e"],
  },
  {
    name: "PR Ready 后重复触发：上一次 PR run 也算来源",
    input: Object.assign({}, base, { runs: [green(2, "pull_request")] }),
    reused: true,
    lanes: ["docs", "structure", "workflow", "quality", "e2e"],
  },
  {
    name: "纯文档 PR：历史运行没跑平台 job 也不影响（本次不要求）",
    input: Object.assign({}, base, { codeChanged: "false", runs: [green(3)] }),
    reused: true,
    lanes: ["docs", "structure", "workflow"],
  },
  {
    name: "base 漂移：本次有代码变更而历史那次 quality 被跳过 → 不复用",
    input: {
      headSha: "abc123",
      currentRunId: "999",
      codeChanged: "true",
      docsChanged: "true",
      runs: [
        Object.assign({}, green(4), {
          jobs: [job(GATE_JOB), job("文档审查"), job("结构审查"), job("工作流静态检查"), job("质量与单元（ubuntu-latest）", "skipped")],
        }),
      ],
    },
    reused: false,
    lanes: [],
  },
  {
    name: "取不到分类（空串）：按全量要求，那次确实跑全了才可复用",
    input: Object.assign({}, base, { codeChanged: "", docsChanged: "", runs: [green(5)] }),
    reused: true,
    lanes: ["docs", "structure", "workflow", "quality", "e2e"],
  },
  {
    name: "push 事件的历史运行不作来源（它只跑缓存播种）",
    input: Object.assign({}, base, { runs: [green(6, "push")] }),
    reused: false,
    lanes: [],
  },
  {
    name: "sha 不符（分支已推进）→ 不复用",
    input: Object.assign({}, base, { runs: [Object.assign({}, green(7), { head_sha: "def456" })] }),
    reused: false,
    lanes: [],
  },
  {
    name: "就是本次运行自己 → 不复用",
    input: Object.assign({}, base, { currentRunId: "8", runs: [green(8)] }),
    reused: false,
    lanes: [],
  },
  {
    name: "历史那次 conclusion 不是 success → 不复用",
    input: Object.assign({}, base, { runs: [Object.assign({}, green(9), { conclusion: "failure" })] }),
    reused: false,
    lanes: [],
  },
  {
    name: "历史那次仍在跑 → 不复用",
    input: Object.assign({}, base, { runs: [Object.assign({}, green(10), { status: "in_progress", conclusion: null })] }),
    reused: false,
    lanes: [],
  },
  {
    name: "闸门 job 缺记录 → 不复用（不能靠 lane 绿推断闸门绿）",
    input: Object.assign({}, base, {
      runs: [Object.assign({}, green(11), { jobs: green(11).jobs.filter((j) => j.name !== GATE_JOB) })],
    }),
    reused: false,
    lanes: [],
  },
  {
    name: "多个候选：取最新一个满足的（列表按新→旧）",
    input: Object.assign({}, base, {
      runs: [Object.assign({}, green(12), { conclusion: "cancelled" }), green(13)],
    }),
    reused: true,
    run: "13",
    lanes: ["docs", "structure", "workflow", "quality", "e2e"],
  },
  {
    name: "没有候选 → 不复用并给出原因",
    input: Object.assign({}, base, { runs: [] }),
    reused: false,
    lanes: [],
    extra: (d) => assert.ok(d.reason, "不复用时必须说清为什么"),
  },
];

function selfTest() {
  const bad = [];
  for (const c of CASES) {
    try {
      const got = decide(c.input);
      assert.equal(got.reused, c.reused, c.name + `：reused 期望 ${c.reused}，实际 ${got.reused}`);
      assert.deepEqual(got.lanes, c.lanes, c.name + "：lane 清单不符");
      if (c.run) assert.equal(got.run, c.run, c.name + `：run 期望 ${c.run}，实际 ${got.run}`);
      if (c.extra) c.extra(got);
    } catch (e) {
      bad.push(e.message);
    }
  }
  if (bad.length) {
    for (const b of bad) console.error("自检失败：" + b);
    process.exit(1);
  }
  console.log("CI-REUSE-SELF-TEST-OK（" + CASES.length + " 例）");
}

const invoked = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invoked) {
  if (process.argv.includes("--self-test")) selfTest();
  else main();
}
