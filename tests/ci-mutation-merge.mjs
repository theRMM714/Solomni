// 合并突变测试的分片结果（每个分片一个 job，见 .github/workflows/mutants.yml）。
// 逻辑在 tests/lib/mutation-merge.js（自检直接调它）；本入口只管退出码：
// 一片报告都没有 = 分片没跑起来；缺片 = 某片超时/被取消没写报告。两者都必须红——否则发布环节会把 ci-mutation 的上一份结论清掉或换成失真结论。
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const { mergeShards, NoShardReportsError, IncompleteShardsError } = require("./lib/mutation-merge.js");

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

try {
  const { report, reportPath } = mergeShards(ROOT);
  console.log("[突变合并] " + report.shards + " 个分片 → " + report.status);
  for (const s of report.shardReports) console.log("  " + (s.shard || "0/1") + " " + s.status + "：" + (s.summary || "无摘要"));
  console.log("[突变合并] 报告 " + path.relative(ROOT, reportPath));
} catch (e) {
  if (e instanceof NoShardReportsError) {
    console.log("::error title=突变分片缺失::" + e.message);
  } else if (e instanceof IncompleteShardsError) {
    console.log("::error title=突变分片不齐::" + e.message);
  } else {
    console.log("::error title=突变报告合并失败::" + String(e && e.message ? e.message : e).slice(0, 300));
  }
  process.exit(1);
}
