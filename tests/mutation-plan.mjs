// 突变分片计划：先数「这次要跑多少个变异体」，再把 `--shard k/n` 切成 n 片，输出 GitHub Actions 的 matrix。
// k 从 0 起：cargo-mutants 的 --shard 要求 k<n（k=n 会被拒），所以分片是 0/n…(n-1)/n。
// 为什么不在 workflow 里写死 4 片：片数应当由变异体总数现算（实测单变异体约 67s，135 个/片≈2.5h，自设上限 300min），
// 范围变大时自动加片，范围变小时不浪费 job。
// 只读：不动源码、不写 TEST-REPORT-*。--list 不可用（本机没装 cargo-mutants）时退回固定 --fallback 片并显式告警。
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const envLayer = require("../env.js");
const mutation = require("./lib/mutation.js");

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const OUT = path.join(ROOT, "target", "mutation-plan.json");

const argOf = (name) => {
  const hit = process.argv.slice(2).find((a) => a.startsWith("--" + name + "="));
  return hit ? hit.slice(name.length + 3) : "";
};
const scope = (argOf("scope") || process.env.MUTATION_SCOPE || "weekly").trim();
const unit = scope === "unit" ? (argOf("unit") || process.env.MUTATION_UNIT || "").trim() : "";
const perShard = Math.max(1, Number(argOf("max-per-shard") || process.env.MUTATION_MAX_PER_SHARD || 135));
const fallback = Number(argOf("fallback") || 4);
const asJson = process.argv.slice(2).includes("--json");

const warn = (m) => process.stderr.write("[突变计划] " + m + "\n");

const plan = mutation.collect(ROOT, { scope, unit });
if (plan.problems.length) {
  warn("突变声明有问题：" + plan.problems.join("；"));
  process.exit(2);
}

function listMutants() {
  const resolvedEnv = envLayer.resolve();
  const childEnv = Object.assign({}, resolvedEnv ? resolvedEnv.env : process.env);
  envLayer.pinTemp(childEnv);
  const run = (withJson) => {
    // --workspace 不能漏：根 Cargo.toml 同时有 [workspace] 与 [package] 时 cargo-mutants 默认只选根 package，
    // kernel crate 的 `-f crates/...` 会静默产出 0 个变异体，范围就缩水了。
    const args = ["mutants", "--list", "--workspace"];
    if (withJson) args.push("--json");
    for (const f of plan.files) args.push("-f", f);
    // maxBuffer 必须显式放大：默认 1 MiB 装不下几百个变异体的 JSON，会 ENOBUFS 并悄悄退回固定片数。
    return spawnSync("cargo", args, {
      cwd: ROOT,
      env: childEnv,
      encoding: "utf8",
      timeout: 15 * 60 * 1000,
      maxBuffer: mutation.LIST_MAX_BUFFER,
    });
  };
  let r = run(true);
  // 老版本 cargo-mutants 没有 --list --json：退回纯文本，靠「file:line:col:」行数。
  if (r.status !== 0 && /unexpected argument|unrecognized|unknown argument/i.test(String(r.stderr || ""))) {
    r = run(false);
  }
  if (r.error) {
    const code = String(r.error.code || "");
    if (code === "ENOBUFS") {
      return { total: 0, why: "cargo mutants --list 的输出超过管道缓冲（maxBuffer " + mutation.LIST_MAX_BUFFER + " 字节）" };
    }
    return { total: 0, why: String(r.error.message || r.error) };
  }
  if (r.status !== 0) return { total: 0, why: "cargo mutants --list 退出码 " + r.status + "：" + String(r.stderr || "").split(/\r?\n/).slice(-3).join(" ") };
  const counted = mutation.mutantsByFile(r.stdout);
  return counted.total
    ? { total: counted.total, byFile: counted.byFile, why: "" }
    : { total: 0, byFile: {}, why: "--list 输出里认不出变异体（格式变了？）" };
}

let total = 0;
let why = "";
let byFile = {};
try {
  const listed = listMutants();
  total = listed.total;
  byFile = listed.byFile || {};
  why = listed.why;
} catch (e) {
  why = String(e && e.message ? e.message : e);
}

// 声明了文件但 --list 一个变异体都没有 = 范围缩水（重导出壳 / 漏选 package），必须显式判红；
// 以前只看总数，permission.rs 与 kernel 的五份文件就这样 0 产出而全程无声。
if (total > 0) {
  const zero = mutation.zeroYieldFiles(plan.files, byFile);
  if (zero.length) {
    warn("以下 mutation 声明文件在 --list 中 0 个变异体（重导出壳 / 漏选 package）：\n  - " + zero.join("\n  - "));
    process.exit(2);
  }
}

let shards;
if (total > 0) {
  const n = Math.ceil(total / perShard);
  shards = Array.from({ length: n }, (_, i) => i + "/" + n);
} else if (fallback > 0) {
  warn("数不出变异体，退回固定 " + fallback + " 片" + (why ? "（原因：" + why + "）" : ""));
  shards = Array.from({ length: fallback }, (_, i) => i + "/" + fallback);
} else {
  warn("数不出变异体且禁用回退：" + why);
  process.exit(2);
}

const out = {
  scope,
  unit: unit || null,
  units: plan.units.map((u) => u.unit),
  files: plan.files,
  mutants: total || null,
  maxPerShard: perShard,
  shards,
  // GitHub 的 strategy.matrix 只认对象：分片清单挂在 include 下（数组会被判「A sequence was not expected」）。
  matrix: mutation.matrixOf(shards),
};
fs.mkdirSync(path.dirname(OUT), { recursive: true });
fs.writeFileSync(OUT, JSON.stringify(out, null, 2));
if (asJson) {
  console.log(JSON.stringify(out, null, 2));
} else {
  console.log("[突变计划] 范围 " + scope + (unit ? ":" + unit : "") + "，文件 " + plan.files.length + " 个，变异体 " + (total || "未知") + "，分 " + shards.length + " 片");
  console.log("[突变计划] 分片：" + shards.join(" "));
  console.log("PLAN-MUTANTS=" + (total || 0));
  console.log("PLAN-SHARDS=" + shards.length);
  console.log("[突变计划] 计划写 " + path.relative(ROOT, OUT));
}
