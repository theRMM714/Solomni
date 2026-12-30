#!/usr/bin/env node
/**
 * Solomni 环境层：路径约定（platform/<os>、.tools/）、工具链探测、环境拼装与（征得同意的）项目内安装。
 * 管：工具链在哪、环境怎么拼（Rust / C 链接器与项目内 python/node/cc 的 bin 都前置，宿主 PATH 垫底）、缺了怎么补；
 *   不管：构建、运行、测试编排（那些在 start.js / run-tests.js）。
 * 为什么单独一层：环境是“换机器 / 换开发环境”时唯一要改的地方；启动器与测试入口共用同一份解析，不再各写一遍。
 * 收敛规则：缓存与产物一律落在项目内 platform/<os>/ 与 .tools/（AGENTS.md）；系统工具链可只读借用，但不写它的 home。
 * 完整性：下载源的校验值与**那条链接成对**放在 links.yaml（`<键>.sha256`），不写死在代码里——
 *   分居两处就会腐烂（曾把 URL 升到新版本、忘了改常量：每次下载都判不符 → 删文件 → 重跑）。
 * CLI：node env.js（看状态）/ node env.js setup [--yes]（只建环境）/ node env.js --print-env（机器可读）。
 */
"use strict";
const { spawnSync, spawn } = require("child_process");
const readline = require("readline");
const path = require("path");
const fs = require("fs");
const crypto = require("crypto");

const ROOT = __dirname;
const IS_WIN = process.platform === "win32";
// 平台目录按 OS 区分（windows / macos / linux）；不再让 macOS 借用 linux。
const OS_KEY = IS_WIN ? "windows" : process.platform === "darwin" ? "macos" : "linux";
// 清单里宿主目标的写法（dependencies.yaml 的 toolchain.target / install 路径同一套）。
const ARCH_KEY = process.arch === "x64" ? "x86_64" : process.arch === "arm64" ? "aarch64" : process.arch;
const TARGET_KEY = OS_KEY + "-" + ARCH_KEY;
const PLATFORM_DIR = path.join(ROOT, "platform", OS_KEY);
const P_RUSTUP = path.join(PLATFORM_DIR, "rustup");
const P_CARGO = path.join(PLATFORM_DIR, "cargo");
const TOOLS = path.join(ROOT, ".tools");
const WINLIBS_BIN = path.join(TOOLS, "mingw64", "bin");
// 可携 MinGW 的 binutils（dlltool.exe + as.exe）落在项目内；已有完整 binutils 的机器可以用
// SOLOMNI_MINGW_BIN=<含 dlltool.exe 与 as.exe 的 bin 目录> 指过去，省掉一次 260 MB 下载。
// 校验值不在这里：它与下载源成对放在 links.yaml（winlibs.upstream.asset.sha256）。

const log = (m) => console.log("[env] " + m);
const die = (m) => { console.error("[env] " + m); process.exit(1); };

// 外部连接台账（唯一真相）：项目自用、可能变的外部 URL 都在 links.yaml；下载源的校验值与那条链接
// 成对写在同一份台账里（键 + `.sha256`）。
// 读法只认扁平的"键: 值"（与 tests/gaps.yaml 同一手法）：不引 YAML 依赖；缺键/坏行如实报错。
const LINKS = readLinks(path.join(ROOT, "links.yaml"));

function readLinks(file) {
  if (!fs.existsSync(file)) die("missing links.yaml (external links ledger): " + file);
  const out = {};
  for (const raw of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const m = line.match(/^([A-Za-z0-9_.-]+):\s*(\S+)\s*$/);
    if (!m) die("links.yaml line is not key: value: " + raw);
    if (out[m[1]] !== undefined) die("links.yaml duplicate key: " + m[1]);
    out[m[1]] = m[2];
  }
  return out;
}

function link(key) {
  const v = LINKS[key];
  if (!v) die("links.yaml missing key: " + key);
  return v;
}
// 预检找到的 dlltool 目录；由 ensure() 填，resolve() 拼进 PATH。
let EXTRA_PATH = [];

function envPath(env) {
  // Windows 环境变量名大小写不敏感，但 Node 原样保留：系统里通常是 "Path"。
  // 另写一个 env.PATH 会产生重复键，子进程据此查 as.exe 时 PATH 就坏了。始终顺着已有键读。
  const key = Object.keys(env).find((k) => k.toUpperCase() === "PATH");
  return key ? env[key] : "";
}

function setEnvPath(env, value) {
  const key = Object.keys(env).find((k) => k.toUpperCase() === "PATH") || "PATH";
  env[key] = value;
}

function cargoBin() {
  return path.join(P_CARGO, "bin", IS_WIN ? "cargo.exe" : "cargo");
}

/** 项目内 cargo（唯一默认位置）；不在就返回 null。 */
function findProjectCargo() {
  const p = cargoBin();
  return fs.existsSync(p) ? p : null;
}

let ambientCache = null;
/** 现成环境里的 cargo（项目内缺失时的借用来源；借用只读，缓存与产物仍落项目内）。 */
function findAmbientCargo() {
  if (ambientCache !== null) return ambientCache || null;
  // 直接扫 PATH（不依赖 where/which：受限环境里未必装了它们）。PATH 项可能带外层引号。
  const name = IS_WIN ? "cargo.exe" : "cargo";
  const found = (process.env.PATH || "")
    .split(path.delimiter)
    .map((d) => d.trim().replace(/^"|"$/g, ""))
    .filter(Boolean)
    .map((d) => path.join(d, name))
    .find((p) => { try { return fs.existsSync(p); } catch (e) { return false; } });
  ambientCache = found || "";
  return ambientCache || null;
}

/** 目的：在给定 PATH 上找一个可执行名（不依赖 where/which）；找不到返回 null。 */
function findOnPath(name, pathValue) {
  return (pathValue || process.env.PATH || "")
    .split(path.delimiter)
    .map((d) => d.trim().replace(/^"|"$/g, ""))
    .filter(Boolean)
    .map((d) => path.join(d, name))
    .find((p) => { try { return fs.existsSync(p); } catch (e) { return false; } }) || null;
}

let buildCCCache;
/**
 * 目的：从清单窄读当前平台的 `toolchain.cc.*` 条目——构建期 C 工具链（Linux / macOS 的 Zig）。
 * 为什么读清单：版本、安装路径、下载源在 dependencies.yaml 只有一份；在 JS 里再抄一份必然腐烂。
 * 约束：只认本文件用到的三个字段（install / probe / source）；找不到条目返回 null，由调用方如实报。
 */
function buildCC() {
  if (buildCCCache !== undefined) return buildCCCache;
  buildCCCache = null;
  if (IS_WIN) return null;
  const file = path.join(ROOT, "dependencies.yaml");
  if (!fs.existsSync(file)) return null;
  const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
  const want = "toolchain.cc." + TARGET_KEY;
  let dep = null;
  let inDep = false;
  for (const raw of lines) {
    const line = raw.replace(/\s+#.*$/, "").trim();
    if (!line || line.startsWith("#")) continue;
    const id = line.match(/^-\s+id:\s*(\S+)$/);
    if (id) {
      if (inDep) break; // 只读这一条，下一条开始就停
      if (id[1] === want) { inDep = true; dep = { id: id[1] }; }
      continue;
    }
    if (!inDep) continue;
    const kv = line.match(/^([a-z_]+):\s*(\S+)$/);
    if (kv && (kv[1] === "install" || kv[1] === "probe" || kv[1] === "source" || kv[1] === "version")) {
      dep[kv[1]] = kv[2];
    }
  }
  if (!dep || !dep.install || !dep.probe || !dep.source) return null;
  const install = path.join(ROOT, ...dep.install.split("/"));
  const probe = path.join(ROOT, ...dep.probe.split("/"));
  buildCCCache = {
    id: dep.id,
    source: dep.source,
    version: dep.version || "",
    installRel: dep.install.replace(/\/+$/, ""),
    install,
    probe,
    bin: path.dirname(probe),
  };
  return buildCCCache;
}

let profileCache;
/** 目的：清单里当前目标的基础工具链 tool id（与 Rust 侧 active.json 的 profile 同一套）。 */
function baseToolchainProfile() {
  if (profileCache !== undefined) return profileCache;
  profileCache = [];
  const file = path.join(ROOT, "dependencies.yaml");
  if (!fs.existsSync(file)) return profileCache;
  for (const raw of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
    const m = raw.trim().match(/^-\s+id:\s*toolchain\.([a-z0-9_]+)\.(.+)$/);
    if (m && m[2] === TARGET_KEY && !profileCache.includes(m[1])) profileCache.push(m[1]);
  }
  return profileCache;
}

/** 目的：项目内 Zig cc 是否完整可用——清单的 probe（gcc 包装）与 rustc 要用的 cc 包装都必须在场。 */
function buildCCReady(dep) {
  return !!dep && fs.existsSync(dep.probe) && fs.existsSync(path.join(dep.bin, "cc"));
}

/**
 * 目的：把装好的工具链合并登记进 `.tools/toolchains/active.json`（与产品 provision 共用同一份登记）。
 * 为什么：启动报告、围栏只读根与 env.js 注入都只读 active.json；不登记就会把项目内工具报成宿主回退。
 * 参数：wantedList 形如 [{ id, version, bin: [相对产品根的 bin 目录] }]；缺 id / version / bin 的条目不写。
 * 约束：保留其它工具条目；原子替换；字段已一致时不写盘。
 */
function syncToolchainActive(wantedList) {
  const wanted = wantedList.filter((w) => w && w.id && w.version && Array.isArray(w.bin) && w.bin.length);
  if (!wanted.length) return;
  const file = path.join(TOOLS, "toolchains", "active.json");
  const profile = baseToolchainProfile().slice();
  for (const w of wanted) if (!profile.includes(w.id)) profile.push(w.id);
  let current = null;
  try {
    current = JSON.parse(fs.readFileSync(file, "utf8"));
  } catch (e) {
    current = null;
    if (fs.existsSync(file)) log("active.json 非法，重写为项目内工具登记");
  }
  const usable = current && current.target === TARGET_KEY
    && Array.isArray(current.profile) && Array.isArray(current.tools);
  if (usable) {
    const same = wanted.every((w) => {
      const cur = current.tools.find((t) => t && t.id === w.id);
      return cur && cur.version === w.version
        && Array.isArray(cur.bin) && cur.bin.length === w.bin.length
        && w.bin.every((b, i) => cur.bin[i] === b);
    }) && profile.every((id) => current.profile.includes(id));
    if (same) return;
  }
  const ids = new Set(wanted.map((w) => w.id));
  const doc = {
    target: TARGET_KEY,
    profile: usable ? current.profile.filter((id) => typeof id === "string") : profile.slice(),
    tools: usable
      ? current.tools.filter((t) => t && typeof t === "object" && t.id && !ids.has(t.id))
      : [],
  };
  for (const id of profile) if (!doc.profile.includes(id)) doc.profile.push(id);
  for (const w of wanted) doc.tools.push({ id: w.id, version: w.version, bin: w.bin, env: {} });
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + ".tmp";
  fs.writeFileSync(tmp, JSON.stringify(doc, null, 2) + "\n");
  fs.renameSync(tmp, file);
}

/** 目的：项目内 node 可执行（入口 re-exec 用）；未登记 / 不在场给 null。独立于 cargo 解析。 */
function projectNodeBin() {
  const tc = activeToolchains();
  return tc ? tc.nodeBin : null;
}

/**
 * 目的：fn 执行期间本进程不响应 Ctrl+C / Ctrl+Break，返回后恢复默认。
 * 为什么：控制台事件发给控制台里的每个进程，被 re-exec 的那一层 node 若照默认动作退出，libuv 的作业对象会连带对子进程
 *        TerminateProcess；产品来不及释放视图盘，Explorer 里就留下空盘符（接管逻辑在 start.js 的 run() 里，re-exec 之前不生效）。
 * 约束：只包同步调用——同步期间不跑本进程的事件循环，装监听即可让子进程独享这次中断。
 * 返回：fn 的返回值。
 */
function holdConsoleWhile(fn) {
  const held = [];
  for (const sig of ["SIGINT", "SIGBREAK"]) {
    const ignore = () => {};
    process.on(sig, ignore);
    held.push([sig, ignore]);
  }
  try {
    return fn();
  } finally {
    for (const [sig, ignore] of held) process.removeListener(sig, ignore);
  }
}

/**
 * 目的：入口 re-exec——项目内 node 在场就用它重跑当前入口（宿主 node 只点火，与 cargo 同构）。
 * 为什么：下游所有 process.execPath 都该是项目内 node，门禁结论不再随宿主 node 版本漂。
 * 约束：SOLOMNI_NODE_REEXEC 守卫防循环；项目内 node 缺失 / 与当前同一个 / 起不来都返回 false（调用方照宿主继续）。
 * 返回：false = 未 re-exec；re-exec 发生时直接按子进程退出码退出，不返回。
 */
function reexecProjectNode() {
  if (process.env.SOLOMNI_NODE_REEXEC === "1") return false;
  const node = projectNodeBin();
  if (!node || path.resolve(node) === path.resolve(process.execPath)) return false;
  const r = holdConsoleWhile(() =>
    spawnSync(node, [process.argv[1]].concat(process.argv.slice(2)), {
      stdio: "inherit",
      env: Object.assign({}, process.env, { SOLOMNI_NODE_REEXEC: "1" }),
    }),
  );
  if (r.error) {
    console.error("[env] 项目内 node 起不来（" + r.error.message + "）：照宿主 node 继续");
    return false;
  }
  process.exit(r.status === null ? 1 : r.status);
}

/** 目的：cc 已可用时登记；由 ensure / ensureProject 在返回前调用（status / --print-env 保持只读）。 */
function registerBuildCC() {
  const dep = buildCC();
  if (buildCCReady(dep)) {
    syncToolchainActive([{ id: "cc", version: dep.version, bin: [dep.installRel + "/bin"] }]);
  }
}

/** 目的：拼 PATH 时该放项目内 C 工具链的哪个 bin 目录；没装就返回空。 */
function projectCCBinOnPath() {
  const dep = buildCC();
  return buildCCReady(dep) ? [dep.bin] : [];
}

/**
 * 目的：读 `.tools/toolchains/active.json`，合成项目内工具链的 bin 目录、env 与在场事实。
 * 为什么：python/node/cc 与 Rust 同等待遇——门禁与启动器子进程的 PATH 由这里前置项目内 bin，
 *   不再依赖宿主 PATH 上恰好有什么。判据与产品侧 `src/entry/toolchains.rs` 的 compose 同一套：
 *   target 不符不注入；bin 只认相对普通组件（拒绝对路径 / `..` / `.`）且目录在场；env 收非空键值。
 * 返回：{ bins, env, tools, missing, nodeBin }；active.json 缺失 / 非法 / 目标不符给 null（回退宿主 PATH）。
 */
function activeToolchains() {
  const file = path.join(TOOLS, "toolchains", "active.json");
  let doc;
  try {
    doc = JSON.parse(fs.readFileSync(file, "utf8"));
  } catch (e) {
    return null;
  }
  if (!doc || doc.target !== TARGET_KEY || !Array.isArray(doc.tools) || !Array.isArray(doc.profile)) return null;
  const bins = [];
  const env = {};
  const tools = [];
  const installed = new Set();
  let nodeBin = null;
  const nodeExe = IS_WIN ? "node.exe" : "node";
  for (const t of doc.tools) {
    if (!t || typeof t.id !== "string" || !Array.isArray(t.bin)) continue;
    const ok = [];
    for (const b of t.bin) {
      if (typeof b !== "string" || !b || path.isAbsolute(b)) continue;
      const parts = b.split(/[\\/]/);
      if (parts.some((c) => !c || c === ".." || c === ".")) continue;
      const dir = path.join(ROOT, ...parts);
      try {
        if (fs.statSync(dir).isDirectory()) ok.push(dir);
      } catch (e) { /* 不在场：与产品侧同口径，跳过该 bin */ }
    }
    if (!ok.length) continue;
    for (const [k, v] of Object.entries(t.env || {})) {
      if (String(k).trim() && String(v).trim()) env[k] = String(v);
    }
    // 项目内 node 可执行（入口 re-exec 用）：只在 node 工具自己的 bin 目录里找。
    if (t.id === "node" && !nodeBin) {
      for (const dir of ok) {
        const p = path.join(dir, nodeExe);
        try {
          if (fs.statSync(p).isFile()) { nodeBin = p; break; }
        } catch (e) { /* 试下一个 bin 目录 */ }
      }
    }
    bins.push(...ok);
    installed.add(t.id);
    tools.push({ id: t.id, version: typeof t.version === "string" ? t.version : "" });
  }
  const missing = doc.profile.filter((id) => typeof id === "string" && !installed.has(id));
  const seen = new Set();
  const dedup = bins.filter((b) => (seen.has(b) ? false : (seen.add(b), true)));
  return { bins: dedup, env, tools, missing, nodeBin };
}

/**
 * 目的：判断宿主 PATH 上的 `cc` 能不能真的编译并链接一个空程序。
 * 为什么真编：`cc` 存在不等于能用（macOS 缺 CLT 时是 xcrun 报错、Linux 缺 libc 开发包时找不到 crt1.o）；
 *   只有编译探测失败才值得改用项目内 Zig。
 * 约束：用调用方拼好的环境（PATH 里已有项目内 cc）；产物只落 target/tmp/，探完即删。
 */
function probeHostCC(r) {
  if (IS_WIN) return { ok: true, detail: "" };
  const env = r && r.env ? r.env : process.env;
  const cc = findOnPath("cc", envPath(env));
  if (!cc) return { ok: false, detail: "PATH 上没有 cc" };
  const dir = path.join(ROOT, "target", "tmp", "env-cc-probe-" + process.pid);
  const out = path.join(dir, "probe" + (IS_WIN ? ".exe" : ""));
  try {
    fs.mkdirSync(dir, { recursive: true });
    const p = spawnSync(cc, ["-x", "c", "-", "-o", out], {
      cwd: ROOT, env, input: "int main(void){return 0;}\n", encoding: "utf8", timeout: 30000,
    });
    return { ok: !p.error && p.status === 0, detail: ((p.stderr || "") + (p.stdout || "")).trim() };
  } catch (e) {
    return { ok: false, detail: (e && e.message) || String(e) };
  } finally {
    try { fs.rmSync(dir, { recursive: true, force: true }); } catch (e) { /* 清不掉不影响判定 */ }
  }
}

/** 目的：构建失败是不是"没有可用 C 链接器"——决定给修 C 工具链的提示，还是给修 Rust 的提示。 */
function looksLikeMissingCC(detail) {
  return /linker [`'"]?cc[`'"]? not found|failed to find tool ["']?cc(?:["']|:)|cannot find (?:crt1\.o|-lc)|xcrun: error|invalid active developer path/i
    .test(String(detail || ""));
}

/** 借用系统 cargo 前的第一道探测：跑得起来才值得往下看（rustup proxy 解析不到 toolchain 会失败）。 */
function probeUsable(cargo) {
  try {
    const r = spawnSync(cargo, ["--version"], { stdio: "ignore", timeout: 15000 });
    return !r.error && r.status === 0;
  } catch (e) {
    return false;
  }
}

/** 目的：cargo -vV 的 host 行——借来的到底是哪种口味（msvc / gnu）；顺带留全文给人看。 */
function cargoVv(r) {
  const v = spawnSync(r.cargo, ["-vV"], { cwd: ROOT, env: r.env, encoding: "utf8", timeout: 20000 });
  const text = ((v.stdout || "") + (v.stderr || "")).trim();
  const host = ((text.match(/^host:\s*(\S+)/m) || [])[1]) || "";
  const release = ((text.match(/^release:\s*(\S+)/m) || [])[1]) || "";
  return { ok: !v.error && v.status === 0 && !!host, host, release, detail: text };
}

/** 目的：根 Cargo.toml 的 `rust-version`（项目最低 Rust）；没声明或读不到时给 null。 */
function requiredRustVersion() {
  try {
    const m = fs.readFileSync(path.join(ROOT, "Cargo.toml"), "utf8").match(/^\s*rust-version\s*=\s*"([^"]+)"/m);
    return m ? m[1] : null;
  } catch (e) {
    return null;
  }
}

/** 目的：点分版本比较（`1.101` 与 `1.101.0` 等价）；不是版本号返回 null。 */
function versionTriple(v) {
  const m = String(v || "").trim().match(/^(\d+)(?:\.(\d+))?(?:\.(\d+))?$/);
  return m ? [Number(m[1]), Number(m[2] || 0), Number(m[3] || 0)] : null;
}

/** 目的：借来的 Rust 是否满足项目声明的最低版本；没声明或读不到时不拦。 */
function meetsRustVersion(got, required) {
  const want = versionTriple(required);
  if (!want) return true;
  const have = versionTriple(got);
  if (!have) return false;
  for (let i = 0; i < 3; i++) if (have[i] !== want[i]) return have[i] > want[i];
  return true;
}

/** 输出尾部：错误原文留最后几行，去掉空行（探测器只负责给证据，不负责翻译）。 */
function tail(text, lines) {
  const all = String(text || "").split(/\r?\n/).map((s) => s.trimEnd()).filter(Boolean);
  return all.slice(-(lines || 6)).join("\n");
}

/**
 * 一条可执行的修复步骤：项目内工具链装了一半（下载中断留下的半套）或缺 default 时用。
 * 半套不能靠"再装一次"修：rustup 认为这套已安装、会回 "unchanged"，必须先卸再装。
 */
function repairHint(host, detail) {
  // 缺宿主 C 链接器与"Rust 装了一半"是两回事：前者重装 Rust 修不好，必须指向 C 工具链。
  if (!IS_WIN && looksLikeMissingCC(detail)) {
    const lines = [
      "修复（缺少可用的 C 链接器，不是 Rust 装了一半）：",
      "  1) 装系统 C 工具链：Debian/Ubuntu `sudo apt install build-essential`；Arch `sudo pacman -S gcc`；macOS `xcode-select --install`",
      "  2) 或让项目内自举：node env.js setup --yes（把 Zig cc 装进 .tools，约 51MB）",
    ];
    if (OS_KEY === "macos") {
      lines.push("  macOS 链接系统框架必须有 Xcode Command Line Tools / SDK；Zig 包不含 SDK。");
    }
    return lines.join("\n");
  }
  const toolchain = host ? "stable-" + host : "stable";
  return "修复（半套通常是下载中断留下的）：\n" +
    "  1) RUSTUP_HOME=" + P_RUSTUP + " CARGO_HOME=" + P_CARGO + " rustup toolchain uninstall " + toolchain + "\n" +
    "  2) node env.js setup --yes（重新装进项目内）";
}

/** 目的：项目内那套工具链**真的能构建**才放行；不能就带着修复命令停下（下载中断会留下半套）。 */
function assertProjectBuildable(r) {
  const p = probeBuild(r);
  if (p.ok) return p;
  die("项目内工具链构建不出二进制（host " + (p.host || "读不到") + "）：\n  " +
    (firstError(p.detail) || "构建探测失败") + "\n  " + repairHint(p.host, p.detail));
}

/** 一句能当结论的错误行：优先第一条 error:，否则第一行（摘要里要塞得下，不能只给 "aborting"）。 */
function firstError(text) {
  const all = String(text || "").split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  return all.find((s) => /^error(\[|:)/.test(s)) || all[0] || "";
}

let buildProbe = null;
/**
 * 目的：判断一套工具链**能不能构建出二进制**，而不只是能打印版本。
 * 为什么必须真编：Windows 上 `cargo --version` 能跑、host 却是 msvc 且机器没有 link.exe（没装 VS C++）时，
 *   一链接就报 `linker link.exe not found`。只查版本会把这种工具链当"可用"，借来之后在构建阶段才炸，
 *   入口层还会把它归成"是不是另一个窗口在跑"。
 * 约束：借用 / 显式指定 / 项目内三处都探（下载中断会留下"装了一半"的项目内工具链，同样得当成不可用）；
 *   编译一个空程序并链接，用**同一份**拼好的环境（PATH 里已有 mingw bin）；
 *   每进程只探一次；产物只落 `target/tmp/env-probe-<pid>/`，探完即删。
 * 返回：{ ok, host, detail }（detail = 编译器原文尾部）。
 */
function probeBuild(r) {
  if (buildProbe && buildProbe.cargo === r.cargo) return buildProbe.result;
  const result = probeBuildUncached(r);
  buildProbe = { cargo: r.cargo, result };
  return result;
}

function probeBuildUncached(r) {
  const vv = cargoVv(r);
  if (!vv.ok) return { ok: false, host: vv.host, detail: tail(vv.detail) || "读不到 cargo -vV 的 host" };
  // rustc 与 cargo 同在 bin 目录（rustup proxy 也一样）；找不到才退回 PATH 上的。
  const sibling = path.join(path.dirname(r.cargo), IS_WIN ? "rustc.exe" : "rustc");
  const rustc = fs.existsSync(sibling) ? sibling : "rustc";
  // 目录带 pid：门禁与启动器可能同时跑，互不踩同一份探测产物。
  const dir = path.join(ROOT, "target", "tmp", "env-probe-" + process.pid);
  const src = path.join(dir, "probe.rs");
  const out = path.join(dir, IS_WIN ? "probe.exe" : "probe");
  try {
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(src, "fn main() {}\n");
    const p = spawnSync(rustc, [src, "-o", out], { cwd: ROOT, env: r.env, encoding: "utf8", timeout: 120000 });
    if (p.error) return { ok: false, host: vv.host, detail: p.error.message };
    if (p.status !== 0) return { ok: false, host: vv.host, detail: (p.stderr || "") + (p.stdout || "") };
    return { ok: true, host: vv.host, detail: "" };
  } catch (e) {
    return { ok: false, host: vv.host, detail: (e && e.message) || String(e) };
  } finally {
    try { fs.rmSync(dir, { recursive: true, force: true }); } catch (e) { /* 清不掉不影响判定 */ }
  }
}

function locateDlltool() {
  // 返回 { dir, broken }：broken 列"有 dlltool 但缺汇编器"的半套树（试跑 dlltool 会把好的误判成坏的，所以静态查）。
  // ① 显式指定优先：已有完整 binutils 的机器（例如系统 MSYS2）不必为 dlltool 再下 260 MB。
  const override = process.env.SOLOMNI_MINGW_BIN;
  if (override) {
    if (binutilsReady(override)) return { dir: override, broken: [] };
    return { dir: null, broken: [override + "（SOLOMNI_MINGW_BIN）"] };
  }
  // ② 项目内安装的完整 binutils（.tools/mingw64/bin）。不扫系统目录、不查 PATH。
  if (binutilsReady(WINLIBS_BIN)) return { dir: WINLIBS_BIN, broken: [] };
  if (fs.existsSync(path.join(WINLIBS_BIN, "dlltool.exe"))) return { dir: null, broken: [WINLIBS_BIN] };
  return { dir: null, broken: [] };
}

function binutilsReady(dir) {
  // dlltool 生成导入库时会去拉 GNU 汇编器，所以可用目录需要 dlltool.exe 与 as.exe 同时在场。
  // 静态检查是刻意的：试跑 dlltool 在 Windows 上会把好的 winlibs 误判成坏的。
  if (!dir) return false;
  return fs.existsSync(path.join(dir, "dlltool.exe")) && fs.existsSync(path.join(dir, "as.exe"));
}

/** 目的：拼 PATH 时该放哪个 bin 目录——显式指定（可用）优先，其次项目内那份。 */
function mingwBinOnPath() {
  const o = process.env.SOLOMNI_MINGW_BIN;
  if (o && binutilsReady(o)) return [o];
  return fs.existsSync(WINLIBS_BIN) ? [WINLIBS_BIN] : [];
}

function composeEnv(cargo, source) {
  const env = Object.assign({}, process.env);
  // 缓存与安装产物一律落项目内：无论借用系统工具链还是用项目内工具链，CARGO_HOME 都指项目内。
  const cargoHome = process.env.SOLOMNI_CARGO_HOME || P_CARGO;
  env.CARGO_HOME = cargoHome;
  // RUSTUP_HOME 只在用项目内工具链时指项目内；借用系统 rustup proxy 时必须保留系统的（靠它找 toolchain），
  // 且约定只读——门禁不跑会写它的 rustup 变更命令。
  if (source !== "ambient") {
    env.RUSTUP_HOME = process.env.SOLOMNI_RUSTUP_HOME || P_RUSTUP;
  }
  // 项目内工具链（python/node/cc）与 Rust 同等待遇：bin 前置、宿主 PATH 垫底如实回退。
  const tc = activeToolchains();
  const front = [path.join(cargoHome, "bin"), path.dirname(cargo)]
    .concat(tc ? tc.bins : [])
    .concat(EXTRA_PATH)
    .concat(IS_WIN ? mingwBinOnPath() : projectCCBinOnPath())
    .filter(Boolean);
  const seen = new Set();
  const dedup = front.filter((p) => (seen.has(p) ? false : (seen.add(p), true)));
  setEnvPath(env, dedup.concat([envPath(env)].filter(Boolean)).join(path.delimiter));
  if (tc) for (const [k, v] of Object.entries(tc.env)) env[k] = v;
  return env;
}

/**
 * 把临时目录钉进项目内（缓存/临时不出项目；崩了也留在项目内，可检测可清）。
 * 由入口层在建/跑之前调用，保持 resolve() 无副作用。返回钉住的目录；建不了返回 null（退回系统临时目录）。
 */
function pinTemp(env) {
  const dir = path.join(ROOT, "target", "tmp");
  try {
    fs.mkdirSync(dir, { recursive: true });
  } catch (e) {
    return null;
  }
  env.TMPDIR = dir;
  env.TMP = dir;
  env.TEMP = dir;
  return dir;
}

/**
 * 解析当前环境（不联网、不询问、无副作用）。
 * 覆盖口：SOLOMNI_CARGO / SOLOMNI_CARGO_HOME / SOLOMNI_RUSTUP_HOME（仍不静默用系统安装）。
 * requireProject = true 时只认项目内 / 显式指定，没有就返回 null（交给 ensure 安装）。
 */
function resolve(opts) {
  const requireProject = !!(opts && opts.requireProject);
  let cargo = null;
  let source = "";
  if (process.env.SOLOMNI_CARGO) {
    cargo = process.env.SOLOMNI_CARGO;
    if (!fs.existsSync(cargo)) die("SOLOMNI_CARGO 指向的文件不存在：" + cargo);
    source = "override";
  } else {
    const pc = findProjectCargo();
    if (pc) { cargo = pc; source = "project"; }
  }
  if (!cargo) {
    if (requireProject) return null;
    const ac = findAmbientCargo();
    if (!ac || !probeUsable(ac)) return null;
    cargo = ac;
    source = "ambient";
  }
  const tc = activeToolchains();
  return {
    osKey: OS_KEY,
    platformDir: PLATFORM_DIR,
    toolsDir: TOOLS,
    mingwBin: WINLIBS_BIN,
    cargo,
    cargoHome: process.env.SOLOMNI_CARGO_HOME || P_CARGO,
    rustupHome: process.env.SOLOMNI_RUSTUP_HOME || P_RUSTUP,
    source,
    extraPath: EXTRA_PATH.slice(),
    // 项目内 node 可执行（入口 re-exec 用）与工具链在场事实；未登记给 null / 空表。
    nodeBin: tc ? tc.nodeBin : null,
    toolchains: tc ? tc.tools : [],
    toolchainMissing: tc ? tc.missing : [],
    toolchainEnv: tc ? tc.env : {},
    env: composeEnv(cargo, source),
  };
}

/**
 * 确保**项目内**工具链就绪（**开发环境专用**：开发统一用项目内工具链，产物留项目内）。
 * 没有就装进项目；有就直接用。返回 resolve 的结果（source = project）。
 * 与 ensure() 的区别：ensure() 会借用系统工具链（运行环境照旧），这里不借用。
 */
async function ensureProject(opts) {
  const yes = !!(opts && opts.yes);
  if (!findProjectCargo()) {
    await installRust({ yes });
  }
  let r = resolve({ requireProject: true });
  if (!r) die("项目内工具链装好了却仍找不到 cargo（platform/<os>/cargo/bin）");
  // 宿主 C 链接器不可用时才自举项目内 Zig；能构建就完全不下载。
  if (!probeBuild(r).ok && !IS_WIN && !probeHostCC(r).ok) {
    await ensureBuildCC(yes);
    buildProbe = null; // 安装前的构建失败结论不能复用
    r = resolve({ requireProject: true });
    if (!r) die("项目内工具链装好了却仍找不到 cargo（platform/<os>/cargo/bin）");
  }
  assertProjectBuildable(r);
  const tcMissing = await ensureRuntimeToolchains(yes);
  registerInstalledToolchains();
  r = resolve({ requireProject: true });
  if (!r) die("项目内工具链装好了却仍找不到 cargo（platform/<os>/cargo/bin）");
  if (tcMissing.length) log("toolchains still missing: " + tcMissing.join(", ") + "（node env.js setup --yes 可补齐）");
  return r;
}

/**
 * 保证环境就绪（缺**可用**工具链时征求同意后装进项目内），返回 resolve 的结果。
 * 借用门槛是"能构建"（见 probeBuild）：能打印版本但链接不了的工具链不算可用——这是本机踩过的坑。
 * 无交互终端且没给 --yes 时不做任何安装，如实报错并给手动步骤（不挂着等输入）。
 */
async function ensure(opts) {
  const yes = !!(opts && opts.yes);
  let r = resolve({});
  let host = "";
  if (r && r.source === "ambient") {
    let p = probeBuild(r);
    host = p.host;
    let ccBootstrapped = false;
    // 宿主 Rust 能跑却缺 C 链接器：先补项目内 Zig，再决定借不借——别白白多装一套 Rust。
    if (!p.ok && !IS_WIN && !probeHostCC(r).ok) {
      ccBootstrapped = await ensureBuildCC(yes);
      if (ccBootstrapped) {
        buildProbe = null;
        const again = resolve({});
        if (again && again.source === "ambient") {
          const retry = probeBuild(again);
          if (retry.ok) { r = again; p = retry; host = retry.host; }
        }
      }
    }
    if (p.ok) {
      const need = requiredRustVersion();
      if (!meetsRustVersion(p.release, need)) {
        log("borrowed Rust " + (p.release || "(no release)") + " is older than rust-version " + need +
          " (host " + p.host + "): installing project-local toolchain instead");
        r = null;
        host = "";
      } else {
        log("borrowed Rust can build: host " + p.host);
      }
    } else {
      // 借用是只读的；借来的东西构建不出来就等于没有工具链，明说原因再走安装流程。
      console.error("[env] 借用不成立：这套 cargo 能打印版本，却构建不出二进制。");
      console.error("[env]   source " + r.cargo);
      console.error("[env]   host   " + (p.host || "(读不到)"));
      for (const line of [firstError(p.detail)].concat(tail(p.detail, 4).split("\n")).filter(Boolean)) console.error("[env]   " + line);
      if (!IS_WIN && !probeHostCC(r).ok && !ccBootstrapped) {
        die("借用不成立：宿主 Rust 存在，但没有可用的 C 链接器；项目内自举未完成。\n  见上面的两条路，完成后重跑。");
      }
      console.error("[env] 不借用它：按下面的流程装项目内工具链（Windows 用 GNU，不需要 Visual Studio）。");
      r = null;
      host = "";
    }
  } else if (r && r.source === "override") {
    // 显式指定压倒一切（与 SOLOMNI_MINGW_BIN 同一口径），但把探测结果如实说出来。
    let p = probeBuild(r);
    host = p.host;
    if (!p.ok && !IS_WIN && !probeHostCC(r).ok) {
      if (await ensureBuildCC(yes)) {
        buildProbe = null;
        const again = resolve({});
        if (again) { r = again; p = probeBuild(r); }
      }
    }
    if (!p.ok) log("注意：SOLOMNI_CARGO 指定的工具链构建不出二进制（host " + (p.host || "读不到") + "）：仍按显式指定使用。");
  }
  if (!r) {
    await installRust({ yes });
  }
  // 先验工具链能不能构建，再谈 dlltool：半套的项目内工具链要当场停下，别再多下一份 MinGW。
  let ready = resolve({});
  if (!ready) die("environment not ready: no usable cargo (project or PATH)");
  if (ready.source === "project") {
    // 项目内 Rust 没有自带链接器：宿主 cc 不可用时先把项目内 Zig 装好，再验构建。
    if (!probeBuild(ready).ok && !IS_WIN && !probeHostCC(ready).ok) {
      await ensureBuildCC(yes);
      buildProbe = null;
      ready = resolve({});
      if (!ready) die("environment not ready: no usable cargo (project or PATH)");
    }
    assertProjectBuildable(ready);
  }
  if (IS_WIN) {
    // dlltool 只服务 GNU 目标（windows-sys 的 raw-dylib 要它）；借到能链接的 msvc 工具链时不需要它。
    if (!host) host = cargoVv(ready).host;
    if (!host || /-gnu$/.test(host)) await ensureDlltool(yes);
    else log("dlltool not required: host " + host + " links with its own toolchain");
  }
  // dlltool 目录刚进 EXTRA_PATH，PATH 要重新拼一次。
  ready = resolve({});
  if (!ready) die("environment not ready: no usable cargo (project or PATH)");
  // 运行前提工具链与 Rust 同等待遇：缺就征得同意装进项目内，装完登记再重新解析（PATH 才含新 bin）。
  const tcMissing = await ensureRuntimeToolchains(yes);
  registerInstalledToolchains();
  ready = resolve({});
  if (!ready) die("environment not ready: no usable cargo (project or PATH)");
  if (tcMissing.length) log("toolchains still missing: " + tcMissing.join(", ") + "（node env.js setup --yes 可补齐）");
  return ready;
}

/** 目的：Windows GNU 目标的 dlltool（windows-sys 的 raw-dylib 要它；这份 rust-mingw 不带）。 */
async function ensureDlltool(yes) {
  const probe = locateDlltool();
  if (probe.dir) {
    if (!EXTRA_PATH.includes(probe.dir)) EXTRA_PATH.push(probe.dir);
    log("dlltool working: " + probe.dir);
    return;
  }
  if (probe.broken.length) log("dlltool present but unusable (no assembler): " + probe.broken.join(", "));
  else {
    console.error("[env] dlltool.exe NOT found at any fixed location (rust-lang/rust#140704:");
    console.error("[env] windows-sys raw-dylib needs dlltool; rust-mingw on this toolchain lacks it).");
  }
  const ans = await ask("Install portable MinGW now? winlibs ~260MB into project .tools, no admin, no system changes [y/N] ", { yes });
  if (ans !== null && ans.trim().toLowerCase() === "y") {
    await installWinlibs();
    if (!EXTRA_PATH.includes(WINLIBS_BIN)) EXTRA_PATH.push(WINLIBS_BIN);
  } else {
    console.error("[env] manual route (keeps everything inside the project):");
    console.error("  browser-download a winlibs zip, save it as .tools/winlibs.zip, re-run;");
    console.error("  or point at an existing full binutils: SOLOMNI_MINGW_BIN=<dir with dlltool.exe + as.exe>");
    console.error("  speed-up flags for auto-download: SOLOMNI_GH_MIRROR=<prefix> or HTTPS_PROXY=<url>");
  }
}

/**
 * 询问用户；yes = 直接按同意处理，无交互终端 = 返回 null（调用方按“没同意”处置并给手动步骤）。
 */
function ask(question, opts) {
  const yes = !!(opts && opts.yes);
  if (yes) { log("--yes：按同意处理：" + question.trim()); return Promise.resolve("y"); }
  if (!process.stdin.isTTY) return Promise.resolve(null);
  return new Promise((done) => {
    const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
    rl.question(question, (a) => { rl.close(); done(a); });
  });
}

function runPS(cmd) {
  return spawnSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", cmd], { stdio: "inherit" });
}

/**
 * 目的：把 URL 下到目标文件；返回**整份成功**（退出码 0），不再拿"文件比 1 MB 大"当成功——
 *   半截文件被当成成功就会直接进解压（实测报 `找不到中央目录结尾记录`）。
 * 参数：resume = 复用已有分片。**只对同一个 URL 成立**（换源续传等于把两份字节接起来，归档必坏），
 *   所以调用方用分片旁边记下的源来续。
 * 约束：curl 在场就只用 curl（续传失败时保留分片，别用"从头下"把它冲掉）；curl 缺席才走 PowerShell（它从头下）。
 */
function download(url, dest, resume) {
  const curl = IS_WIN ? path.join(process.env.SystemRoot || "C:/Windows", "System32", "curl.exe") : "curl";
  const hasCurl = IS_WIN ? fs.existsSync(curl) : !!findOnPath("curl", process.env.PATH);
  if (hasCurl) {
    const args = ["-L", "--fail", "--retry", "3", "--connect-timeout", "30", "-o", dest];
    if (resume) args.push("-C", "-");
    args.push(url);
    const r = spawnSync(curl, args, { stdio: "inherit" });
    if (r.status === 0 && fs.existsSync(dest)) return true;
    // 失败就是失败：分片留着（下次从**同一个**源续），也不再用 PowerShell 从头下把证据冲掉。
    log("curl download failed (exit " + r.status + ") - partial kept for the next run");
    return false;
  }
  if (!IS_WIN) {
    die("curl 不可用：装 curl 后重跑，或手动把 " + url + " 下载到 " + dest + "。");
  }
  // 没有 curl（10 1803 以前的老系统）才走 PowerShell 兜底：它从头下，失败如实失败。
  const ps = runPS("Invoke-WebRequest -UseBasicParsing '" + url + "' -OutFile '" + dest + "'");
  return ps.status === 0 && fs.existsSync(dest);
}

function mirrorVariants(ghUrl) {
  // 可选镜像：SOLOMNI_GH_MIRROR 用前缀代理形态（如 https://ghfast.top/github.com/owner/repo/...）。
  const m = process.env.SOLOMNI_GH_MIRROR || "";
  if (!m) return [];
  return [m.replace(/\/+$/, "") + "/" + ghUrl.replace("https://github.com/", "")];
}

function sha256(file) {
  const r = spawnSync("certutil", ["-hashfile", file, "SHA256"], { encoding: "utf8" });
  const m = ((r.stdout || "").match(/^[a-f0-9]{64}$/im) || [])[0];
  return (m || "").toLowerCase();
}

/**
 * 目的：归档完整性闸——校验值来自 links.yaml（`winlibs.upstream.asset.sha256`，与下载源**成对**），
 *   不写死在代码里：分居两处就会腐烂（URL 升了新版本、常量忘了改 ⇒ 每次下载都判 "不符 → 删文件 → 重跑"）。
 * 约束：不符时**不删文件**（删了既丢证据，又会在 pin 过期时变成每次重下 260 MB 的死循环）：
 *   报出台账值 / 实际值 / 来源，并给一个显式接受开关（确实要换资产时用）。
 */
function verifyWinlibsHash(zip) {
  const want = link("winlibs.upstream.asset.sha256").toLowerCase();
  const got = sha256(zip);
  if (!got) die("算不出 " + zip + " 的 sha256（certutil 不可用）：不跳过校验，手动核对后重跑。");
  if (got === want) {
    log("sha256 verified");
    return;
  }
  if (process.env.SOLOMNI_ACCEPT_ASSET_CHANGE === "1") {
    log("sha256 与台账不符，但已按 SOLOMNI_ACCEPT_ASSET_CHANGE=1 接受：实际 " + got);
    return;
  }
  die("sha256 不符：\n  台账 " + want + "\n  实际 " + got + "\n  来源 " + link("winlibs.upstream.asset") +
    "\n  上游换过资产就核对同 release 的 <资产>.sha256（或 GitHub API 的资产 digest 字段），" +
    "\n  再把 links.yaml 的 winlibs.upstream.asset.sha256 改成上面的实际值；" +
    "\n  确认可信、想先跑起来：SOLOMNI_ACCEPT_ASSET_CHANGE=1 重跑一次。");
}


function probeOnce(url) {
  // 一次 2MB 的范围 GET，回 { code, speed }；code 000 = 网络层失败（DNS/重置/超时）。
  return new Promise((done) => {
    const curl = path.join(process.env.SystemRoot || "C:/Windows", "System32", "curl.exe");
    const cmd = IS_WIN ? curl : "curl";
    if (!fs.existsSync(cmd)) { done({ code: "000", speed: 0 }); return; }
    const p = spawn(cmd,
      ["-sL", "-r", "0-2097151", "-o", require("os").devNull, "-w", "%{http_code} %{speed_download}",
       "--connect-timeout", "4", "--max-time", "8", url],
      { encoding: "utf8" });
    let out = "";
    p.stdout.on("data", (d) => { out += d; });
    p.on("error", () => done({ code: "000", speed: 0 }));
    p.on("close", () => {
      const m = out.trim().match(/^(\d{3}) (\d+(?:\.\d+)?)$/);
      if (m) done({ code: m[1], speed: parseFloat(m[2]) || 0 });
      else done({ code: "000", speed: 0 });
    });
  });
}

async function probeSpeed(url) {
  // 试两次：瞬时重置在受限网络上很常见，只探一次会把可达源误杀。
  const a = await probeOnce(url);
  if (/^2/.test(a.code)) return a;
  const b = await probeOnce(url);
  return /^2/.test(b.code) ? b : a;
}

async function pickFastest(urls) {
  // 顺序测速（并行会互相抢带宽、把彼此的数字带偏）。最快者胜，列表顺序只作平手时的次序。
  const curl = path.join(process.env.SystemRoot || "C:/Windows", "System32", "curl.exe");
  if (IS_WIN && !fs.existsSync(curl)) return urls[0];
  log("speed-testing " + urls.length + " source(s), 2MB probe each...");
  const speeds = [];
  const codes = [];
  for (const u of urls) {
    const r = await probeSpeed(u);
    speeds.push(r.speed);
    codes.push(r.code);
    log("  " + Math.round(r.speed / 1024) + " KB/s  [http " + r.code + "]  " + u);
  }
  let best = -1;
  for (let i = 0; i < urls.length; i++) {
    if (/^2/.test(codes[i]) && speeds[i] > 0 && (best < 0 || speeds[i] > speeds[best])) best = i;
  }
  if (best < 0) {
    console.error("[env] no source passed the probe (2xx with data). Codes above mean:");
    console.error("  000 = network blocked/reset (set HTTPS_PROXY, or download the zip manually)");
    console.error("  404 = not on this host (wrong tag/asset name, or mirror does not carry it)");
    console.error("  403 = rate limited (wait a bit and re-run)");
    die("no reachable source. Manual: browser-download a winlibs x86_64 seh zip, save as .tools/winlibs.zip, re-run;" +
    "\n  or point at an existing full binutils with SOLOMNI_MINGW_BIN=<dir with dlltool.exe + as.exe>.");
  }
  log("fastest: " + urls[best]);
  return urls[best];
}

/**
 * 目的：能读 zip 的 tar 实现——Windows 自带的 bsdtar 有确定路径，不靠 PATH 顺序。
 * 为什么：Git Bash 会把 GNU tar 排在 PATH 前面，它读不了 zip；同一个完好的归档会被判成结构不对而删掉。
 * 返回：可执行文件路径；本机没有这种实现时 null（调用方只按大小判，不删可能完好的文件）。
 */
function zipTar() {
  if (!IS_WIN) return "tar";
  const bsdtar = path.join(process.env.SystemRoot || "C:/Windows", "System32", "tar.exe");
  return fs.existsSync(bsdtar) ? bsdtar : null;
}

function zipLooksValid(zipPath) {
  // 三态：true = 完整且内含 dlltool；"partial" = 像没下完，留着续传；false = 内容坏，删掉。
  const st = fs.statSync(zipPath);
  if (st.size < 10485760) return "partial";
  const tar = zipTar();
  if (!tar) return true; // 没有能读 zip 的实现：只按大小判，不删可能完好的文件
  const t = spawnSync(tar, ["-tf", zipPath], { encoding: "utf8" });
  if (t.error) return true;
  if (t.status !== 0) return false;
  return /bin[\\/]dlltool\.exe/i.test(t.stdout || "");
}

/** 目的：分片来源标记——续传必须打向**产出这份分片**的那个 URL（换源续等于把两份字节接起来，归档必坏）。 */
function winlibsSourceMarker() {
  return path.join(TOOLS, "winlibs.zip.src");
}

/**
 * 目的：可携 MinGW-w64（binutils 提供 dlltool.exe），只落在项目内 .tools/mingw64。
 *   不要管理员、不改系统 PATH；删掉那个目录即可移除。
 * 约束：**任何要解压的归档都先过完整性闸**（sha256 来自 links.yaml，与下载源成对）；
 *   半截归档会真续传，且只打向产出它的那个源；不知道来源的分片宁可从零重下。
 */
async function installWinlibs() {
  if (binutilsReady(WINLIBS_BIN)) {
    log("portable MinGW already installed and working: " + WINLIBS_BIN);
    return;
  }
  fs.mkdirSync(TOOLS, { recursive: true });
  const zip = path.join(TOOLS, "winlibs.zip");
  const marker = winlibsSourceMarker();
  // 三态：true = 完整；"partial" = 像没下完（留着续传）；false = 内容坏（删掉重下）。
  let state = "absent";
  if (fs.existsSync(zip)) {
    state = zipLooksValid(zip);
    if (state === false) {
      log("existing " + zip + " is corrupt (wrong content) - deleting and re-downloading.");
      fs.rmSync(zip, { force: true });
      fs.rmSync(marker, { force: true });
      state = "absent";
    } else if (state === "partial") {
      log("found partial " + zip + " (" + Math.round(fs.statSync(zip).size / 1048576) + " MB) - will resume.");
    } else {
      log("using existing " + zip + " (" + Math.round(fs.statSync(zip).size / 1048576) + " MB)");
    }
  }
  // 来源不明的分片不能续（接起来必坏）：宁可从头下。
  if (state === "partial" && !fs.existsSync(marker)) {
    log("partial has no recorded source - restarting from scratch.");
    fs.rmSync(zip, { force: true });
    state = "absent";
  }
  if (state !== true) {
    let url;
    if (state === "partial") {
      url = fs.readFileSync(marker, "utf8").trim();
      log("resuming from the same source: " + url);
    } else {
      // 上游资产名带版本：台账里钉死一个 release 的完整 URL（不查 GitHub API，也就没有限流）。
      const upstream = link("winlibs.upstream.asset");
      const candidates = [upstream].concat(mirrorVariants(upstream));
      const extraMirror = (process.env.SOLOMNI_GH_MIRROR || "").replace(/\/+$/, "");
      if (extraMirror) candidates.push(extraMirror + "/" + upstream.replace("https://github.com/", ""));
      const seen = [];
      for (const c of candidates) if (seen.indexOf(c) < 0) seen.push(c);
      url = await pickFastest(seen);
      log("downloading " + url);
      log("(curl with progress; ~260 MB. Too slow? set SOLOMNI_GH_MIRROR=https://ghfast.top");
      log(" or HTTPS_PROXY=http://127.0.0.1:port, or browser-save the zip as .tools/winlibs.zip)");
      fs.writeFileSync(marker, url);
    }
    if (!download(url, zip, state === "partial")) {
      die("下载没有完成（网络中断？）。分片留在 " + zip + "，重跑会从**同一个**源续传；" +
        "\n  想换源就先删掉它和 " + marker + "；或用浏览器下好整份放到 " + zip);
    }
    fs.rmSync(marker, { force: true });
    if (zipLooksValid(zip) !== true) {
      fs.rmSync(zip, { force: true });
      die("下到的归档结构不对（被截断，或被中间页替换），已删除；重跑，或手动下载：" + link("winlibs.upstream.releases"));
    }
  }
  verifyWinlibsHash(zip);
  log("extracting (takes a minute)...");
  const tar = zipTar();
  const extracted = tar ? spawnSync(tar, ["-xf", zip, "-C", TOOLS], { stdio: "ignore" }) : { status: 1 };
  if (extracted.status !== 0) runPS("Expand-Archive -Force '" + zip + "' -DestinationPath '" + TOOLS + "'");
  fs.rmSync(zip, { force: true });
  if (!fs.existsSync(path.join(WINLIBS_BIN, "dlltool.exe"))) die("extracted, but dlltool.exe is not in .tools/mingw64/bin - inspect the .tools directory.");
  log("portable MinGW ready: " + WINLIBS_BIN);
}

/** 目的：rustup-init 的公共参数——minimal profile（rustc / cargo / rust-std），组件由 setup-dev 按清单显式补。 */
function rustupInitArgs() {
  return ["-y", "--profile", "minimal", "--no-modify-path"];
}

async function installRust(opts) {
  const yes = !!(opts && opts.yes);
  log("Rust toolchain not found inside the project (system-wide installs are ignored by design).");
  const ans = await ask("Install Rust into the project now via rustup (minimal profile, once)? [y/N] ", { yes });
  if (ans === null) {
    die("no interactive terminal to ask for consent; nothing installed. Manual: install Rust with RUSTUP_HOME=" +
      P_RUSTUP + " CARGO_HOME=" + P_CARGO + ", or re-run with --yes.");
  }
  if (ans.trim().toLowerCase() !== "y") die("aborted. Re-run and answer y to install Rust inside the project.");
  log("installing Rust (project-local, minimal profile, once; nothing written outside the project)...");
  fs.mkdirSync(PLATFORM_DIR, { recursive: true });
  const installEnv = Object.assign({}, process.env, { RUSTUP_HOME: P_RUSTUP, CARGO_HOME: P_CARGO });
  if (IS_WIN) {
    // GNU 工具链自带链接器，不需要 Visual Studio Build Tools；--no-modify-path 不动系统 PATH。
    const initExe = path.join(TOOLS, "rustup-init.exe");
    fs.mkdirSync(TOOLS, { recursive: true });
    if (!download(link("rustup.init.windows"), initExe)) die("rustup-init download failed. Check network / proxy.");
    const init = spawnSync(initExe,
      rustupInitArgs().concat(["--default-toolchain", "stable-x86_64-pc-windows-gnu"]),
      { stdio: "inherit", env: installEnv });
    if (init.status !== 0) die("rustup install failed.");
  } else {
    const r = spawnSync("sh",
      ["-c", "curl --proto '=https' --tlsv1.2 -sSf " + link("rustup.init.unix") + " | sh -s -- " + rustupInitArgs().join(" ")],
      { stdio: "inherit", env: installEnv });
    if (r.status !== 0) die("rustup install failed. Check network / curl availability.");
  }
  const cargo = findProjectCargo();
  if (!cargo) die("installed, but cargo still not visible. Reopen the terminal and re-run.");
  log("Rust installed: " + cargo);
  return cargo;
}

/** 目的：没有可用 C 链接器时的两条路——装系统工具链，或让项目内自举；无 TTY 时明说没有擅自下载。 */
function manualCCRoute(dep, noTty) {
  console.error("[env] 项目内 C 工具链未安装" + (noTty ? "（无交互终端，不擅自下载）" : "") + "。两条路：");
  console.error("  1) 装系统 C 工具链：Debian/Ubuntu `sudo apt install build-essential`；Arch `sudo pacman -S gcc`；macOS `xcode-select --install`");
  console.error("  2) 允许项目内自举：node env.js setup --yes（Zig cc 装进 " +
    (dep ? path.relative(ROOT, dep.install) : ".tools") + "，约 51MB）");
}

/** 目的：跨平台读取文件哈希（Zig 归档校验；不依赖只存在于 Windows 的 certutil）。 */
function sha256File(file) {
  return crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

/** 目的：工具链归档完整性闸——校验值与下载源成对放在 links.yaml；不符时保留归档并报出两值与来源。 */
function verifyArchiveHash(archive, dep, url, want) {
  const got = sha256File(archive);
  if (got === want) {
    log("sha256 verified");
    return;
  }
  if (process.env.SOLOMNI_ACCEPT_ASSET_CHANGE === "1") {
    log("sha256 与台账不符，但已按 SOLOMNI_ACCEPT_ASSET_CHANGE=1 接受：实际 " + got);
    return;
  }
  die("sha256 不符：\n  台账 " + want + "\n  实际 " + got + "\n  来源 " + url +
    "\n  上游换过资产就核对同版本的校验值，再改 links.yaml 的 " + dep.source + ".sha256；" +
    "\n  确认可信、想先跑起来：SOLOMNI_ACCEPT_ASSET_CHANGE=1 重跑一次。");
}

/** 目的：在解包目录里找 Zig 本体（包根目录名带平台与版本，不写死）。 */
function findZig(root) {
  const walk = (dir, depth) => {
    if (depth > 4) return null;
    const subdirs = [];
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) subdirs.push(p);
      // Windows 的 Zig 归档里可执行文件叫 zig.exe，其它平台叫 zig。
      else if (e.name === "zig" || e.name === "zig.exe") return p;
    }
    for (const d of subdirs) {
      const found = walk(d, depth + 1);
      if (found) return found;
    }
    return null;
  };
  try { return walk(root, 0); } catch (e) { return null; }
}

/** 目的：写可执行包装；unix 上补执行位（Zig 引导只在 Linux / macOS）。 */
function writeExecutable(file, body) {
  fs.writeFileSync(file, body);
  if (!IS_WIN) fs.chmodSync(file, 0o755);
}

/**
 * 目的：把 `zig cc` / `zig c++` 包成常规编译器名，并翻译 cc-rs 传的 Rust 三元组。
 * 为什么翻译：cc-rs 把 clang 形编译器当跨平台 clang，传 `--target=x86_64-unknown-linux-gnu`；
 *   Zig 不认 `unknown-`（报 UnknownOperatingSystem），不翻译时 ring 等 C 依赖直接构建失败。
 * 约束：POSIX sh；相对路径，产品根整体搬移后仍可用；Zig 缓存钉在安装目录内，不写 ~/.cache/zig。
 */
function writeZigWrappers(install, zig) {
  const rel = path.relative(install, zig).split(path.sep).join("/");
  const bin = path.join(install, "bin");
  fs.mkdirSync(bin, { recursive: true });
  writeExecutable(path.join(bin, "zig"), [
    "#!/bin/sh",
    "DIR=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)",
    // Zig 默认把全局缓存写到 ~/.cache/zig（项目外）；钉进安装目录，项目根整体搬移后仍成立。
    "export ZIG_GLOBAL_CACHE_DIR=\"${ZIG_GLOBAL_CACHE_DIR:-$DIR/../cache/global}\"",
    "export ZIG_LOCAL_CACHE_DIR=\"${ZIG_LOCAL_CACHE_DIR:-$DIR/../cache/local}\"",
    "exec \"$DIR/../" + rel + "\" \"$@\"",
    "",
  ].join("\n"));
  for (const [name, sub] of [["cc", "cc"], ["gcc", "cc"], ["clang", "cc"],
    ["c++", "c++"], ["g++", "c++"], ["clang++", "c++"]]) {
    const body = [
      "#!/bin/sh",
      "DIR=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)",
      "export ZIG_GLOBAL_CACHE_DIR=\"${ZIG_GLOBAL_CACHE_DIR:-$DIR/../cache/global}\"",
      "export ZIG_LOCAL_CACHE_DIR=\"${ZIG_LOCAL_CACHE_DIR:-$DIR/../cache/local}\"",
      "n=$#",
      "i=0",
      "while [ \"$i\" -lt \"$n\" ]; do",
      "  a=$1",
      "  shift",
      "  case \"$a\" in",
      "    --target=*unknown-*) a=$(printf '%s\\n' \"$a\" | sed 's/^--target=\\(.*\\)-unknown-/--target=\\1-/') ;;",
      "    --target=x86_64-apple-darwin) a=--target=x86_64-macos ;;",
      "    --target=aarch64-apple-darwin) a=--target=aarch64-macos ;;",
      "  esac",
      "  set -- \"$@\" \"$a\"",
      "  i=$((i + 1))",
      "done",
      "exec \"$DIR/zig\" " + sub + " \"$@\"",
      "",
    ].join("\n");
    writeExecutable(path.join(bin, name), body);
  }
}

/**
 * 目的：把清单里的 Zig 装进项目内，作为构建期 C 工具链（与产品运行前提同一安装位置）。
 * 约束：先解到临时目录再 rename；只有完整解出 Zig 并写好包装才替换旧目录。
 */
function installBuildCC(dep) {
  const url = link(dep.source);
  const want = link(dep.source + ".sha256").toLowerCase();
  fs.mkdirSync(TOOLS, { recursive: true });
  const archive = path.join(TOOLS, "zig.tar.xz");
  // 归档是一次性的（51MB）：不做续传，避免“完整文件被当成半截”再接出坏归档。
  fs.rmSync(archive, { force: true });
  log("downloading " + url + " (about 51 MB)");
  if (!download(url, archive, false)) {
    die("下载没有完成（网络中断？）。重跑会重新下载整份；也可以手动把归档放到 " + archive + "。");
  }
  verifyArchiveHash(archive, dep, url, want);
  const tmp = dep.install + ".tmp-" + process.pid;
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.mkdirSync(tmp, { recursive: true });
  log("extracting Zig...");
  const tar = spawnSync("tar", ["-xf", archive, "-C", tmp], { stdio: "inherit" });
  if (tar.error || tar.status !== 0) {
    fs.rmSync(tmp, { recursive: true, force: true });
    die("解包 " + archive + " 失败：检查系统 tar（Linux / macOS 都应有）。");
  }
  const zig = findZig(tmp);
  if (!zig) {
    fs.rmSync(tmp, { recursive: true, force: true });
    throw new Error("解出的包里找不到 zig 可执行文件：" + path.relative(ROOT, tmp));
  }
  writeZigWrappers(tmp, zig);
  fs.rmSync(dep.install, { recursive: true, force: true });
  renameDir(tmp, dep.install);
  fs.rmSync(archive, { force: true });
  log("project-local C toolchain ready: " + path.relative(ROOT, dep.install));
}

/**
 * 目的：宿主没有可用 cc 时征得同意，把项目内 Zig cc 装好；返回是否可用。
 * 约束：macOS 直接给 CLT 前置（Zig 不含 Apple SDK，装了下也一样链接不了系统框架）。
 */
async function ensureBuildCC(yes) {
  if (IS_WIN) return true;
  if (OS_KEY === "macos") {
    die("macOS 构建需要 Xcode Command Line Tools / SDK（Zig 包不含 Apple SDK）：\n" +
      "  xcode-select --install\n  装好后重跑。");
  }
  const dep = buildCC();
  if (!dep) {
    die("dependencies.yaml 缺少当前平台的 toolchain.cc 条目（" + TARGET_KEY + "）：无法自举项目内 C 工具链。");
  }
  if (buildCCReady(dep)) {
    // 文件在场不等于能跑（包装指向的 zig 可能被删 / 半套）：真编一个空程序再认。
    const env = Object.assign({}, process.env);
    setEnvPath(env, dep.bin + path.delimiter + (envPath(env) || ""));
    if (probeHostCC({ env }).ok) {
      registerBuildCC();
      return true;
    }
    log("项目内 Zig cc 在场但不能构建，重新安装");
  }
  const ans = await ask("没有可用的 C 链接器。把项目内 Zig cc（约 51MB）装进 " +
    path.relative(ROOT, dep.install) + " 吗？[y/N] ", { yes });
  if (ans === null || ans.trim().toLowerCase() !== "y") {
    manualCCRoute(dep, ans === null);
    return false;
  }
  installBuildCC(dep);
  registerBuildCC();
  return buildCCReady(dep);
}

/**
 * 目的：交叉静态检查要的 Zig 描述——版本 / 安装位置 / 下载源来自 dev-tools.js（开发环境清单的唯一真相）。
 * 返回：下载与安装要的字段；清单缺条目、或 links.yaml 没有该平台的下载源时给 null。
 */
function devZigDep() {
  const dev = require("./dev-tools.js").zig;
  if (!dev || !dev.install || !dev.version) return null;
  const source = (dev.sources || {})[TARGET_KEY];
  // 清单登记的下载源必须在 links.yaml 里真有：两处名字对不上就如实返回 null（调用方 env-skip），不猜。
  if (!source || !Object.prototype.hasOwnProperty.call(LINKS, source)) return null;
  return { version: dev.version, install: path.join(ROOT, dev.install), source };
}

/** 目的：交叉 C 编译器的包装器在场 = 已装好（包装由安装最后一步写，缺它就是半套）。 */
function devZigReady(dep) {
  return !!dep && fs.existsSync(path.join(dep.install, "bin", "zigcc.js"));
}

/**
 * 目的：把 Zig 包成 cc-rs 认得的交叉编译器与归档器（只用字符串命令，cc-rs 不接受带引号的路径）。
 * 为什么用 Node 脚本：Windows 没有 POSIX sh，三种宿主上用同一份实现；命令形态是「<项目内 node> <包装器>」。
 * 为什么翻译 target 放进环境变量：Rust 三元组到 Zig 目标名的对照只在 dev-tools.js 写一次，包装器不重复实现。
 * 约束：调用方必须带 SOLOMNI_ZIG_TARGET；Zig 缓存钉在安装目录内，不写 ~/.cache/zig。
 */
function writeDevZigWrappers(install, zig) {
  const rel = path.relative(install, zig).split(path.sep).join("/");
  const bin = path.join(install, "bin");
  fs.mkdirSync(bin, { recursive: true });
  const prelude = [
    '"use strict";',
    "// 开发门禁的交叉 C 编译器包装（不进发行版）：把 cc-rs 的调用交给 Zig。",
    "// 约束：目标名由调用方用 SOLOMNI_ZIG_TARGET 给出；Zig 缓存钉在安装目录内，不写 ~/.cache/zig。",
    'const { spawnSync } = require("node:child_process");',
    'const path = require("node:path");',
    'const ZIG = path.join(__dirname, "..", ' + JSON.stringify(rel) + ");",
    'const CACHE = path.join(__dirname, "..", "cache");',
    "const env = Object.assign({}, process.env, {",
    '  ZIG_GLOBAL_CACHE_DIR: process.env.ZIG_GLOBAL_CACHE_DIR || path.join(CACHE, "global"),',
    '  ZIG_LOCAL_CACHE_DIR: process.env.ZIG_LOCAL_CACHE_DIR || path.join(CACHE, "local"),',
    "});",
  ];
  const tail = [
    'const r = spawnSync(ZIG, argv, { stdio: "inherit", env });',
    "process.exit(r.error || r.status === null ? 1 : r.status);",
    "",
  ];
  fs.writeFileSync(path.join(bin, "zigcc.js"), prelude.concat([
    "// cc-rs 给的是 Rust 三元组（--target=x86_64-unknown-linux-gnu），Zig 只认自己的目标名。",
    "const target = process.env.SOLOMNI_ZIG_TARGET;",
    "if (!target) {",
    '  console.error("zigcc: 缺少 SOLOMNI_ZIG_TARGET（这个包装只服务交叉静态检查）");',
    "  process.exit(1);",
    "}",
    'const argv = ["cc"];',
    "for (let i = 0; i < process.argv.length - 2; i++) {",
    "  const a = process.argv[i + 2];",
    '  if (a === "--target") { i++; argv.push("-target", target); continue; }',
    '  if (a.startsWith("--target=")) { argv.push("-target", target); continue; }',
    "  argv.push(a);",
    "}",
  ], tail).join("\n") + "\n");
  fs.writeFileSync(path.join(bin, "zigar.js"), prelude.concat([
    'const argv = ["ar"].concat(process.argv.slice(2));',
  ], tail).join("\n") + "\n");
}

/**
 * 目的：目录整搬（解包临时目录变成正式安装目录），带重试。
 * 为什么重试：Windows 上杀毒扫描新解出的几万个文件时会短暂占用目录，rename 拿到 EPERM / EBUSY 是瞬时的。
 * 返回：成功后目录已就位；重试用尽抛出最后一次错误。
 */
function renameDir(from, to) {
  for (let i = 0; ; i++) {
    try {
      fs.renameSync(from, to);
      return;
    } catch (e) {
      if (i >= 10 || (e.code !== "EPERM" && e.code !== "EBUSY" && e.code !== "EACCES")) throw e;
      // 同步等 300ms：安装本身是同步流程，Node 主线程上 Atomics.wait 可用，不必为一次重试拆成异步。
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300);
    }
  }
}

/**
 * 目的：把清单里的 Zig 装成开发期交叉 C 编译器（只给门禁的交叉静态检查，产品运行期那份另装）。
 * 约束：先解到临时目录再 rename；只有完整解出 Zig 并写好包装才替换旧目录。
 */
function installDevZig(dep) {
  const url = link(dep.source);
  const want = link(dep.source + ".sha256").toLowerCase();
  fs.mkdirSync(TOOLS, { recursive: true });
  const zip = url.endsWith(".zip");
  const archive = path.join(TOOLS, zip ? "dev-zig.zip" : "dev-zig.tar.xz");
  // 上次中断留下的归档只要校验值对就直接用：整份重下 93MB 是纯浪费。
  if (fs.existsSync(archive) && sha256File(archive) === want) {
    log("reusing verified archive " + path.relative(ROOT, archive));
  } else {
    fs.rmSync(archive, { force: true });
    log("downloading " + url + (zip ? " (about 93 MB)" : " (about 51 MB)"));
    if (!download(url, archive, false)) {
      throw new Error("下载没有完成（网络中断？）。重跑会续用校验通过的归档，否则重下整份；也可以手动把归档放到 " + archive + "。");
    }
    verifyArchiveHash(archive, dep, url, want);
  }
  const tmp = dep.install + ".tmp-" + process.pid;
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.mkdirSync(tmp, { recursive: true });
  log("extracting Zig...");
  // Windows 一律用 System32 的 bsdtar 全路径：Git Bash 把 GNU tar 排在 PATH 前面，它读不了 zip，
  // 还把 -C D:\… 的盘符冒号当远程主机语法（CI 实证 "Cannot connect to D: resolve failed"）。
  const tar = zipTar();
  const extracted = tar ? spawnSync(tar, ["-xf", archive, "-C", tmp], { stdio: "inherit" }) : { status: 1 };
  if (extracted.error || extracted.status !== 0) {
    if (!(IS_WIN && zip)) {
      fs.rmSync(tmp, { recursive: true, force: true });
      throw new Error("解包 " + archive + " 失败：检查系统 tar（Linux / macOS 都应有）。");
    }
    runPS("Expand-Archive -Force '" + archive + "' -DestinationPath '" + tmp + "'");
  }
  const zig = findZig(tmp);
  if (!zig) {
    fs.rmSync(tmp, { recursive: true, force: true });
    die("解出的包里找不到 zig 可执行文件：" + path.relative(ROOT, tmp));
  }
  writeDevZigWrappers(tmp, zig);
  fs.rmSync(dep.install, { recursive: true, force: true });
  fs.mkdirSync(path.dirname(dep.install), { recursive: true });
  renameDir(tmp, dep.install);
  fs.rmSync(archive, { force: true });
  log("cross C compiler ready: " + path.relative(ROOT, dep.install));
}

/**
 * 目的：征得同意后装好开发期交叉 C 编译器；返回是否可用。
 * 约束：可选件——不装时交叉静态检查退回 cargo check，缺 C 工具链的目标按 env-skip 如实记账。
 */
async function ensureDevZig(yes) {
  const dep = devZigDep();
  if (!dep) {
    log("dev-tools.js 没有登记本平台的交叉 C 编译器（" + TARGET_KEY + "）：跳过");
    return false;
  }
  if (devZigReady(dep)) return true;
  const ans = await ask("装交叉 C 编译器（Zig " + dep.version + "，约 " +
    (link(dep.source).endsWith(".zip") ? "93" : "51") + "MB）到 " + path.relative(ROOT, dep.install) +
    " 吗？装了，其它平台的 #[cfg] 在本机也能 clippy。[y/N] ", { yes });
  if (ans === null || ans.trim().toLowerCase() !== "y") return false;
  try {
    installDevZig(dep);
  } catch (e) {
    // 可选件：装不上就如实说，交叉静态检查退回 cargo check；不替用户中断整个环境准备。
    log("交叉 C 编译器没有装好：" + e.message);
    return false;
  }
  return devZigReady(dep);
}

/** 目的：清单里某个开发工具（crates 段）的预编译下载身份：版本 + 本平台下载源。 */
function devCrateDep(name) {
  const entry = require("./dev-tools.js").crates.find((c) => c.name === name);
  if (!entry || !entry.version || !entry.sources) return null;
  const source = entry.sources[TARGET_KEY];
  // 清单登记的下载源必须在 links.yaml 里真有：两处名字对不上就如实返回 null（调用方如实报缺），不猜。
  if (!source || !Object.prototype.hasOwnProperty.call(LINKS, source)) return null;
  return { name: entry.name, version: entry.version, source };
}

/**
 * 目的：开发工具已装好 = 二进制在场且版本旁证与清单一致。
 * 为什么用旁证而不是跑 --version：安装链要在三种宿主的自检夹具里可验（假二进制不必可执行）；
 *   旁证由通过 sha256 闸的安装写入，记的就是装进去的那个版本。没有旁证的存量二进制 = 缺，换装成钉住版本。
 */
function devCrateReady(dep) {
  if (!dep) return false;
  const bin = path.join(TOOLS, "bin", dep.name + (IS_WIN ? ".exe" : ""));
  const marker = bin + ".version";
  return fs.existsSync(bin) && fs.existsSync(marker) &&
    fs.readFileSync(marker, "utf8").trim() === dep.version;
}

/** 目的：在解包目录里找工具二进制（上游包有的带一层目录、有的平铺，递归找名字精确匹配）。 */
function findCrateBin(rootDir, name) {
  const wanted = IS_WIN ? name + ".exe" : name;
  const walk = (dir, depth) => {
    if (depth > 4) return null;
    const subdirs = [];
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) subdirs.push(p);
      else if (e.name === wanted) return p;
    }
    for (const d of subdirs) {
      const found = walk(d, depth + 1);
      if (found) return found;
    }
    return null;
  };
  try { return walk(rootDir, 0); } catch (e) { return null; }
}

/**
 * 目的：把清单钉住版本的开发工具预编译包装进 .tools/bin（与 Zig 同一条完整性闸）。
 * 约束：先过 sha256 闸再解包；解到临时目录、找到二进制才替换旧文件；装完写版本旁证、删归档。
 */
function installDevCrate(dep) {
  const url = link(dep.source);
  const want = link(dep.source + ".sha256").toLowerCase();
  const binDir = path.join(TOOLS, "bin");
  fs.mkdirSync(binDir, { recursive: true });
  const zip = url.endsWith(".zip");
  const archive = path.join(TOOLS, "dev-" + dep.name + (zip ? ".zip" : ".tar.gz"));
  // 上次中断留下的归档只要校验值对就直接用：不重复下载。
  if (fs.existsSync(archive) && sha256File(archive) === want) {
    log("reusing verified archive " + path.relative(ROOT, archive));
  } else {
    fs.rmSync(archive, { force: true });
    log("downloading " + url);
    if (!download(url, archive, false)) {
      throw new Error("下载没有完成（网络中断？）。重跑会续用校验通过的归档，否则重下整份。");
    }
    verifyArchiveHash(archive, dep, url, want);
  }
  const tmp = path.join(TOOLS, "dev-" + dep.name + ".tmp-" + process.pid);
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.mkdirSync(tmp, { recursive: true });
  log("extracting " + dep.name + "...");
  // Windows 一律用 System32 的 bsdtar 全路径（与 Zig 解包同一口径）；zip 解不开才退 PowerShell。
  const tar = zipTar();
  const extracted = tar ? spawnSync(tar, ["-xf", archive, "-C", tmp], { stdio: "inherit" }) : { status: 1 };
  if (extracted.error || extracted.status !== 0) {
    if (!(IS_WIN && zip)) {
      fs.rmSync(tmp, { recursive: true, force: true });
      throw new Error("解包 " + archive + " 失败：检查系统 tar（Linux / macOS 都应有）。");
    }
    runPS("Expand-Archive -Force '" + archive + "' -DestinationPath '" + tmp + "'");
  }
  const bin = findCrateBin(tmp, dep.name);
  if (!bin) {
    fs.rmSync(tmp, { recursive: true, force: true });
    die("解出的包里找不到 " + dep.name + " 可执行文件：" + path.relative(ROOT, tmp));
  }
  const dest = path.join(binDir, dep.name + (IS_WIN ? ".exe" : ""));
  fs.copyFileSync(bin, dest);
  if (!IS_WIN) fs.chmodSync(dest, 0o755);
  fs.writeFileSync(dest + ".version", dep.version + "\n");
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.rmSync(archive, { force: true });
  log("dev tool ready: " + path.relative(ROOT, dest) + " " + dep.version);
}

/**
 * 目的：上游没发本平台预编译时的退路——钉住清单版本源码编译（如 cargo-deny 的 Intel macOS）。
 * 约束：与预编译同一落点（.tools/bin）与版本旁证；--locked --version 钉住版本，不装 latest；
 *   cargo 用调用方给的项目内环境（commandEnv），不拿宿主 PATH 上的工具链编。
 */
function installDevCrateFromSource(entry, commandEnv) {
  log(entry.name + "：本平台（" + TARGET_KEY + "）无预编译源，cargo install --version " + entry.version);
  const r = spawnSync("cargo",
    ["install", "--locked", "--root", TOOLS, "--version", entry.version, entry.name],
    { stdio: "inherit", env: commandEnv || process.env });
  if (r.error || r.status !== 0) throw new Error("cargo install 失败（退出 " + r.status + "）");
  const dest = path.join(TOOLS, "bin", entry.name + (IS_WIN ? ".exe" : ""));
  if (!fs.existsSync(dest)) throw new Error("cargo install 报成功但二进制不在：" + path.relative(ROOT, dest));
  fs.writeFileSync(dest + ".version", entry.version + "\n");
  log("dev tool ready: " + path.relative(ROOT, dest) + " " + entry.version);
}

/**
 * 目的：征得同意后装好清单里的开发工具；返回是否可用。
 * 约束：必装 / 可选由调用方（setup-dev.js）按清单判；这里只负责装与如实回报。
 *   有本平台预编译源走 sha256 闸；没有才走钉住版本的源码编译退路。
 */
async function ensureDevCrate(name, yes, commandEnv) {
  const entry = require("./dev-tools.js").crates.find((c) => c.name === name);
  if (!entry || !entry.version) {
    log("dev-tools.js 没有登记 " + name + " 的版本：装不了，如实报缺");
    return false;
  }
  const identity = { name: entry.name, version: entry.version };
  if (devCrateReady(identity)) return true;
  const dep = devCrateDep(name);
  const ans = await ask("装 " + name + " " + entry.version +
    (dep ? "（预编译，几 MB）" : "（本平台无预编译源，源码编译）") + " 到 .tools/bin 吗？[y/N] ", { yes });
  if (ans === null || ans.trim().toLowerCase() !== "y") return false;
  try {
    if (dep) installDevCrate(dep);
    else installDevCrateFromSource(entry, commandEnv);
  } catch (e) {
    log(name + " 没有装好：" + e.message);
    return false;
  }
  return devCrateReady(identity);
}

/**
 * 目的：给一条交叉目标算出跑 clippy 要的 C 编译器环境变量（cc-rs 认 CC_<下划线三元组> 这套）。
 * 为什么必须成对给：ring 等 C 依赖既编译也要归档；只给 CC 时归档器按宿主默认，跨架构会错。
 * 约束：cc-rs 把 CC_* 的值按空格切成「程序 + 参数」，**不支持引号**——项目内 node 或安装路径含空格就没法用。
 * 返回：{ env, why }；env 为 null 时 why 是如实的环境结论（调用方退回 cargo check 并 env-skip）。
 */
function crossCC(triple) {
  const target = require("./dev-tools.js").targets.find((t) => t.triple === triple);
  if (!target || !target.zig) return { env: null, why: "本平台没有该目标的 Zig 交叉编译器（改用系统工具链）" };
  const dep = devZigDep();
  if (!devZigReady(dep)) return { env: null, why: "交叉 C 编译器未安装：node setup-dev.js --yes" };
  const node = projectNodeBin();
  if (!node) return { env: null, why: "项目内 node 不在场，拼不出交叉 C 编译器命令" };
  const cc = path.join(dep.install, "bin", "zigcc.js");
  const ar = path.join(dep.install, "bin", "zigar.js");
  if (/\s/.test(node) || /\s/.test(cc)) {
    return { env: null, why: "项目路径含空格：cc-rs 的 CC_* 不支持带引号的路径" };
  }
  const key = triple.replace(/-/g, "_");
  const env = { SOLOMNI_ZIG_TARGET: target.zig };
  env["CC_" + key] = node + " " + cc;
  env["CXX_" + key] = node + " " + cc;
  env["AR_" + key] = node + " " + ar;
  return { env, why: "Zig " + dep.version + " 交叉 C 编译器" };
}

/**
 * 目的：从清单窄读 `toolchain.<tool>.<target>` 条目——脚本侧引导与产品 provision 共用同一份真相。
 * 为什么读清单：版本 / 安装路径 / 下载源 / bins 载荷在 dependencies.yaml 只有一份；在 JS 里再抄一份必然腐烂。
 * 返回：安装与登记需要的字段（bins 已拼成相对产品根的目录）；缺条目或缺关键字段给 null。
 */
function readToolchainDep(tool) {
  const file = path.join(ROOT, "dependencies.yaml");
  if (!fs.existsSync(file)) return null;
  const want = "toolchain." + tool + "." + TARGET_KEY;
  let dep = null;
  let inDep = false;
  for (const raw of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
    const line = raw.replace(/\s+#.*$/, "").trim();
    if (!line || line.startsWith("#")) continue;
    const id = line.match(/^-\s+id:\s*(\S+)$/);
    if (id) {
      if (inDep) break; // 只读这一条，下一条开始就停
      if (id[1] === want) { inDep = true; dep = { id: id[1] }; }
      continue;
    }
    if (!inDep) continue;
    const bins = line.match(/^bins:\s*\[(.*)\]$/);
    if (bins) { dep.binsRaw = bins[1]; continue; }
    const kv = line.match(/^([a-z_]+):\s*(\S+)$/);
    if (kv && ["install", "probe", "source", "strip", "tool", "version", "target", "wrappers", "size_mb", "typescript"].includes(kv[1])) {
      dep[kv[1]] = kv[2];
    }
  }
  if (!dep || !dep.install || !dep.probe || !dep.source || !dep.version || !dep.binsRaw) return null;
  const installRel = dep.install.replace(/\/+$/, "");
  const rawBins = dep.binsRaw.split(",").map((s) => s.trim().replace(/^["']|["']$/g, "")).filter(Boolean);
  if (!rawBins.length) return null;
  const installParts = installRel.split("/");
  // "." 表示安装根本身就是 bin 目录（与 Rust 侧 sync_toolchain_active 同口径）。
  const bins = rawBins.map((b) => (b === "." ? installRel : installRel + "/" + b));
  const binDirs = rawBins.map((b) => (b === "."
    ? path.join(ROOT, ...installParts)
    : path.join(ROOT, ...installParts, ...b.split("/"))));
  return {
    id: dep.id,
    tool: dep.tool || tool,
    version: dep.version,
    target: dep.target || "",
    source: dep.source,
    strip: Number(dep.strip || 0),
    sizeMb: Number(dep.size_mb || 0),
    wrappers: dep.wrappers === "true",
    typescript: dep.typescript || "",
    installRel,
    probeRel: dep.probe,
    install: path.join(ROOT, ...dep.install.split("/")),
    probe: path.join(ROOT, ...dep.probe.split("/")),
    bins,
    binDirs,
    binsJoined: rawBins.join(","),
  };
}

/**
 * 目的：安装身份指纹——与 Rust 侧 `src/units/provision/domain.rs` 的 install_identity 逐字节同口径。
 * 为什么：env.js 装完把同一身份写进产品台账（data/.vm/state/deps.json），产品补齐时按探针 + 身份判「已装」，不重复下载。
 * 约束：材料布局 / schema 变更必须两侧同步（各有钉住用例）；pin 取 links.yaml 的 `<source>.sha256`。
 */
function installIdentity(dep) {
  const own = String(dep.sha256 || "").trim();
  const pin = (own || LINKS[dep.source + ".sha256"] || "").toLowerCase();
  const toolchain = dep.tool + "|" + dep.version + "|" + dep.target + "|" + dep.binsJoined + "|" + dep.wrappers +
    (dep.typescript ? "|typescript=" + dep.typescript : "");
  const material = "schema=1\nid=" + dep.id + "\nkind=toolchain\nsource=" + dep.source + "\npin=" + pin +
    "\nguest=\nfamily=\nsize=" + dep.sizeMb + "\ntoolchain=" + toolchain + "\n";
  return crypto.createHash("sha256").update(material, "utf8").digest("hex");
}

/** 目的：把 env.js 装好的工具链身份写进产品台账（保留其它条目；临时文件 + 改名，与产品写入口同形）。 */
function recordToolchainLedger(installed) {
  if (!installed.length) return;
  const file = path.join(ROOT, "data", ".vm", "state", "deps.json");
  let ledger = {};
  try {
    const cur = JSON.parse(fs.readFileSync(file, "utf8"));
    if (cur && typeof cur === "object" && !Array.isArray(cur)) ledger = cur;
  } catch (e) { /* 不在场或坏 JSON 都按空台账（与产品 read_ledger 同口径） */ }
  for (const dep of installed) {
    ledger[dep.id] = { identity: installIdentity(dep), placement: { install: dep.installRel, probe: dep.probeRel } };
  }
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + ".tmp";
  fs.writeFileSync(tmp, JSON.stringify(ledger, null, 2) + "\n");
  fs.renameSync(tmp, file);
}

/** 目的：把磁盘在场的工具链全部合并登记进 active.json（在场判据同产品台账：bin 目录全部在场）。 */
function registerInstalledToolchains() {
  const wanted = [];
  for (const tool of baseToolchainProfile()) {
    const dep = readToolchainDep(tool);
    if (!dep) continue;
    const ready = dep.binDirs.every((d) => {
      try { return fs.statSync(d).isDirectory(); } catch (e) { return false; }
    });
    if (ready) wanted.push({ id: dep.tool, version: dep.version, bin: dep.bins });
  }
  syncToolchainActive(wanted);
}

/**
 * 目的：把清单里的 python/node 装进项目内（与产品 provision 同一安装位置；解包即用，无包装）。
 * 约束：先解到临时目录、探针在场才 rename 替换旧目录；归档一次性下载（不做续传，与 Zig 同口径）。
 */
/**
 * 目的：给已解开的 Node 工具链装固定版本的 TypeScript（用该包自带的 npm；清单的 toolchain.typescript 有值才装）。
 * 约束：只用项目内缓存；--ignore-scripts；装完用 tsc --version 对版本。夹具包里没有 npm-cli 时如实跳过（不是真 Node 包）。
 */
function installNodeTypescript(dep) {
  if (!dep.typescript) return;
  const dir = path.dirname(dep.probe);
  const layouts = [
    { npm: path.join(dir, "node_modules", "npm", "bin", "npm-cli.js"), prefix: dir },
    { npm: path.join(dir, "..", "lib", "node_modules", "npm", "bin", "npm-cli.js"), prefix: path.resolve(dir, "..") },
  ].map((x) => ({ npm: path.normalize(x.npm), prefix: path.normalize(x.prefix) }));
  const one = layouts.find((x) => fs.existsSync(x.npm));
  if (!one) {
    log("node 自带 npm 不在场，跳过 TypeScript " + dep.typescript + "（残缺包）");
    return;
  }
  const cache = path.join(TOOLS, "npm-cache");
  fs.mkdirSync(cache, { recursive: true });
  log("installing TypeScript " + dep.typescript + " into " + path.relative(ROOT, one.prefix) + " ...");
  const r = spawnSync(process.execPath, [
    one.npm, "install", "--global", "--prefix", one.prefix,
    "--ignore-scripts", "--no-audit", "--no-fund", "--cache", cache, "typescript@" + dep.typescript,
  ], { stdio: "inherit", env: { ...process.env, npm_config_update_notifier: "false" } });
  if (r.error || r.status !== 0) die("TypeScript " + dep.typescript + " 安装失败：" + (r.error ? r.error.message : "exit " + r.status));
  const pkg = path.join(one.prefix, IS_WIN ? "node_modules" : "lib/node_modules", "typescript", "bin", "tsc");
  if (!fs.existsSync(pkg)) die("TypeScript 装完没有 tsc：" + pkg);
  const v = spawnSync(process.execPath, [pkg, "--version"], { encoding: "utf8" });
  if (v.status !== 0 || !String(v.stdout || "").includes(dep.typescript)) {
    die("TypeScript 版本自证失败：期望 " + dep.typescript + "，实际 " + String(v.stdout || v.stderr || "").trim());
  }
  log("TypeScript " + dep.typescript + " ready: " + path.relative(ROOT, pkg));
}

function installRuntimeToolchain(dep) {
  const url = link(dep.source);
  const want = link(dep.source + ".sha256").toLowerCase();
  fs.mkdirSync(TOOLS, { recursive: true });
  const ext = url.endsWith(".zip") ? ".zip" : url.endsWith(".tar.xz") ? ".tar.xz" : ".tar.gz";
  const archive = path.join(TOOLS, dep.tool + ext);
  fs.rmSync(archive, { force: true });
  log("downloading " + url + " (about " + dep.sizeMb + " MB)");
  if (!download(url, archive, false)) {
    die("下载没有完成（网络中断？）。重跑会重新下载整份；也可以手动把归档放到 " + archive + "。");
  }
  verifyArchiveHash(archive, dep, url, want);
  const tmp = dep.install + ".tmp-" + process.pid;
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.mkdirSync(tmp, { recursive: true });
  log("extracting " + dep.tool + "...");
  // Windows 一律用 System32 的 bsdtar 全路径：Git Bash 会把 GNU tar 排在 PATH 前面，
  // 它把 -C D:\… 的盘符冒号当远程主机语法（CI 实证 "Cannot connect to D:"）；bsdtar 认 Windows 路径，且 zip/gz/xz 都能读。
  const tar = IS_WIN ? zipTar() : "tar";
  const t = tar
    ? spawnSync(tar, ["-xf", archive, "-C", tmp], { stdio: "inherit" })
    : { error: new Error("没有能读归档的 tar 实现（Windows 10 1803+ 自带 System32\\tar.exe）"), status: 1 };
  if (t.error || t.status !== 0) {
    fs.rmSync(tmp, { recursive: true, force: true });
    die("解包 " + archive + " 失败：检查系统 tar（Windows 10 1803+ / Linux / macOS 都应有）。");
  }
  let src = tmp;
  for (let i = 0; i < dep.strip; i++) {
    const dirs = fs.readdirSync(src, { withFileTypes: true }).filter((e) => e.isDirectory());
    if (dirs.length !== 1) {
      fs.rmSync(tmp, { recursive: true, force: true });
      die("解包后第 " + (i + 1) + " 层不是单一目录，无法按清单 strip=" + dep.strip + " 剥壳。");
    }
    src = path.join(src, dirs[0].name);
  }
  const probeRel = path.relative(dep.install, dep.probe);
  if (!fs.existsSync(path.join(src, probeRel))) {
    fs.rmSync(tmp, { recursive: true, force: true });
    die("解出的包里找不到探针（" + dep.tool + "）：" + probeRel + "——归档内容与清单布局不符。");
  }
  fs.rmSync(dep.install, { recursive: true, force: true });
  fs.mkdirSync(path.dirname(dep.install), { recursive: true });
  fs.renameSync(src, dep.install);
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.rmSync(archive, { force: true });
  log("project-local " + dep.tool + " ready: " + path.relative(ROOT, dep.install));
  if (dep.tool === "node") installNodeTypescript(dep);
}

/**
 * 目的：补齐运行前提工具链（python / node）——与 Rust 同等待遇：缺就征得同意装进项目内。
 * 约束：探针在场就跳过（产品 provision 装过的不动）；无 TTY 且没 --yes 不下载、如实报；
 *   装完写产品台账身份并合并登记 active.json。返回仍缺的工具 id 列表。
 */
async function ensureRuntimeToolchains(yes) {
  const missing = [];
  const installed = [];
  for (const tool of baseToolchainProfile().filter((t) => t !== "cc")) {
    const dep = readToolchainDep(tool);
    if (!dep) {
      log("dependencies.yaml 缺少当前平台的 toolchain." + tool + " 条目（" + TARGET_KEY + "）：跳过");
      missing.push(tool);
      continue;
    }
    if (fs.existsSync(dep.probe)) continue;
    const ans = await ask("把项目内 " + tool + " " + dep.version + "（约 " + dep.sizeMb + "MB）装进 " +
      path.relative(ROOT, dep.install) + " 吗？[y/N] ", { yes });
    if (ans === null || ans.trim().toLowerCase() !== "y") {
      console.error("[env] " + tool + " 未安装" + (ans === null ? "（无交互终端，不擅自下载）" : "") +
        "；node env.js setup --yes 或产品 node start.js --provision --ensure=toolchain --yes 可补齐。");
      missing.push(tool);
      continue;
    }
    installRuntimeToolchain(dep);
    installed.push(dep);
  }
  recordToolchainLedger(installed);
  return missing;
}

function status() {
  const r = resolve({});
  const lines = [
    "os: " + OS_KEY,
    "platform dir: " + PLATFORM_DIR,
    "project cargo: " + (findProjectCargo() || "(none)"),
    "ambient cargo: " + (findAmbientCargo() || "(none)"),
  ];
  if (IS_WIN) {
    const override = process.env.SOLOMNI_MINGW_BIN;
    lines.push("binutils: " + (override && binutilsReady(override) ? override + "（SOLOMNI_MINGW_BIN）" :
      binutilsReady(WINLIBS_BIN) ? WINLIBS_BIN : "(not ready)"));
  }
  const tc = activeToolchains();
  if (tc) {
    const facts = tc.tools.map((t) => t.id + " " + t.version).join("、");
    lines.push("toolchains: 项目内 " + (facts || "(无在场工具)")
      + (tc.missing.length ? "；缺 " + tc.missing.join("、") + "（node env.js setup 可补齐）" : ""));
    lines.push("project node: " + (tc.nodeBin || "(不在场)"));
  } else {
    lines.push("toolchains: 未登记（node env.js setup 可补齐 " + baseToolchainProfile().join("/") + "）");
  }
  if (!r) {
    lines.push("resolved: (not found)");
    lines.push("build: 不可用 —— 项目内与 PATH 上都没有 cargo（补全：node env.js setup）");
    console.log(lines.join("\n"));
    return;
  }
  // 状态是诊断入口：给出 host 与**构建探测**结论，不出现"就绪但构建不了"的假绿。
  const p = probeBuild(r);
  lines.push("resolved: " + r.cargo + " [" + r.source + "]");
  lines.push("host: " + (p.host || "(读不到)"));
  lines.push("build: " + (p.ok ? "可用" : "不可用 —— " + (firstError(p.detail) || "构建探测失败")));
  if (!IS_WIN) {
    const dep = buildCC();
    const project = buildCCReady(dep);
    const hostCC = project ? null : findOnPath("cc", envPath(r.env));
    lines.push("build cc: " + (project ? "项目内 " + path.relative(ROOT, dep.bin)
      : hostCC ? "宿主 " + hostCC : "缺失（node env.js setup 可自举 Zig cc）"));
  }
  if (r.source === "ambient") lines.push("borrow: " + (p.ok ? "借用" : "不借用（ensure / setup 会装项目内工具链）"));
  if (IS_WIN) {
    lines.push("dlltool: " + (!p.host || /-gnu$/.test(p.host) ? "需要（GNU 目标）" : "不需要（host 不是 GNU）"));
  }
  console.log(lines.join("\n"));
}

function printEnv() {
  const r = resolve({});
  if (!r) {
    console.error(JSON.stringify({ osKey: OS_KEY, ok: false, platformDir: PLATFORM_DIR }, null, 2));
    process.exitCode = 1;
    return;
  }
  const p = probeBuild(r);
  // 临时目录也钉在项目内：导出的环境与 dev.js / run-tests.js / start.js 实际用的是同一份。
  pinTemp(r.env);
  const pathKey = Object.keys(r.env).find((k) => k.toUpperCase() === "PATH") || "PATH";
  console.log(JSON.stringify({
    osKey: r.osKey, cargo: r.cargo, source: r.source, cargoHome: r.cargoHome,
    rustupHome: r.env.RUSTUP_HOME || r.rustupHome,
    platformDir: r.platformDir, toolsDir: r.toolsDir, mingwBin: r.mingwBin,
    host: p.host, canBuild: p.ok,
    nodeBin: r.nodeBin, toolchains: r.toolchains, toolchainMissing: r.toolchainMissing,
    // 给「要在终端直接敲 cargo」的人一份完整变量表（机器读；就是解析后的那一份，不另拼一套）。
    // 借用系统 rustup 时 RUSTUP_HOME 如实给系统值（未导出时给 rustup 的默认目录）。
    env: Object.assign({
      PATH: r.env[pathKey] || "",
      CARGO_HOME: r.env.CARGO_HOME || "",
      RUSTUP_HOME: r.env.RUSTUP_HOME || path.join(require("os").homedir(), ".rustup"),
      TMP: r.env.TMP || "",
      TMPDIR: r.env.TMPDIR || "",
      TEMP: r.env.TEMP || "",
    }, r.toolchainEnv),
  }, null, 2));
}

async function main() {
  const argv = process.argv.slice(2);
  if (argv.includes("--print-env")) return printEnv();
  if (argv.includes("setup")) {
    const r = await ensure({ yes: argv.includes("--yes") });
    log("environment ready: " + r.cargo);
    return;
  }
  return status();
}

// 只导出入口层（dev.js / setup-dev.js / start.js / 门禁的 tests/lib/proc.js）真正用到的这些；
// 路径常量、下载与安装细节是这个文件自己的实现。readToolchainDep / installIdentity 供自检钉住跨语言身份口径。
module.exports = { resolve, ensure, ensureProject, pinTemp, findProjectCargo, osKey: OS_KEY, probeBuild, readToolchainDep, installIdentity, projectNodeBin, reexecProjectNode, holdConsoleWhile, devZigDep, devZigReady, ensureDevZig, devCrateDep, devCrateReady, ensureDevCrate, rustupInitArgs, crossCC, meetsRustVersion, requiredRustVersion };

if (require.main === module) main();
