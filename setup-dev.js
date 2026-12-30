#!/usr/bin/env node
/**
 * 开发环境安装 / 同步：把开发与门禁需要的东西装到**项目内**（platform/<os>/ 与 .tools/）。
 * 管：项目内 Rust 工具链、Rust 组件、交叉 target、供应链工具；运行前提工具链（Python / Node / C-C++；Windows 另含 PowerShell 7）经 env.js 统一引导（与 Rust 同等待遇）；--check 只读校验、--offline 不下载。
 * 不管：条目清单（dev-tools.js，唯一真相）；产品运行期的 provision（最终用户仍由产品自己补齐）。
 * 用法：node setup-dev.js [--check] [--strict] [--yes] [--offline] [--required-only]
 * 约束：--required-only 只装必装项（PR 质量车道用）；可选项 = 手动覆盖率 / 交叉检查，CI 另有覆盖或 skip-platform。
 * 约束：required: false 的条目（交叉 target、覆盖率工具）缺了不阻断 --check；--strict 要求清单全齐。
 * 约束：只写项目内（RUSTUP_HOME / CARGO_HOME / .tools）；不碰系统 ~/.rustup、~/.cargo。
 */
"use strict";
const { spawnSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const env = require("./env.js");
const DEV = require("./dev-tools.js");

// 入口 re-exec：项目内 node 在场就用它跑本入口（宿主 node 只点火）；被 require 时不触发。
if (require.main === module) env.reexecProjectNode();

const ROOT = __dirname;
const CHECK = process.argv.includes("--check");
const STRICT = process.argv.includes("--strict");
const YES = process.argv.includes("--yes");
const OFFLINE = process.argv.includes("--offline");
const REQUIRED_ONLY = process.argv.includes("--required-only");
// 宿主 key 取 env.js 那一处推导：交叉 target 该不该装由它判（见下面的 hosts 过滤）。
const OS_KEY = env.osKey;

const log = (m) => console.log("[setup-dev] " + m);
const bad = (m) => console.error("[setup-dev] " + m);
const die = (m) => { bad(m); process.exit(1); };

/** 跑一条命令（继承输出）。 */
function run(cmd, args, e) {
  const r = spawnSync(cmd, args, { cwd: ROOT, env: e, stdio: "inherit" });
  if (r.error) die(cmd + " 无法执行：" + r.error.message);
  return r.status === 0;
}
/** 跑一条命令并收输出（只读探测用）。 */
function probe(cmd, args, e) {
  const r = spawnSync(cmd, args, { cwd: ROOT, env: e, encoding: "utf8" });
  return { ok: !r.error && r.status === 0, text: ((r.stdout || "") + (r.stderr || "")).trim() };
}
function lines(text) {
  return text.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
}
function installedComponents(e) {
  return new Set(lines(probe("rustup", ["component", "list", "--installed"], e).text));
}
function componentPresent(set, name, listed) {
  const names = [listed, name].filter(Boolean);
  return [...set].some((line) => names.some((n) => line === n || line.startsWith(n + "-")));
}
function installedTargets(e) {
  return new Set(lines(probe("rustup", ["target", "list", "--installed"], e).text));
}
function probeRunnable(name, e) {
  const candidates = name === "python" ? ["python", "python3"] : [name];
  for (const c of candidates) {
    const args = name === "python" ? ["-c", "print(1)"] : ["--version"];
    if (probe(c, args, e).ok) return c;
  }
  return null;
}

(async () => {
  if (CHECK && !env.findProjectCargo()) {
    bad("项目内工具链缺失：platform/<os>/cargo/bin/cargo 不在。跑 node setup-dev.js 装进项目内。");
    process.exit(1);
  }
  const ready = CHECK ? env.resolve({ requireProject: true }) : await env.ensureProject({ yes: YES });
  if (!ready) die("项目内工具链不可用（platform/<os>/）：先 node setup-dev.js --yes");
  const e = ready.env;
  log("项目内工具链：" + ready.cargo);
  // 运行前提工具链（Python / Node）已由 env.js 统一引导装进项目内（下载源与版本在 dependencies.yaml）；
  // 产品 provision 仍是运行期用户的补齐入口，两条路共用同一份清单与 active.json 登记。
  const tcFacts = (ready.toolchains || []).map((t) => t.id + " " + t.version).join("、");
  const tcMissing = ready.toolchainMissing || [];
  log("运行前提工具链：" + (tcFacts || "(未登记)") +
    (tcMissing.length ? "；缺 " + tcMissing.join("、") + "（node env.js setup --yes 可补齐）" : ""));

  const comps = installedComponents(e);
  const targets = installedTargets(e);
  const missing = [];
  // required 缺省为 true：清单里没写 required 的条目按必装处理，新增条目不会静默变成可选。
  for (const c of DEV.components) {
    if (!componentPresent(comps, c.name, c.listed)) missing.push({ kind: "component", id: c.name, why: c.why, required: c.required !== false });
  }
  // 按宿主过滤：清单的 hosts 声明「该在哪种宿主上装」，本机不在名单里的目标装了也只能永远 env-skip
  // （Apple 目标在非 macOS 宿主、Linux 目标在 Linux 宿主就是宿主三元组自带）。
  // 与 run-tests.js 的 CROSS_TARGETS 同一份过滤口径——同一规则只许在两处按同一清单算，不许各写一遍判据。
  for (const t of DEV.targets) {
    if (!t.hosts.includes(OS_KEY)) {
      log("跳过 target " + t.triple + "（本宿主是 " + OS_KEY + "，清单的 hosts 不含它：装上也验不了）");
      continue;
    }
    if (!targets.has(t.triple)) missing.push({ kind: "target", id: t.triple, why: t.why, required: t.required !== false });
  }
  // 交叉 C 编译器（dev-tools.js 的 zig 段）：建议项——不在场时交叉静态检查只做 cargo check，缺 C 工具链的目标按 env-skip 记账。
  const zigDep = env.devZigDep();
  if (zigDep) {
    const zigReady = env.devZigReady(zigDep);
    log((zigReady ? "交叉 C 编译器在场：" : "交叉 C 编译器不在场：") + "Zig " + zigDep.version + " → " +
      path.relative(ROOT, zigDep.install) + (zigReady ? "" : "（交叉静态检查只做 cargo check）"));
    if (!zigReady) missing.push({ kind: "zig", id: "Zig " + zigDep.version, why: "交叉静态检查：其它平台的 #[cfg] 在本机也能 clippy", required: false });
  }
  for (const c of DEV.crates) {
    // 版本旁证与清单不符（含没有旁证的存量二进制）= 缺：换装成钉住的版本。
    if (!env.devCrateReady({ name: c.name, version: c.version })) missing.push({ kind: "crate", id: c.name, why: c.why, required: c.required !== false });
  }
  // 前端 node 依赖：一次 npm ci 覆盖整组，缺哪个列哪个（npm ci 会清 node_modules 重装，不逐包装）。
  const npmMissing = DEV.npm.filter((pkg) => !fs.existsSync(path.join(ROOT, "node_modules", pkg.name)));
  if (npmMissing.length) {
    missing.push({
      kind: "npm",
      id: npmMissing.map((pkg) => pkg.name).join("、"),
      why: npmMissing.map((pkg) => pkg.why).join("；"),
      required: npmMissing.some((pkg) => pkg.required !== false),
    });
  }
  for (const p of DEV.probe) {
    const found = probeRunnable(p.name, e);
    log((found ? "探测到 " : "缺少（如实提示，相关测试会 env-skip）：") + p.name + (found ? " → " + found : "") + "（" + p.why + "）");
  }

  if (!missing.length) {
    log("开发环境齐备（组件 / target / 工具都在项目内）。");
    process.exit(0);
  }
  const requiredMissing = missing.filter((m) => m.required || STRICT);
  const optionalMissing = missing.filter((m) => !(m.required || STRICT));
  log("缺 " + missing.length + " 项（必装 " + requiredMissing.length + " / 建议 " + optionalMissing.length + "）：");
  for (const m of missing) log("  - " + m.kind + " " + m.id + "（" + m.why + "，" + (m.required || STRICT ? "必装" : "建议") + "）");

  if (CHECK) {
    if (requiredMissing.length) {
      bad("开发环境不齐（必装项缺 " + requiredMissing.length + "）：跑 node setup-dev.js 补齐（或加 --yes 免询问）。");
      process.exit(1);
    }
    log("必装项齐备；可选项目未装：" + optionalMissing.map((m) => m.id).join("、") + "（不阻断，--strict 才要求全齐）。");
    process.exit(0);
  }
  // --required-only：PR 质量车道只装必装项；可选项如实报跳过，不静默。
  const installList = REQUIRED_ONLY ? missing.filter((m) => m.required || STRICT) : missing;
  if (REQUIRED_ONLY) {
    const skippedOptional = missing.filter((m) => !(m.required || STRICT));
    if (skippedOptional.length) log("--required-only：跳过可选项 " + skippedOptional.map((m) => m.id).join("、") + "（手动模式需要时跑 node setup-dev.js --yes 补齐）。");
    if (!installList.length) {
      log("必装项齐备；可选项按 --required-only 跳过。");
      process.exit(0);
    }
  }
  if (OFFLINE) {
    bad("--offline：缺项需要下载，按上面清单手动装（都落项目内）。");
    process.exit(1);
  }
  if (!YES && !process.stdin.isTTY) {
    die("无交互终端：不擅自下载。重跑加 --yes，或按上面清单手动装。");
  }

  for (const m of installList) {
    log("装 " + m.kind + " " + m.id + " ...");
    if (m.kind === "zig") {
      // 可选件：没装成不阻断环境准备，但如实说出来；--strict 才按缺项判失败。
      if (!(await env.ensureDevZig(YES))) {
        if (STRICT) die("交叉 C 编译器没有装好（重跑会续用已校验的归档）：交叉静态检查会退回 cargo check。");
        bad("交叉 C 编译器没有装好：交叉静态检查会退回 cargo check（重跑 setup-dev 可重试）。");
      }
      continue;
    }
    if (m.kind === "npm") {
      const npm = probeRunnable("npm", e);
      if (!npm) {
        bad("没有 npm（随 node 一起装）：前端依赖装不上，T0 前端类型检查会 env-skip。");
        continue;
      }
      log("装前端依赖（一次 npm ci，版本由 package-lock.json 钉）...");
      if (!run(npm, ["ci", "--ignore-scripts", "--no-audit", "--no-fund"], e)) {
        die("npm ci 失败：前端门禁没有结论（node_modules 缺哪些就列哪些）。");
      }
      continue;
    }
    if (m.kind === "crate") {
      // 预编译钉住安装（env.js 的 sha256 闸）；上游无本平台预编译时 env.js 走钉住版本的源码编译退路。
      const ok = await env.ensureDevCrate(m.id, YES, e);
      if (!ok) {
        if (m.required || STRICT) die("装 " + m.id + " 失败（必装项；重跑 node setup-dev.js --yes，项目内不改系统）。");
        bad(m.id + " 没有装好（可选项）：用到它的手动模式会如实报缺。");
      }
      continue;
    }
    const ok =
      m.kind === "component" ? run("rustup", ["component", "add", m.id], e)
      : run("rustup", ["target", "add", m.id], e);
    if (!ok) die("装 " + m.id + " 失败（可单独重跑，项目内不改系统）。");
  }
  log("开发环境同步完成。");
})();
