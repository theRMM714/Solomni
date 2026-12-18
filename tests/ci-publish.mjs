// CI 每次结束时的自助发布（成败都发），两条通道都需要零人工介入：
// ① GitHub Actions 注释：失败时逐条 ::error::（带断言原文与在场证据），通过时一条 ::notice:: 概览；
//    匿名可读，不依赖任何额外权限。
// ② Git Data API 一次提交写进滚动分支（统一 ci-report）：同一路径每次覆盖（只留最近一次），不需要 git/ssh/管道。
// 目的：现场（含"这次绿了"的 steps / envSkips / 围栏能力）要让"没有 GitHub 凭据的一方"（例如 AI 会话）能自己读到。
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// 报告键默认取 runner OS；文档审查 / 结构审查不是平台报告，由调用方用 REPORT_OS=docs|structure 指定。
const osName = (process.env.REPORT_OS || process.env.RUNNER_OS || "unknown").toLowerCase();
// 发布目标分支：统一 ci-report（由工作流在本次运行前重建），三路各写自己的 runs/<key>/。
const reportBranch = process.env.REPORT_BRANCH || "ci-report";
const repo = process.env.GITHUB_REPOSITORY || "theRMM714/Solomni";
const token = process.env.GITHUB_TOKEN || "";
const runNumber = process.env.GITHUB_RUN_NUMBER || "0";
// PR 触发时 GITHUB_SHA 是 merge commit；报告用 PR head（workflow 的 SOURCE_SHA），没有就退回 GITHUB_SHA。
const sha = process.env.SOURCE_SHA || process.env.GITHUB_SHA || "";

const esc = (s) => String(s).replace(/%/g, "%25").replace(/\r/g, "%0D").replace(/\n/g, "%0A");
const annotate = (title, body) => console.log("::error title=" + esc(title) + "::" + esc(String(body).slice(0, 6000)));

// —— 收集现场：报告 + 每份失败日志的要点（从第一处失败标记开始截，保证断言原文在里面）

/** 把一批文件打进 ci-report 的一次提交所需的 Git tree 条目（内联 content，不再逐文件 PUT Contents API）。 */
function treeEntries(files) {
  return files.map((f) => ({ path: f.path, mode: "100644", type: "blob", content: f.text }));
}

/**
 * 一次发布 = 取 ref → 取 parent commit → 建带 base_tree 的新 tree（内联 content）→ 建 commit → PATCH ref。
 * 旧实现逐文件 GET + PUT Contents API：一个平台二十多份日志就是五十多个串行往返（实测 2.1–2.4 min）。
 * 这里只要 5 个请求；并发保护仍由 workflow 的 ci-report-publish 并发组负责。
 */
async function publishFilesAsCommit(files, message, opts = {}) {
  const fetchImpl = opts.fetchImpl || globalThis.fetch;
  const apiRoot = opts.apiRoot || "https://api.github.com/repos/" + repo;
  const auth = opts.auth !== undefined ? opts.auth : token;
  const headers = Object.assign({ Authorization: "Bearer " + auth, "User-Agent": "solomni-ci", Accept: "application/vnd.github+json" }, opts.headers || {});
  const jsonHeaders = Object.assign({ "Content-Type": "application/json" }, headers);
  const json = async (url, init) => {
    const r = await fetchImpl(url, Object.assign({ headers }, init || {}));
    if (!r.ok) throw new Error(url.replace("https://api.github.com", "") + " → HTTP " + r.status + " " + (await r.text()).slice(0, 160));
    return r.json();
  };
  const ref = await json(apiRoot + "/git/ref/heads/" + reportBranch);
  const parentSha = ref.object.sha;
  const parent = await json(apiRoot + "/git/commits/" + parentSha);
  const tree = await json(apiRoot + "/git/trees", {
    method: "POST",
    headers: jsonHeaders,
    body: JSON.stringify({ base_tree: parent.tree.sha, tree: treeEntries(files) }),
  });
  const made = await json(apiRoot + "/git/commits", {
    method: "POST",
    headers: jsonHeaders,
    body: JSON.stringify({ message, tree: tree.sha, parents: [parentSha] }),
  });
  const upd = await fetchImpl(apiRoot + "/git/refs/heads/" + reportBranch, {
    method: "PATCH",
    headers: jsonHeaders,
    body: JSON.stringify({ sha: made.sha, force: false }),
  });
  if (!upd.ok) throw new Error("更新 " + reportBranch + " → HTTP " + upd.status + " " + (await upd.text()).slice(0, 160));
  return made.sha;
}

async function selfTest() {
  const reply = (status, obj) => ({ ok: status >= 200 && status < 300, status, json: async () => obj, text: async () => JSON.stringify(obj) });
  const seen = [];
  const files = [
    { path: "runs/linux/meta.json", text: "{\"run\":\"1\"}\n" },
    { path: "runs/linux/logs/x.log", text: "log line\n" },
  ];
  const fake = async (url, init = {}) => {
    seen.push({ method: init.method || "GET", url, body: init.body ? JSON.parse(init.body) : null });
    if (url.endsWith("/git/ref/heads/ci-report")) return reply(200, { object: { sha: "parent" } });
    if (url.endsWith("/git/commits/parent")) return reply(200, { sha: "parent", tree: { sha: "base-tree" } });
    if (url.endsWith("/git/trees")) return reply(201, { sha: "new-tree" });
    if (url.endsWith("/git/commits")) return reply(201, { sha: "new-commit" });
    if (url.endsWith("/git/refs/heads/ci-report")) {
      assert.equal(init.method, "PATCH");
      assert.deepEqual(JSON.parse(init.body), { sha: "new-commit", force: false });
      return reply(200, { object: { sha: "new-commit" } });
    }
    throw new Error("unexpected " + url);
  };
  const sha = await publishFilesAsCommit(files, "报告 run 1", { fetchImpl: fake, apiRoot: "https://api.github.com/repos/x/y", auth: "t" });
  assert.equal(sha, "new-commit", "批量发布返回新 commit");
  assert.deepEqual(seen.map((x) => x.method), ["GET", "GET", "POST", "POST", "PATCH"], "5 个 Git Data API 请求，不是逐文件往返");
  assert.ok(seen.every((x) => !x.url.includes("/contents/")), "不应再走逐文件 Contents API");
  const treeBody = seen[2].body;
  assert.equal(treeBody.base_tree, "base-tree", "必须带 base_tree 保留同一次 run 其它 lane 已写入的文件");
  assert.equal(treeBody.tree.length, 2, "所有文件一次 tree 提交");
  assert.equal(treeBody.tree[0].type, "blob");
  assert.equal(treeBody.tree[0].mode, "100644");
  assert.equal(treeBody.tree[0].path, files[0].path);
  assert.equal(treeBody.tree[0].content, files[0].text, "内容内联为 UTF-8 text");
  assert.deepEqual(seen[3].body, { message: "报告 run 1", tree: "new-tree", parents: ["parent"] }, "commit 的 parent 链要接上");
  const bad = async (url) => {
    if (url.endsWith("/git/ref/heads/ci-report")) return reply(200, { object: { sha: "parent" } });
    if (url.endsWith("/git/commits/parent")) return reply(200, { tree: { sha: "base-tree" } });
    if (url.endsWith("/git/trees")) return reply(500, { message: "boom" });
    return reply(200, {});
  };
  await assert.rejects(() => publishFilesAsCommit(files, "x", { fetchImpl: bad, apiRoot: "https://api.github.com/repos/x/y", auth: "t" }), /HTTP 500/, "API 失败必须抛出、不能静默");
  console.log("[ci-publish] 自检通过：Git Data API 批量发布（5 个请求 / base_tree / commit parent / 错误可见）");
}

async function main() {
const reportPath = path.join(ROOT, "target", "test-report.json");
let report = null;
if (fs.existsSync(reportPath)) report = JSON.parse(fs.readFileSync(reportPath, "utf8"));

// 从一份日志里挑出"能看懂为什么失败"的证据：失败行本身 + 上下文（行号最近的几处），
// 挑不到失败行才退回"从第一处失败标记起截尾"——免得只捞到一片 PASS。
function evidence(text) {
  const lines = text.split("\n");
  const hits = [];
  for (let i = 0; i < lines.length && hits.length < 12; i++) {
    if (/^\s*(FAIL|FAILED)\b|panicked at|test result: FAILED|error\[E\d+\]|E2E-FAILED|assertion/i.test(lines[i])) hits.push(i);
  }
  if (!hits.length) {
    const m = text.search(/test result: FAILED|panicked at|失败详情|E2E-FAILED/);
    return m >= 0 ? text.slice(Math.max(0, m - 400), m + 3600) : "";
  }
  const out = [];
  let last = -9;
  for (const i of hits) {
    if (i - last < 3) continue;
    out.push(lines.slice(Math.max(0, i - 1), Math.min(lines.length, i + 3)).join("\n"));
    last = i;
  }
  return out.join("\n…\n").slice(0, 4200);
}

const logDir = path.join(ROOT, "target", "test-logs");
const failing = [];
if (fs.existsSync(logDir)) {
  for (const f of fs.readdirSync(logDir)) {
    const t = fs.readFileSync(path.join(logDir, f), "utf8");
    const ev = evidence(t);
    if (ev) failing.push({ name: f, text: ev });
  }
}

// 成败按报告自身判定：**硬失败与质量失败都算失败**——T0 的 quality-fail 会让入口返回非零，
// 报告这边也必须同样算失败，否则 CI 摘要会把红的说成绿的。
// 连报告都没有（更早的步骤就挂了，或没跑到）同样按失败处理。
const qualityFailed = (report && report.quality && report.quality.failed) || 0;
const failed = !report || (report.failed || 0) > 0 || qualityFailed > 0;
const modeLabel = report && report.mode === "docs"
  ? "文档审查"
  : report && report.mode === "structure"
    ? "结构审查"
    : report && report.fenceLive
      ? "真机(--fence-live)"
      : "安全";
let summary = "平台=" + osName + " 模式=" + modeLabel + " 结果=" + (failed ? "失败" : "通过") + "\n";
if (report) {
  for (const s of report.steps || []) {
    if (s.status !== "pass" && s.status !== "skip-platform") summary += "  " + s.status + "  " + s.step + "  " + (s.detail || "") + "\n";
  }
  // 围栏的"环境性跳过"必须留在现场：绿了但探针跳过 = 这条围栏没验收，读的人要能一眼看到。
  if ((report.envSkips || []).length) summary += "环境跳过 " + report.envSkips.length + " 条：" + report.envSkips.join(" / ") + "\n";
  if ((report.gaps || []).length) summary += "缺口：" + report.gaps.join(", ") + "\n";
  if (report.doctor && report.doctor.fence) summary += "围栏能力：fs=" + report.doctor.fence.fs + " net=" + report.doctor.fence.net + " tree=" + report.doctor.fence.tree + "\n";
}
if (failed) {
  if (!failing.length) summary += "（没有匹配到失败日志，见产物）\n";
  annotate("测试失败（" + osName + "）", summary);
  for (const f of failing.slice(0, 3)) annotate("失败详情：" + f.name, f.text);
} else {
  console.log("::notice title=测试通过（" + osName + "）::" + esc(summary));
}

// —— 滚动分支（Git Data API 一次提交：同一路径覆盖，只留最近一次）
const apiHeaders = { Authorization: "Bearer " + token, "User-Agent": "solomni-ci", Accept: "application/vnd.github+json" };
const jsonHeaders = Object.assign({ "Content-Type": "application/json" }, apiHeaders);

// 首次运行时目标分支还不存在：Git Data API 的 ref 要求目标分支已存在，
// 所以先按默认分支的 HEAD 建出这个滚动分支，否则第一条失败报告就永远发不出去。
async function apiJson(url) {
  const r = await fetch(url, { headers: apiHeaders });
  if (!r.ok) throw new Error(url.replace("https://api.github.com", "") + " → HTTP " + r.status + " " + (await r.text()).slice(0, 160));
  return r.json();
}

async function ensureReportBranch() {
  const refUrl = "https://api.github.com/repos/" + repo + "/git/ref/heads/" + reportBranch;
  const ref = await fetch(refUrl, { headers: apiHeaders });
  if (ref.status === 200) return;
  // 404 才是"还没有这个分支"；其它状态（401/403）说明凭据或权限不对，如实报出来而不是继续往下撞。
  if (ref.status !== 404) throw new Error("查 " + reportBranch + " 分支 → HTTP " + ref.status + " " + (await ref.text()).slice(0, 160));
  const info = await apiJson("https://api.github.com/repos/" + repo);
  const baseRef = await apiJson("https://api.github.com/repos/" + repo + "/git/ref/heads/" + info.default_branch);
  const made = await fetch("https://api.github.com/repos/" + repo + "/git/refs", {
    method: "POST",
    headers: jsonHeaders,
    body: JSON.stringify({ ref: "refs/heads/" + reportBranch, sha: baseRef.object.sha }),
  });
  // 422 = 已被并发建好，当作成功。
  if (!made.ok && made.status !== 422) throw new Error("建 " + reportBranch + " 分支 → HTTP " + made.status + " " + (await made.text()).slice(0, 160));
}

  const files = [
    {
      path: "runs/" + osName + "/meta.json",
      text: JSON.stringify(
        { run: runNumber, sha, os: osName, mode: report ? report.mode || "full" : "none", at: new Date().toISOString(), failed: failed, qualityFailed: qualityFailed },
        null,
        2,
      ),
    },
  ];
  if (report) files.push({ path: "runs/" + osName + "/test-report.json", text: JSON.stringify(report, null, 2) });
  if (fs.existsSync(logDir)) {
    for (const f of fs.readdirSync(logDir)) files.push({ path: "runs/" + osName + "/logs/" + f, text: fs.readFileSync(path.join(logDir, f), "utf8") });
  }
  if (token) {
    try {
      await ensureReportBranch();
      await publishFilesAsCommit(files, (failed ? "失败报告" : "通过报告") + " run " + runNumber + " (" + osName + ")");
      console.log("[ci-publish] 已写入 " + reportBranch + " 分支的 runs/" + osName + "/");
    } catch (e) {
      console.log("::warning title=" + reportBranch + " 分支未发布::" + esc(String(e.message || e).slice(0, 300)));
    }
  } else {
    console.log("::warning title=没有 GITHUB_TOKEN::跳过 " + reportBranch + " 分支发布");
  }
}

if (process.argv.includes("--self-test")) await selfTest();
else if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
