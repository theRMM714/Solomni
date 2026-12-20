/**
 * 突变分片报告的合并：把 target/shards 下各片的 mutation-report*.json 折成一份 target/mutation-report.json，
 * 并把各片的 mutants.out/*.txt 与 outcomes.json 拼到仓库根，供 ci-mutation-publish.mjs 照原样发布。
 * 一片报告都没有时**必须失败**：矩阵求值失败或分片全被跳过时，这里若当成通过，发布环节就会把
 * ci-mutation 的上一份结论清掉（见 run 45190171729）。所以「没有分片」是不可重试的硬错，不是空跑。
 * 缺片（某片超时/被取消没写报告）同样**必须失败**：实收片数与期望不符时若照发，weekly 结论会失真（假绿）。
 */
"use strict";
const fs = require("fs");
const path = require("path");

/** 状态优先级：基线挂 > 报错 > 有漏网 > 有超时 > 全捕获——合并后按最坏的那片说话。 */
const ORDER = ["all-caught", "timeout", "missed", "error", "baseline-failed"];
const EXIT = { "all-caught": 0, timeout: 3, missed: 2, error: 1, "baseline-failed": 4 };

/** 「没有分片报告」：分片没跑起来（矩阵求值失败 / 全被跳过），不是「跑了但没问题」。 */
class NoShardReportsError extends Error {
  constructor(dir) {
    super("没有分片报告（" + dir + "）：突变分片没跑起来（矩阵求值失败或全被跳过），本次不产出报告");
    this.name = "NoShardReportsError";
  }
}

/** 「缺片」：跑了但某片超时/被取消没写报告，实收片数 < 期望——不是完整结论，不许照发。 */
class IncompleteShardsError extends Error {
  constructor(expected, got, missing) {
    super("分片报告不齐：期望 " + expected + " 片，实收 " + got + " 片，缺 " + missing.join("、") + "（某片超时/被取消没写报告）；本次不产出报告，保留上一份结论");
    this.name = "IncompleteShardsError";
    this.expected = expected;
    this.got = got;
    this.missing = missing;
  }
}

function walk(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...walk(p));
    else out.push(p);
  }
  return out;
}

/**
 * 合并一次运行的全部分片。参数全部相对 root（CI 里是仓库根，自检里是临时目录）。
 * 返回 { report, reportPath, outDir }；没有分片时抛 NoShardReportsError，缺片时抛 IncompleteShardsError。
 */
function mergeShards(root) {
  const shardsDir = path.join(root, "target", "shards");
  const reportPath = path.join(root, "target", "mutation-report.json");
  const outDir = path.join(root, "mutants.out");
  const rel = (p) => path.relative(root, p);

  const reports = walk(shardsDir)
    .filter((f) => /mutation-report.*\.json$/.test(path.basename(f)))
    .map((f) => {
      try {
        return { file: f, body: JSON.parse(fs.readFileSync(f, "utf8")) };
      } catch (e) {
        console.log("::warning title=分片报告读不懂::" + rel(f) + "：" + String(e.message || e));
        return null;
      }
    })
    .filter(Boolean);

  if (!reports.length) throw new NoShardReportsError(rel(shardsDir) || shardsDir);

  // 缺片判红：期望片数取各片 body.shards 的最大值（同一次运行所有片共用 n）；
  // 按 0 起索引核对实收片，缺任何一片都抛错——某片超时/被取消没写报告时不能拿剩余片冒充完整结论。
  const expected = reports.reduce((m, r) => Math.max(m, Number(r.body.shards) || 1), 1);
  const present = new Set();
  for (const r of reports) {
    const m = /^(\d+)\/\d+$/.exec(String(r.body.shard || ""));
    if (m) present.add(Number(m[1]));
  }
  const missing = [];
  for (let k = 0; k < expected; k++) if (!present.has(k)) missing.push(k + "/" + expected);
  if (missing.length) throw new IncompleteShardsError(expected, reports.length, missing);

  const worst = reports
    .map((r) => String(r.body.status || "error"))
    .sort((a, b) => ORDER.indexOf(b) - ORDER.indexOf(a))[0] || "error";
  const status = ORDER.includes(worst) ? worst : "error";

  const shards = reports.map((r) => ({
    shard: r.body.shard || null,
    status: r.body.status || "error",
    summary: r.body.summary || "",
    ms: r.body.ms || 0,
  }));
  const first = reports[0].body;
  const report = {
    scope: first.scope,
    unit: first.unit || null,
    shard: null,
    shards: reports.length,
    shardsExpected: Number(first.shards) || reports.length,
    shardReports: shards,
    files: [...new Set(reports.flatMap((r) => r.body.files || []))],
    timeoutSecs: first.timeoutSecs,
    exitCode: EXIT[status],
    status,
    summary: reports.map((r) => (r.body.shard || "0/1") + " " + (r.body.summary || r.body.status)).join("；"),
    ms: reports.reduce((n, r) => Math.max(n, r.body.ms || 0), 0),
    // 单包时 body.log 是字符串；多包按 package 各一份，合成后摊平成路径数组。
    log: reports.flatMap((r) => (Array.isArray(r.body.log) ? r.body.log : [r.body.log])).filter(Boolean),
    mergedAt: new Date().toISOString(),
  };
  fs.mkdirSync(path.dirname(reportPath), { recursive: true });
  fs.writeFileSync(reportPath, JSON.stringify(report, null, 2));

  fs.mkdirSync(outDir, { recursive: true });
  for (const name of ["missed.txt", "caught.txt", "timeout.txt", "unviable.txt"]) {
    const parts = walk(shardsDir)
      .filter((f) => path.basename(f) === name)
      .map((f) => {
        const t = fs.readFileSync(f, "utf8").trim();
        return t ? "# " + path.relative(shardsDir, path.dirname(f)) + "\n" + t + "\n" : "";
      })
      .filter(Boolean);
    if (parts.length) fs.writeFileSync(path.join(outDir, name), parts.join(""));
  }
  const outcomes = walk(shardsDir)
    .filter((f) => path.basename(f) === "outcomes.json")
    .map((f) => fs.readFileSync(f, "utf8").trim())
    .filter(Boolean);
  if (outcomes.length) fs.writeFileSync(path.join(outDir, "outcomes.json"), outcomes.join("\n") + "\n");

  return { report, reportPath, outDir };
}

module.exports = { mergeShards, NoShardReportsError, IncompleteShardsError, ORDER, EXIT };
