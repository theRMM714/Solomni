#!/usr/bin/env node
/**
 * Solomni 启动器：环境就绪 -> 构建 -> 运行（默认 CLI；--web 进 Web）。业务逻辑不在这里。
 * 环境（工具链在哪、环境怎么拼、缺了怎么装）全部交给 env.js —— 本文件只做编排。
 * 跨平台：node start.js [--web] [--port <port>] [--release] [--root <dir>]；-test 转测试入口。
 */
"use strict";
const { spawnSync } = require("child_process");
const path = require("path");
const fs = require("fs");
const env = require("./env.js");

// 入口 re-exec：项目内 node 在场就用它跑启动器（宿主 node 只点火）；被 require 时不触发。
if (require.main === module) env.reexecProjectNode();

const ROOT = __dirname;
const IS_WIN = process.platform === "win32";
const EXE = IS_WIN ? "solomni.exe" : "solomni";
const RELEASE = process.argv.includes("--release");
const PROFILE = RELEASE ? "release" : "debug";
const BIN = path.join(ROOT, "target", PROFILE, EXE);

// 产品运行期间 Ctrl+C 不退出本进程：事件发给控制台里的每个进程，产品自己处理（Web 模式下是「回到 CLI」）；
// 本进程一退，libuv 的作业对象会连带把子进程直接杀掉（TerminateProcess），产品来不及撤视图盘，
// Explorer 里就留下一个盘符。构建期与测试期不接管——那时 Ctrl+C 就该立刻停下。
let held = [];
function holdConsole() {
  if (held.length) return;
  for (const sig of ["SIGINT", "SIGBREAK"]) {
    const ignore = () => {};
    process.on(sig, ignore);
    held.push([sig, ignore]);
  }
}
function releaseConsole() {
  for (const [sig, ignore] of held) process.removeListener(sig, ignore);
  held = [];
}

const log = (m) => console.log("[start] " + m);
const die = (m) => { console.error("[start] " + m); process.exit(1); };

function binLocked(p) {
  // Windows 不允许打开正在运行的可执行文件写：这个探针判断是否还有另一个实例占着二进制。
  // POSIX 没有这种锁，直接报 false。
  if (!fs.existsSync(p)) return false;
  try {
    const fd = fs.openSync(p, "r+");
    fs.closeSync(fd);
    return false;
  } catch (e) {
    return true;
  }
}

function runTests(cargoEnv) {
  // 测试总入口（见 TESTING.md）：环境已备好，交给 run-tests.js 逐层跑。
  log("running the test battery (node run-tests.js)");
  const r = spawnSync(process.execPath, [path.join(ROOT, "run-tests.js")], {
    cwd: ROOT,
    stdio: "inherit",
    env: cargoEnv,
  });
  if (r.error) die("tests failed to start: " + r.error.message);
  process.exitCode = r.status === null ? 1 : r.status;
}

/** 目的：target 下是否有任何文件比 cutoff 新——用来判断 guest CLI 产物是否落后于源码。 */
function filesNewerThan(target, cutoff) {
  let st;
  try { st = fs.statSync(target); } catch (_) { return false; }
  if (st.isFile()) return st.mtimeMs > cutoff;
  if (!st.isDirectory()) return false;
  for (const e of fs.readdirSync(target, { withFileTypes: true })) {
    if (filesNewerThan(path.join(target, e.name), cutoff)) return true;
  }
  return false;
}

/** 目的：guest CLI 产物是否落后于当前源码；只会在现有产物上做，不负责创建。 */
function guestCliStale(artifact) {
  let builtAt;
  try { builtAt = fs.statSync(artifact).mtimeMs; } catch (_) { return true; }
  const inputs = ["src", "Cargo.toml", "Cargo.lock", "build-guest-cli.js"];
  return inputs.some((p) => filesNewerThan(path.join(ROOT, p), builtAt));
}

function ensureGuestCli(cargoEnv) {
  // 只有已经装了虚拟机 guest 才需要 guest CLI；没有 guest 的产品启动不为此多做一次交叉构建。
  const artifact = path.join(ROOT, "data", ".vm", "guest-cli", "solomni");
  const exists = fs.existsSync(artifact);
  if (exists && !guestCliStale(artifact)) return;
  const guests = path.join(ROOT, "data", ".vm", "guest");
  let provisioned = false;
  try {
    provisioned = fs.existsSync(guests) && fs.readdirSync(guests).length > 0;
  } catch (_) {}
  if (!provisioned) return;
  log((exists ? "guest CLI is stale; rebuilding" : "building VM guest CLI (Linux solomni work client)...") + " ...");
  const args = [path.join(ROOT, "build-guest-cli.js")];
  if (process.argv.includes("--yes")) args.push("--yes");
  const r = spawnSync(process.execPath, args, { cwd: ROOT, env: cargoEnv, stdio: "inherit" });
  if (r.error) log("guest CLI build could not start: " + r.error.message);
  else if (r.status !== 0) log("guest CLI build failed; VM guest solomni work is unavailable until node build-guest-cli.js succeeds");
}

function run(cargoEnv) {
  // --yes 同时是 env.ensure 的同意开关与产品诊断命令（--provision 等）的确认开关，必须透传；
  // 只把构建档位参数留给启动器自己。
  const pass = process.argv.slice(2).filter((a) => a !== "--release");
  // 根目录只由 --root 或 cwd 决定（这里 cwd 就是仓库根）：位置参数在命令表上一次是命令词表里的词，
  // 塞一个 "." 会被当成命令名（"未知命令或模块 ."）。
  const argv = [BIN].concat(pass);
  log(process.argv.includes("--web")
    ? "starting Web UI (default 127.0.0.1:3081, open http://127.0.0.1:3081)"
    : "starting CLI (type web at the prompt for the Web UI, or start with --web)");
  holdConsole();
  let r;
  try {
    r = spawnSync(argv[0], argv.slice(1), { cwd: ROOT, stdio: "inherit", env: cargoEnv });
  } finally {
    releaseConsole();
  }
  if (r.error) die("run failed: " + r.error.message);
  return r.status === null ? 1 : r.status;
}

(async () => {
  const ready = await env.ensure({ yes: process.argv.includes("--yes") });
  // 运行前提（Python / Node / C-C++）由产品自己补：active.json 不在场时给一次一句话指路，
  // 之后就由产品每次启动如实报缺件与同一条命令（这里不重复 profile 判据）。
  if (!fs.existsSync(path.join(ROOT, ".tools", "toolchains", "active.json"))) {
    log("运行前提未安装：构建后跑 node start.js --provision --ensure=toolchain --yes（产品每次启动也会提示）");
  }
  log("platform " + process.platform + " " + process.arch);
  const cargo = ready.cargo;
  const cargoEnv = ready.env;
  env.pinTemp(cargoEnv); // 临时文件不出项目
  // 版本行带 host：借来的工具链是 msvc 还是 gnu，决定了它需要什么链接器（只打版本号看不出这件事）。
  const v = spawnSync(cargo, ["-vV"], { cwd: ROOT, env: cargoEnv, encoding: "utf8" });
  if (v.error || v.status !== 0) die("cargo not runnable: " + (v.error && v.error.message));
  const vv = (v.stdout || "").trim().split(/\r?\n/);
  log([vv[0], vv.find((l) => l.startsWith("host:")) || ""].filter(Boolean).join(" · "));
  if (process.argv.includes("-test")) {
    runTests(cargoEnv);
    return;
  }
  // 始终交给 cargo 判断哪些是陈旧的（约一秒）；"已有二进制就跳过构建"会让改了源码后仍跑旧二进制。
  if (binLocked(BIN)) {
    log("binary is held by a running Solomni instance - cannot rebuild, starting it as-is.");
    log("close the other window/session to pick up source changes.");
    process.exitCode = run(cargoEnv);
    return;
  }
  log(fs.existsSync(BIN) ? "checking build..." : "binary not found, building (first run is slow)...");
  const args = RELEASE ? ["build", "--release"] : ["build"];
  const b = spawnSync(cargo, args, { cwd: ROOT, env: cargoEnv, stdio: "inherit" });
  if (b.status !== 0) {
    // 只有真的被占用才说占用；编译/链接失败另有原因，别把用户引到无关的方向。
    die(binLocked(BIN)
      ? "build failed: the binary is held by a running Solomni instance - close that window and retry"
      : "build failed: see the cargo output above (toolchain cannot link? run node env.js for the build probe)");
  }

  // 构建可能替换了锁探针刚检查过的文件；用之前再确认一次。
  if (!fs.existsSync(BIN)) die("build reported success but no binary at " + path.relative(ROOT, BIN));
  ensureGuestCli(cargoEnv);
  process.exitCode = run(cargoEnv);
})();
