// 突变测试入口（手动抽查 + 每周一定时；契约见 rules/testing/execution-ci.md 的「突变测试工作流」）。
// 范围不在这里维护：各单元在 `tests/specs/<unit>.yaml` 的 `mutation` 块里自己声明（`tests/lib/mutation.js` 收集与校验）。
// 测试命令固定「只跑 bin + 串行」——串行便于逐条变异单独复现，与门禁的默认并行无关。
// 本入口只作调查：不写 TEST-REPORT-*，不参与验收。
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const envLayer = require("../env.js");
const mutation = require("./lib/mutation.js");

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const LOG_DIR = path.join(ROOT, "target", "logs");
const REPORT = path.join(ROOT, "target", "mutation-report.json");
fs.mkdirSync(LOG_DIR, { recursive: true });
// cargo-mutants 只建 --output 的最后一级目录：先在每次运行前准备好父目录，免得多包输出路径建不出来。
const MUTANTS_OUT = path.join(ROOT, "mutants.out");
fs.rmSync(MUTANTS_OUT, { recursive: true, force: true });
fs.mkdirSync(MUTANTS_OUT, { recursive: true });

const argOf = (name) => {
  const hit = process.argv.slice(2).find((a) => a.startsWith("--" + name + "="));
  return hit ? hit.slice(name.length + 3) : "";
};
const scope = (argOf("scope") || process.env.MUTATION_SCOPE || "weekly").trim();
// 只有 scope=unit 才记单元名：报告键是「单元」而不是「范围+单元」。
const unit = scope === "unit" ? (argOf("unit") || process.env.MUTATION_UNIT || "").trim() : "";
// 180 而非 60：宽泛的变异会让近千条串行测试大量失败，60 秒会在跑完前被误判 timeout。
const timeout = process.env.MUTATION_TIMEOUT_SECS || "180";

const die = (m) => {
  console.error("[突变] " + m);
  process.exit(2);
};
// 分片：k/n（k 从 0 起，cargo-mutants 要求 k<n），把同一范围的变异体均分到 n 个 job 上并行（单个范围已超过 GitHub 的 6 小时 job 上限）。
const shard = process.env.MUTATION_SHARD || "0/1";
if (!/^\d+\/\d+$/.test(shard)) die("MUTATION_SHARD 只认 k/n 形式（如 1/4），收到：" + shard);
const [shardIndex, shardCount] = shard.split("/").map(Number);
if (!(shardCount >= 1 && shardIndex >= 0 && shardIndex < shardCount)) die("MUTATION_SHARD 越界（k 须满足 0<=k<n）：" + shard);
const sharded = shardCount > 1;

const plan = mutation.collect(ROOT, { scope, unit });
if (plan.problems.length) die("突变声明有问题：\n  - " + plan.problems.join("\n  - "));
const files = plan.files;

// 与门禁同一份环境解析：借用系统工具链可以，但 CARGO_HOME/临时目录仍钉在项目内（不许写它的 home）。
const resolvedEnv = envLayer.resolve();
const childEnv = Object.assign({}, resolvedEnv ? resolvedEnv.env : process.env);
envLayer.pinTemp(childEnv);

/** cargo metadata 只读：按 manifest_path 把声明文件归到真正拥有它的 package（不能按路径手猜）。 */
function workspacePackages() {
  const r = spawnSync("cargo", ["metadata", "--no-deps", "--format-version", "1", "--offline"], {
    cwd: ROOT, env: childEnv, encoding: "utf8", maxBuffer: 64 * 1024 * 1024, timeout: 5 * 60 * 1000,
  });
  if (r.error) die("读 cargo metadata 失败：" + String(r.error.message || r.error));
  if (r.status !== 0) die("读 cargo metadata 失败（exit " + r.status + "）：" + String(r.stderr || "").split(/\r?\n/).slice(-3).join(" "));
  try {
    return JSON.parse(r.stdout).packages || [];
  } catch (e) {
    return die("cargo metadata 输出读不懂：" + String(e && e.message ? e.message : e));
  }
}

let groups;
try {
  groups = mutation.groupFilesByPackage(files, workspacePackages(), ROOT);
} catch (e) {
  die("突变文件分不到 package：" + String(e && e.message ? e.message : e));
}

const label = scope + (unit ? ":" + unit : "");
const base = "mutation-" + scope + (unit ? "-" + unit : "");
const t0 = Date.now();
const parts = [];
process.stdout.write("[突变] 范围 " + label + "（" + plan.units.map((u) => u.unit + "×" + u.files.length).join("、") + "），分片 " + shard + "，文件 " + files.length + " 个\n");

// 根 Cargo.toml 同时是 [workspace] 与 [package]：cargo-mutants 默认只测根 package，
// 所以按 package 逐组调用（--package），每组的测试目标也各自指定——--bin solomni 不能套到 kernel crate 上。
for (const group of groups) {
  const pkg = group.package.name;
  let targetArgs;
  try {
    targetArgs = mutation.testArgsForPackage(pkg);
  } catch (e) {
    die(String(e && e.message ? e.message : e));
  }
  const args = ["mutants", "--package", pkg, "--in-place", "--timeout", timeout, "--build-timeout", String(Number(timeout) * 2),
    "--output", path.join("mutants.out", pkg)];
  for (const f of group.files) args.push("-f", f);
  if (sharded) args.push("--shard", shard);
  // 串行便于逐条变异单独复现；只跑选定的测试目标，不把 T3/T4 真进程用例拖进每个变异体。
  args.push("--", ...targetArgs, "--", "--test-threads=1");

  const logFile = path.join(LOG_DIR, base + (sharded ? "-shard-" + shardIndex + "-of-" + shardCount : "") + "-" + pkg + ".log");
  process.stdout.write("[突变] " + pkg + " 命令：cargo " + args.join(" ") + "\n");
  const fd = fs.openSync(logFile, "w");
  const r = spawnSync("cargo", args, { cwd: ROOT, env: childEnv, stdio: ["ignore", fd, fd] });
  fs.closeSync(fd);
  const out = fs.readFileSync(logFile, "utf8");
  const exitCode = r.error ? -1 : r.status;
  const status = mutation.statusOfExitCode(exitCode);
  const summary = (out.split(/\r?\n/).find((l) => /mutants? tested in/.test(l)) || "").trim();
  parts.push({ package: pkg, exitCode, status, summary, log: path.relative(ROOT, logFile), files: group.files });
}

// 多包一个分片只产一份 report：状态取最坏，退出码用同一张表折回。
const status = mutation.worstStatus(parts.map((p) => p.status));
const exitCode = mutation.EXIT_BY_STATUS[status];
const summary = parts.length === 1
  ? parts[0].summary
  : parts.map((p) => p.package + "：" + (p.summary || p.status)).join("；");

const report = {
  scope,
  unit: unit || null,
  units: plan.units,
  shard,
  shards: shardCount,
  files,
  timeoutSecs: Number(timeout),
  exitCode,
  status,
  summary,
  ms: Date.now() - t0,
  log: parts.map((p) => p.log),
  packages: parts,
};
fs.writeFileSync(REPORT, JSON.stringify(report, null, 2));
for (const p of parts) console.log("[突变] " + p.package + " " + p.status + "：" + (p.summary || "见日志 " + p.log));
console.log("[突变] " + status + "（exit " + exitCode + "）：" + (summary || "见日志"));
console.log("[突变] 报告 " + path.relative(ROOT, REPORT) + "；结果目录 mutants.out/<package>/mutants.out/；本次只作调查，不参与 TEST-REPORT-ACCEPTED");
if (exitCode === 0) {
  console.log("MUTATION-OK");
  process.exit(0);
}
console.log("MUTATION-FOUND");
process.exit(1);
