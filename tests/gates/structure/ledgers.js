/**
 * 结构审查·账本：缺口账格式与现状路径、外部连接台账（links.yaml）、依赖清单校验值格式。
 * 目的：这些是"某份清单守护另一处事实"的段落，人一定会忘记同步，所以只能机器比对。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");
const { linkValueProblem } = require("../../lib/parsers.js");

const IS_WIN = process.platform === "win32";
const OS_KEY = IS_WIN ? "windows" : process.platform === "darwin" ? "macos" : "linux";

/** 缺口账文件清单：唯一的四处账本（平台层 + 跨平台层 + 全局）；本平台那本排首位。
 * 约束：去重——OS_KEY 与写死的平台名本是同一本，不去重会让同一本账的违例被报两遍。 */
function gapFiles(root) {
  const platforms = [...new Set([OS_KEY, "windows", "linux", "macos"])];
  return [
    path.join(root, "tests", "gaps.yaml"),
    path.join(root, "tests", "cross-platform", "gaps.yaml"),
    ...platforms.map((p) => path.join(root, "tests", p, "gaps.yaml")),
  ];
}

/** 每条缺口必须有 scope/level/why/how/accept/blocked_by（缺一个就无法验收）。 */
function gapFormat(root) {
  const problems = [];
  for (const f of gapFiles(root)) {
    if (!fs.existsSync(f)) { problems.push("缺缺口账：" + rel(root, f)); continue; }
    const blocks = fs.readFileSync(f, "utf8").split(/^\s*-\s*id:/m).slice(1);
    blocks.forEach((b, i) => {
      for (const key of ["scope", "level", "why", "how", "accept", "blocked_by"]) {
        if (!new RegExp("^\\s+" + key + ":", "m").test(b)) problems.push(rel(root, f) + " 第 " + (i + 1) + " 条缺口缺 " + key);
      }
    });
  }
  return problems;
}

/** 不参与路径比对的顶层目录，两类：
 *  - 运行期落点与工具产物（`data/` 是产品盘面，`target/` `.tools/` 与缓存类目录是构建 / 工具产物）：
 *    它们在仓库里本就不存在，账本指它们不算写错；
 *  - 产品根锚的登记处（`.home/`：`AGENTS.md` 的路径硬约束把它列为例外，可随产品根整体迁移）：
 *    排掉它同时保证判据不随「这台机器装配过产品根没有」而变——否则同一本账在两台机器上一红一绿。 */
const NON_REPO_DIRS = new Set(["data", "target", "node_modules", ".git", ".tmp", ".tools", ".home"]);

/** 缺口 `why` 点名的仓库路径必须存在：`why` 写的是现状与证据所在，路径一指向已删文件，
 *  后来者就照着不存在的载体读事实（`how` / `accept` 允许点名**要新建**的文件，不在本检查内）。
 * 目的：条目与代码同批演进时，人记不住哪份载体已经被删——这类残留只能机器挡。
 * 约束：判据目录从仓库顶层**派生**（写死一份前缀表 = 给新目录留漏判），只排掉 `NON_REPO_DIRS`；
 *   不带目录的裸文件名（`module.yaml` 这类通用形）不判——它可能只是泛指而不是引用。 */
function gapPaths(root) {
  const problems = [];
  let dirs;
  try {
    dirs = fs
      .readdirSync(root, { withFileTypes: true })
      .filter((e) => e.isDirectory() && !NON_REPO_DIRS.has(e.name))
      .map((e) => e.name.replace(/\./g, "\\."));
  } catch (e) {
    return [rel(root, root) + " 读不到仓库顶层目录，缺口账的路径比对没跑：" + e.message];
  }
  if (!dirs.length) return [rel(root, root) + " 顶层没派出任何目录，缺口账的路径比对没跑"];
  const pathRe = new RegExp("(?<![\\w./-])((?:" + dirs.join("|") + ")/[\\w./-]*[\\w])", "g");
  for (const f of gapFiles(root)) {
    if (!fs.existsSync(f)) continue;
    // 条目头之前的文件注释不判（它写的是账本口径，不是某条缺口的现状）。
    fs.readFileSync(f, "utf8").split(/^ {0,2}-\s*id:/m).slice(1).forEach((block) => {
      // 取整段 why：既含 `why: |` 的块内行，也含 `why: 判据在 src/...` 这种内联首行
      // （首行漏判等于整条现状都不判）；到下一个两空格缩进的键为止，不依赖字段书写顺序。
      const why = (block.match(/\n\s{2}why:([\s\S]*?)(?=\n\s{2}\w+:|$)/) || [])[1] || "";
      for (const m of why.matchAll(pathRe)) {
        if (!fs.existsSync(path.join(root, m[1]))) {
          problems.push(rel(root, f) + " 的 why 指向不存在的路径：" + m[1]);
        }
      }
    });
  }
  return problems;
}

/** 外部连接台账：值必须 https、域在白名单、键不重复、校验值与链接成对、键必须有人消费（死数据也算违例）。 */
function links(root) {
  const problems = [];
  const linksFile = path.join(root, "links.yaml");
  const linkDomains = ["rustup", "winlibs", "release", "guest", "smbd", "toolchain", "devtool"];
  if (!fs.existsSync(linksFile)) {
    problems.push("缺外部连接台账：links.yaml");
    return problems;
  }
  const declared = new Map();
  for (const raw of fs.readFileSync(linksFile, "utf8").split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const m = line.match(/^([A-Za-z0-9_.-]+):\s*(\S+)\s*$/);
    if (!m) { problems.push("links.yaml 不是扁平的 键: 值：" + raw); continue; }
    const key = m[1];
    const bad = linkValueProblem(key, m[2]);
    if (bad) problems.push(bad);
    if (!linkDomains.includes(key.split(".")[0])) problems.push("links.yaml 的域不在白名单（" + linkDomains.join(" / ") + "）：" + key);
    if (declared.has(key)) problems.push("links.yaml 重复键：" + key);
    declared.set(key, m[2]);
  }
  // 校验值必须与真实存在的链接成对：写成孤儿键 = 它守护的那条连接根本不存在。
  for (const [k] of declared) {
    if (!k.endsWith(".sha256")) continue;
    const base = k.slice(0, -".sha256".length);
    if (!declared.has(base) || !/^https:\/\//.test(declared.get(base) || "")) {
      problems.push("links.yaml 的校验值没有对应的链接键：" + k + "（应为 " + base + " 的 .sha256）");
    }
  }
  const used = new Set();
  const scanLinkUses = (abs) => {
    if (!fs.existsSync(abs)) return;
    for (const m of fs.readFileSync(abs, "utf8").matchAll(/\blink\("([A-Za-z0-9_.-]+)"\)/g)) used.add(m[1]);
  };
  // 消费点：环境层（rustup / MinGW 引导）与依赖清单的 source（工具链与产品侧下载源都在 dependencies.yaml）。
  scanLinkUses(path.join(root, "env.js"));
  // 开发环境清单也按名字登记下载源（dev-tools.js 的 zig.sources 与 crates.sources），由 env.js 解析成 link()：引用了键就算消费点。
  const toolsFile = path.join(root, "dev-tools.js");
  if (fs.existsSync(toolsFile)) {
    for (const m of fs.readFileSync(toolsFile, "utf8").matchAll(/"([A-Za-z0-9_.-]+)"/g)) {
      if (declared.has(m[1])) used.add(m[1]);
    }
  }
  const depsFile = path.join(root, "dependencies.yaml");
  if (fs.existsSync(depsFile)) {
    for (const m of fs.readFileSync(depsFile, "utf8").matchAll(/^\s*source:\s*([A-Za-z0-9_.:/-]+)\s*$/gm)) {
      if (!m[1].includes(":")) used.add(m[1]);
    }
  }
  const walkSrc = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walkSrc(p);
      else if (e.name.endsWith(".rs")) scanLinkUses(p);
    }
  };
  const srcDir = path.join(root, "src");
  if (fs.existsSync(srcDir)) walkSrc(srcDir);
  // 校验值跟着它守护的那条链接一起被消费：代码按 源名 加 .sha256 取，所以"基础链接有人用"就等于验过。
  const consumed = new Set(used);
  for (const k of declared.keys()) {
    if (!k.endsWith(".sha256")) continue;
    if (used.has(k.slice(0, -".sha256".length))) consumed.add(k);
  }
  for (const k of used) if (!declared.has(k)) problems.push("links.yaml 缺被引用的键：" + k);
  for (const k of declared.keys()) if (!consumed.has(k)) problems.push("links.yaml 的键没有消费点（死数据）：" + k);
  return problems;
}

/** 依赖清单的校验值：写了就必须是 64 位十六进制（与 links.yaml 同一口径）；不写 = 没 pin。 */
function depsSha256(root) {
  const problems = [];
  const depsLedger = path.join(root, "dependencies.yaml");
  if (!fs.existsSync(depsLedger)) return problems;
  fs.readFileSync(depsLedger, "utf8").split(/\r?\n/).forEach((line, i) => {
    const m = line.match(/^\s+sha256:\s*(\S+)\s*$/);
    if (m && !/^[a-f0-9]{64}$/i.test(m[1])) problems.push("dependencies.yaml:" + (i + 1) + " 的 sha256 必须是 64 位十六进制");
  });
  return problems;
}

module.exports = { gapFiles, gapFormat, gapPaths, links, depsSha256 };
