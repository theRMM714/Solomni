// CI 的 e2e job 入口（契约见 rules/testing/execution-ci.md）：本脚本承担
// L4 端到端那一半。它构建产品、跑编排器，写一份 e2e-report.json 片段；发布 job 用
// tests/ci-merge.mjs 把它并进该平台唯一的 test-report.json。判据与 run-tests.js 的 L4 步骤一致：
// 退出码 0 且输出含 E2E-OK 才算通过；E2E-SKIP 是整段环境跳过（不算通过）。构建失败、报告缺失都算失败，不静默跳过。
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import envLayer from "../env.js";

const require = createRequire(import.meta.url);
const markers = require("./lib/markers.js");
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// 入口 re-exec：项目内 node 在场就用它跑本入口（宿主 node 只点火），编排器随之统一。
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) envLayer.reexecProjectNode();
const IS_WIN = process.platform === "win32";
const EXE = IS_WIN ? "solomni.exe" : "solomni";
const BIN = path.join(ROOT, "target", "debug", EXE);
const LOG_DIR = path.join(ROOT, "target", "test-logs");
const REPORT = path.join(ROOT, "target", "e2e-report.json");
fs.mkdirSync(LOG_DIR, { recursive: true });

// 输出走文件而不是管道：受限环境里"用管道抓子进程输出"会 EPERM（与 run-tests.js 的 sh 同一条约束）。
// 环境与门禁同源（proc.buildEnv：env.js 解析 + 项目内工具链与 .tools/bin 前置 + 临时钉项目内 + 真机围栏开关）：
// 编排器与产品都从围栏开关判断能不能真写 ACL / 建容器 profile，不带就等于把真机 e2e 悄悄降成安全模式。
// 本地请用 node run-tests.js --fence-live。
const ENV = require("./lib/proc.js").create({ root: ROOT, fenceLive: true }).buildEnv();

function run(cmd, args, logName, timeoutMs, extraEnv) {
  const logFile = path.join(LOG_DIR, logName);
  const fd = fs.openSync(logFile, "w");
  process.stdout.write("    实时日志：" + path.relative(ROOT, logFile) + "\n");
  const env = Object.assign({}, ENV, extraEnv || {});
  const r = spawnSync(cmd, args, { cwd: ROOT, env, stdio: ["ignore", fd, fd], timeout: timeoutMs || 0 });
  fs.closeSync(fd);
  return { code: r.error ? -1 : r.status, out: fs.readFileSync(logFile, "utf8"), error: r.error ? String(r.error.message) : null };
}

/** 探针级跳过（trim 后行首 [探针]），与 run-tests.js 的 skipsIn 同一口径。 */
const probes = (out) => out.split(/\r?\n/).map((l) => l.trim()).filter((l) => l.startsWith("[探针]"));

function main() {
  let status = "pass";
  let detail = "";
  let raw = null;
  let ms = 0;
  const envSkips = [];
  const steps = [];

  const buildStart = Date.now();
  // 两道硬上限：构建和编排都不能无限挂；到点由本脚本写 fail 报告并让 artifact 有机会上传。
  const build = run("cargo", ["build", "--color", "never"], "e2e-cargo-build.log", 4 * 60 * 1000);
  const buildMs = Date.now() - buildStart;
  envSkips.push(...probes(build.out));
  if (build.code !== 0) {
    status = "fail";
    ms = buildMs;
    detail = "cargo build 失败：" + (build.error || "") + "（日志 target/test-logs/e2e-cargo-build.log）";
    raw = build.out.slice(-800);
  } else if (!fs.existsSync(BIN)) {
    status = "fail";
    ms = buildMs;
    detail = "cargo build 成功但找不到二进制 " + path.relative(ROOT, BIN);
  } else {
    const orchestrator = path.join(ROOT, "tests", "cross-platform", "e2e", "orchestrator.js");
    if (!fs.existsSync(orchestrator)) {
      status = "gap";
      detail = "cross-platform.e2e.not-in-runner（编排尚未迁入）";
    } else {
      // HTTP 驱动与浏览器驱动各起一次编排器：浏览器驱动必须独占夹具与端口，不能串在同一次编排里。
      const runLeg = (label, logName, driver, timeoutMs) => {
        const start = Date.now();
        const r = run(
          process.execPath,
          [orchestrator],
          logName,
          timeoutMs,
          driver ? { E2E_DRIVER: driver } : null
        );
        const legMs = Date.now() - start;
        envSkips.push(...probes(r.out));
        const legOk = r.code === 0 && r.out.includes(markers.TEXT.E2E_OK);
        // 全量跳过（围栏不可用等）：orchestrator 输出精确标记 E2E-SKIP；这是 env-skip，不是通过。
        const legSkip = r.code === 0 && !legOk && r.out.includes(markers.TEXT.E2E_SKIP);
        // 报告里先放具体的 FAIL 行，再放最后两行（通常是 E2E-FAILED / 围栏回收）；
        // 否则汇总里只剩"failed=1"，看报告的人还得去翻整份日志。
        const failLine = r.out.split(/\r?\n/).find((l) => l.startsWith("FAIL "));
        const legDetail = (r.error ? "超时/起不来：" + r.error + " / " : "") +
          (failLine ? failLine + " / " : "") +
          r.out.trim().split(/\r?\n/).slice(-2).join(" / ");
        if (!legOk && !legSkip) raw = (raw || "") + "\n" + r.out.slice(-800);
        const skipDetail = legSkip ? (probes(r.out).slice(-1)[0] || legDetail) : legDetail;
        return { step: label, status: legOk ? "pass" : legSkip ? "env-skip" : "fail", detail: skipDetail, ms: legMs };
      };
      steps.push(runLeg("L4 端到端", "e2e-orchestrator.log", null, 25 * 60 * 1000));
      // 浏览器旅程：真实 Chromium（系统 Edge/Chrome 优先，缺了自动下载到 target/playwright）。
      steps.push(runLeg("L4 浏览器端到端", "e2e-browser-orchestrator.log", "browser.cjs", 15 * 60 * 1000));
      ms = steps.reduce((n, s) => n + s.ms, 0);
      status = steps.some((s) => s.status === "fail")
        ? "fail"
        : steps.some((s) => s.status === "env-skip")
          ? "env-skip"
          : "pass";
      detail = steps.map((s) => s.step + "=" + s.status).join(" / ");
    }
  }

  // 构建失败或编排未迁入时没有子步骤：补一条，否则 failed 会算成 0。
  if (!steps.length) steps.push({ step: "L4 端到端", status, detail, ms });

  // ms 只量 L4 本体（编排器）：构建是前置，算进来会让"这一步慢不慢"失真；构建耗时单列在 detail 里。
  const report = {
    platform: process.platform,
    arch: process.arch,
    osKey: IS_WIN ? "windows" : process.platform === "darwin" ? "macos" : "linux",
    steps: steps.map((s) => Object.assign({}, s, { detail: s.detail + "（构建 " + (buildMs / 1000).toFixed(1) + "s）" })),
    envSkips,
    failed: steps.filter((s) => s.status === "fail").length,
    quality: { failed: 0, steps: [] },
  };
  fs.mkdirSync(path.dirname(REPORT), { recursive: true });
  fs.writeFileSync(REPORT, JSON.stringify(report, null, 2));

  console.log("");
  console.log("=== L4 端到端（" + process.platform + " " + process.arch + "）===");
  for (const s of steps) console.log("  " + s.status.padEnd(13) + " " + s.step.padEnd(16) + " " + s.detail);
  if (raw) console.log(raw);
  if (status === "fail") {
    console.log("TEST-REPORT-FAIL");
    process.exit(1);
  }
  // gap = 编排还没迁入：如实记缺口，不冒用"端到端完成"的标记（与 run-tests.js 的 gap 语义一致）。
  if (status === "pass") console.log(markers.TEXT.E2E_OK);
  else console.log("[gap] L4 端到端未跑（编排未迁入）");
}

main();
