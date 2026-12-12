/**
 * 结构审查·单元种类与依赖方向：一个单元「能依赖谁」只由它的种类决定，种类写在 units.yaml。
 * 目的：把「方向约束」钉在机器能判的事实上——pure 由路径判定、kernel 由 Cargo 判定，只剩
 *   机制 / 用例这一个二值需要人写；不再有手写的层号，也不再有「同环 rank」这种二阶顺序。
 * 管：
 *   - 形状：盘上每个单元都在表里、表里的单元都有目录；三种种类都不许空；
 *           `pure` 必须正好是 src/units/pure/ 的子目录（路径是这条不变量的编码，表只做双向对账）。
 *   - 闭包 B：pure 单元的依赖闭包只含 pure 单元。
 *   - 闭包 C：mechanism 单元的依赖闭包不含 usecase 单元。
 *   - 内容：pure 单元不得出现 IO、ports/、可变全局；只准依赖 kernel 的纯契约值。
 * 不管：成环由 structure/dependency 的强连通分量判（这里按闭包遍历，不重复报环）；
 *       端口归属、值形状、api 面走各自的门禁。
 * 只回执：高度（按全图现算的深度）、扇出、纯转发边。
 * 联动：units.yaml（唯一权威）、dependency.js 的 stripTestModules、unitpath.js 的桶判据、
 *       docs-sync.mjs 与 graph.js（生成段与结构图同源）、unit-buckets.js（单元清单对账）。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { stripTestModules } = require("./dependency.js");
const { BUCKETS, unitDir } = require("./unitpath.js");
const { rel } = require("../../lib/fsutil.js"); // 仓库相对路径只有这一处实现

const TABLE = "units.yaml";
/** 种类由内到外：序号只用于判「闭包里有没有更外的种类」，不是层号。 */
const KINDS = ["pure", "mechanism", "usecase"];
const LABEL = { pure: "纯", mechanism: "状态与机制", usecase: "用例" };
const levelOf = (kind) => KINDS.indexOf(kind);

/** 盘上的单元名：三个角色桶（pure / resource / business）里各再收一层的单元。 */
const dirsOf = (root) => {
  const base = path.join(root, "src", "units");
  const out = [];
  for (const e of fs.readdirSync(base, { withFileTypes: true })) {
    if (!e.isDirectory()) continue;
    if (!BUCKETS.has(e.name)) { out.push(e.name); continue; }
    for (const p of fs.readdirSync(path.join(base, e.name), { withFileTypes: true })) if (p.isDirectory()) out.push(p.name);
  }
  return out.sort();
};

const rsFilesOf = (dir) => {
  const out = [];
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...rsFilesOf(p));
    else if (e.name.endsWith(".rs")) out.push(p);
  }
  return out;
};

/** 解析单元表：一行一条「单元: 种类」，井号之后是注释。返回 Map 与表自身的格式问题。 */
function parseUnits(root) {
  const kinds = new Map();
  const problems = [];
  const file = path.join(root, TABLE);
  if (!fs.existsSync(file)) return { kinds, problems: ["单元表：缺少 " + TABLE + "（单元种类的唯一权威）"] };
  let lineNo = 0;
  for (const raw of fs.readFileSync(file, "utf8").split(/\r?\n/)) {
    lineNo++;
    const line = raw.replace(/#.*$/, "").trim();
    if (!line) continue;
    const m = line.match(/^([a-z_][a-z0-9_]*):\s*([a-z]+)$/);
    if (!m) { problems.push("单元表：" + TABLE + " 第 " + lineNo + " 行不是「单元: 种类」：" + raw.trim()); continue; }
    if (!KINDS.includes(m[2])) { problems.push("单元表：" + TABLE + " 第 " + lineNo + " 行的种类 " + m[2] + " 越界——只许 " + KINDS.join(" / ")); continue; }
    if (kinds.has(m[1])) { problems.push("单元表：" + TABLE + " 里 " + m[1] + " 登记了两次"); continue; }
    kinds.set(m[1], m[2]);
  }
  return { kinds, problems };
}

/** 表形状：盘上与表双向全覆盖；三种种类非空；pure 必须正好是 src/units/pure/ 的子目录。 */
function shapeProblems(root, kinds, dirs) {
  const problems = [];
  for (const d of dirs) if (!kinds.has(d)) problems.push("单元表：src/units/" + d + "/ 没有在 " + TABLE + " 里登记种类");
  for (const name of kinds.keys()) if (!dirs.includes(name)) problems.push("单元表：" + TABLE + " 里的 " + name + " 在 src/units/ 下没有目录");
  for (const kind of KINDS) {
    if (![...kinds.values()].includes(kind)) problems.push("单元表：种类 " + kind + "（" + LABEL[kind] + "）没有任何单元——种类是规则，空种类说明这张表已经不描述架构");
  }
  const pure = path.join(root, "src", "units", "pure");
  if (fs.existsSync(pure)) {
    const real = fs.readdirSync(pure, { withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => e.name).sort();
    const want = [...kinds].filter(([, k]) => k === "pure").map(([n]) => n).sort();
    if (real.join(",") !== want.join(",")) {
      problems.push("单元表：pure 必须正好是 src/units/pure/ 的子目录；现在盘上 [" + real.join("、") + "]，表里 [" + want.join("、") + "]");
    }
  }
  return problems;
}

/** 依赖边：单元 A 的文件引用了 crate::units::[桶::]B（剔除注释与测试模块）。
 *  同一对边只记首个命中文件与引用处数；forward 记「这条边全是 pub use 再导出」。 */
const EDGE = new RegExp("crate::units::(?:(?:" + [...BUCKETS].join("|") + ")::)?([a-z_][a-z0-9_]*)", "g");
function edgesOf(root, dirs) {
  const edges = new Map();
  for (const cap of dirs) {
    for (const f of rsFilesOf(unitDir(root, cap))) {
      const text = stripTestModules(fs.readFileSync(f, "utf8"));
      for (const raw of text.split(/\r?\n/)) {
        if (!raw.trim() || raw.trim().startsWith("//")) continue;
        const forward = /^\s*pub\s+use\b/.test(raw);
        for (const m of raw.matchAll(EDGE)) {
          const to = m[1];
          if (to === cap || BUCKETS.has(to)) continue;
          const key = cap + ">" + to;
          const hit = edges.get(key);
          if (hit) {
            hit.refs++;
            if (!forward) hit.forward = false;
          } else edges.set(key, { file: f, refs: 1, forward: forward });
        }
      }
    }
  }
  return edges;
}

/** 出边表：from → [to…]。闭包与深度都从它走，不给每个单元重扫边集。 */
function adjacency(edges) {
  const out = new Map();
  for (const key of edges.keys()) {
    const [from, to] = key.split(">");
    if (!out.has(from)) out.set(from, []);
    out.get(from).push(to);
  }
  return out;
}

/** 依赖闭包：每个单元能到达的全部单元，附带一条最短路径（诊断用）。
 *  用 visited 防环：成环由 structure/dependency 判，这里不重复报，也不许死循环。 */
function closureOf(edges) {
  const adj = adjacency(edges);
  const out = new Map();
  for (const start of adj.keys()) {
    const seen = new Map([[start, [start]]]);
    const queue = [start];
    while (queue.length) {
      const cur = queue.shift();
      for (const next of adj.get(cur) || []) {
        if (seen.has(next)) continue;
        seen.set(next, seen.get(cur).concat([next]));
        queue.push(next);
      }
    }
    seen.delete(start);
    out.set(start, seen);
  }
  return out;
}

/** 闭包判据：B（pure 只到 pure）与 C（mechanism 不到 usecase），按种类序号一次判完。 */
function directionProblems(kinds, edges) {
  const problems = [];
  const closure = closureOf(edges);
  for (const [from, reached] of [...closure].sort()) {
    const kf = kinds.get(from);
    if (kf === undefined) continue;
    for (const [to, pathUnits] of [...reached].sort()) {
      const kt = kinds.get(to);
      if (kt === undefined) continue;
      if (levelOf(kt) > levelOf(kf)) {
        problems.push("单元方向：" + from + "（" + kf + "）的依赖闭包里有 " + to + "（" + kt + "）：" + pathUnits.join(" → ")
          + "——闭包只能走到同种类或更内的单元");
      }
    }
  }
  return problems;
}

/** 高度：按全图现算的深度（1 + 最深依赖），只回执，不当判据。 */
function depthsOf(kinds, edges) {
  const adj = adjacency(edges);
  const depth = new Map();
  const open = new Set();
  const of = (u) => {
    if (depth.has(u)) return depth.get(u);
    if (open.has(u)) return 0;
    open.add(u);
    let top = 0;
    for (const v of adj.get(u) || []) top = Math.max(top, of(v));
    open.delete(u);
    depth.set(u, top + 1);
    return top + 1;
  };
  for (const u of kinds.keys()) of(u);
  return depth;
}

/** 内容判据：纯单元不得有 IO、端口、可变全局；kernel 只准用纯契约值。 */
function pureProblems(root, unit) {
  const problems = [];
  const dir = unitDir(root, unit);
  if (fs.existsSync(path.join(dir, "ports"))) problems.push("纯单元：" + unit + " 不得有 ports/ 目录（端口是 IO 的门，纯单元不设门）");
  const bad = [
    [/^\s*use\s+(std::(?:fs|net|process|env|thread)|tokio|reqwest|sqlx)\b/, "IO 依赖"],
    [/^\s*(?:pub\s+)?static\s+mut\b/, "可变全局"],
    [/\blazy_static!?\s*\{/, "可变全局（lazy_static）"],
    [/\b(?:Mutex|RwLock|OnceLock|OnceCell|Atomic[A-Z]\w*)\b/, "状态/同步原语"],
  ];
  for (const f of rsFilesOf(dir)) {
    const text = stripTestModules(fs.readFileSync(f, "utf8"));
    const at = rel(root, f);
    text.split(/\r?\n/).forEach((line, i) => {
      if (!line.trim() || line.trim().startsWith("//")) return;
      for (const [re, why] of bad) if (re.test(line)) problems.push("纯单元：" + unit + " 出现" + why + "，见 " + at + ":" + (i + 1));
      // kernel 是 crate 不是业务：纯契约值（contracts、api 的两个值面）可用；机制面与访问器不行。
      if (/^\s*use\s+crate::kernel\b/.test(line) && !/^\s*use\s+crate::kernel::(?:contracts\b|api::(?:types|note)\b)/.test(line))
        problems.push("纯单元：" + unit + " 依赖 kernel 的机制面（只准 contracts 与 api::types/note 的纯值），见 " + at + ":" + (i + 1));
    });
  }
  return problems;
}

/** 判据入口：返回 problems（失败）与 notes（只报不拦）。 */
function units(root) {
  const { kinds, problems: tableProblems } = parseUnits(root);
  const dirs = dirsOf(root);
  const problems = tableProblems.concat(shapeProblems(root, kinds, dirs));
  if (problems.length) return { problems, notes: [] };

  const edges = edgesOf(root, dirs);
  problems.push(...directionProblems(kinds, edges));
  for (const [unit, kind] of [...kinds].sort()) if (kind === "pure") problems.push(...pureProblems(root, unit));

  const depth = depthsOf(kinds, edges);
  const notes = [];
  for (const kind of KINDS) {
    const members = [...depth].filter(([u]) => kinds.get(u) === kind).sort((x, y) => y[1] - x[1] || x[0].localeCompare(y[0]));
    if (members.length) notes.push("种类 " + kind + "（" + LABEL[kind] + "）高度（只回执）：" + members.map(([u, d]) => u + " " + d).join("、"));
  }
  const forward = [...edges].filter(([, info]) => info.forward).map(([key]) => key.replace(">", " → ")).sort();
  if (forward.length) notes.push("单元表：纯转发边（只 pub use 再导出，不当真依赖，只回执）：" + forward.join("、"));
  const fanout = new Map();
  for (const key of edges.keys()) {
    const from = key.split(">")[0];
    fanout.set(from, (fanout.get(from) || 0) + 1);
  }
  const rows = [...fanout].sort((x, y) => y[1] - x[1] || x[0].localeCompare(y[0]));
  if (rows.length) notes.push("单元表：扇出（只回执，不设预算）：" + rows.map(([c, n]) => c + " " + n).join("、"));
  return { problems, notes };
}

module.exports = { EDGE, units, parseUnits, edgesOf, dirsOf, rsFilesOf, closureOf, depthsOf, directionProblems, unitDir, KINDS, LABEL, levelOf };

/** 命令行：打印单元表、闭包判据与高度；种类由人决定，没有 --write。 */
if (require.main === module) {
  const root = path.resolve(__dirname, "..", "..", "..");
  const { kinds } = parseUnits(root);
  const dirs = dirsOf(root);
  const edges = edgesOf(root, dirs);
  const depth = depthsOf(kinds, edges);
  console.log("种类          单元            依赖数  高度");
  for (const [cap, kind] of [...kinds].sort((x, y) => levelOf(x[1]) - levelOf(y[1]) || x[0].localeCompare(y[0]))) {
    const n = [...edges.keys()].filter((k) => k.startsWith(cap + ">")).length;
    console.log(kind.padEnd(14) + cap.padEnd(16) + String(n).padEnd(8) + (depth.get(cap) || 0));
  }
  const r = units(root);
  for (const p of r.problems) console.log("失败：" + p);
  for (const n of r.notes) console.log("回执：" + n);
  process.exit(r.problems.length ? 1 : 0);
}
