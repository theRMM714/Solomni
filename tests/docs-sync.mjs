#!/usr/bin/env node
/**
 * 生成段同步：把机器可读事实生成到文档标记之间（文档不手写这些内容）。
 * 来源（唯一）：
 * - platform-status：src/units/business/vm/domain/exec.rs 的 VERIFIED_HOSTS + tests/<平台>/gaps.yaml 的条目数；
 * - gate-steps：tests/gates/steps.js 的 listModel()（与 `node run-tests.js --list --json` 同源），取 "T0 " 前缀步骤；
 * - success-markers：tests/lib/markers.js 的 MARKERS（标记的唯一声明）；
 * - unit-table：units.yaml 的单元种类表（单元种类的唯一权威，文档里的表不手写）；
 * - mutation-scope：各单元 `tests/specs/<unit>.yaml` 的 `mutation` 块（突变范围的唯一声明处）；
 * - dependency-map：单元之间的依赖边，取自 `tests/gates/structure/units.js` 的 parseUnits + edgesOf（与 Structure.html 同源）。
 * 用法：node tests/docs-sync.mjs [--check|--write]；默认 --check（CI / --docs 用）。
 */
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const HOSTS_FILE = path.join(ROOT, "src", "units", "business", "vm", "domain", "exec.rs");
const PLATFORMS = ["linux", "windows", "macos"];
const NAMES = { linux: "Linux", windows: "Windows", macos: "macOS" };
const NAMES_EN = { linux: "Linux", windows: "Windows", macos: "macOS" };

function verifiedHosts() {
  const text = fs.readFileSync(HOSTS_FILE, "utf8");
  const m = text.match(/const\s+VERIFIED_HOSTS\s*:[^=]*=\s*&\[([^\]]*)\]/);
  if (!m) throw new Error("找不到 VERIFIED_HOSTS：" + HOSTS_FILE);
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
}
function gapCount(platform) {
  const f = path.join(ROOT, "tests", platform, "gaps.yaml");
  if (!fs.existsSync(f)) return 0;
  return fs.readFileSync(f, "utf8").split("\n").filter((l) => /^- id:/.test(l)).length;
}
function platformStatus() {
  const verified = verifiedHosts();
  const unverified = PLATFORMS.filter((p) => !verified.includes(p) && gapCount(p) > 0);
  const zh = "已真机验收：" + verified.map((p) => NAMES[p] || p).join("、") +
    (unverified.length ? "；未验：" + unverified.map((p) => NAMES[p] || p).join("、") + "（缺口见 " + unverified.map((p) => "`tests/" + p + "/gaps.yaml`").join("、") + "）" : "") + "。";
  const en = "Verified on real hardware: " + verified.map((p) => NAMES_EN[p] || p).join(", ") +
    (unverified.length ? "; not verified: " + unverified.map((p) => NAMES_EN[p] || p).join(", ") + " (gaps in " + unverified.map((p) => "`tests/" + p + "/gaps.yaml`").join(", ") + ")" : "") + ".";
  return { verified, unverified, zh, en };
}

/** T0 步骤：名称 / 可行状态 / 环境跳过出口，全部取自 steps.listModel()。 */
function t0Steps() {
  const steps = require("./gates/steps.js").listModel();
  return steps.filter((s) => s.name.indexOf("T0 ") === 0);
}
function renderGateSteps() {
  const steps = t0Steps();
  if (!steps.length) throw new Error("steps.listModel() 里没有 T0 步骤");
  const rows = steps.map((s) => "| `" + s.name + "` | " + s.status.join(" / ") + " | " + (s.envSkip ? s.envSkip : "—") + " |");
  const optional = steps.filter((s) => s.status.indexOf("env-skip") >= 0).length;
  const hard = steps.length - optional;
  return [
    "<!-- BEGIN:gate-steps -->",
    "| 步骤（报告 `steps[].step`） | 可行状态（`status[]`） | 环境跳过（`envSkip`） |",
    "| --- | --- | --- |",
    ...rows,
    "",
    "> " + steps.length + " 项：" + hard + " 项没有环境跳过出口（不过即硬失败），" + optional + " 项在工具 / 环境不具备时可记 `env-skip`（不算通过）。",
    "<!-- END:gate-steps -->",
  ].join("\n");
}

/** 成功标记：文本 / 含义 / 产生处，全部取自 markers.MARKERS。 */
function renderSuccessMarkers() {
  const list = require("./lib/markers.js").MARKERS;
  if (!list || !list.length) throw new Error("markers.MARKERS 为空");
  const rows = list.map((m) => "| `" + m.text + "` | " + m.meaning + " | `" + m.owner + "` |");
  return [
    "<!-- BEGIN:success-markers -->",
    "| 标记 | 含义（`tests/lib/markers.js`） | 产生处 |",
    "| --- | --- | --- |",
    ...rows,
    "<!-- END:success-markers -->",
  ].join("\n");
}

/** 单元表：种类 / 单元 / 可依赖，全部取自 units.yaml；种类与单元数由它现算，不写死在文档里。 */
function renderUnitTable() {
  const { parseUnits, KINDS, LABEL } = require("./gates/structure/units.js");
  const { kinds, problems } = parseUnits(ROOT);
  if (problems.length) throw new Error(problems.join("；"));
  const rows = KINDS.map((kind) => {
    const members = [...kinds].filter(([, k]) => k === kind).map(([n]) => n).sort();
    const canUse = KINDS.slice(0, KINDS.indexOf(kind) + 1).map((k) => "`" + k + "`").join("、");
    return "| " + kind + "（" + LABEL[kind] + "） | " + members.map((n) => "`" + n + "`").join("、") + " | " + canUse + " |";
  });
  return [
    "<!-- BEGIN:unit-table -->",
    "| 种类 | 单元 | 依赖闭包可及 |",
    "| --- | --- | --- |",
    ...rows,
    "",
    "> " + KINDS.length + " 种种类、" + kinds.size + " 个单元：本表由 `units.yaml` 生成（`node tests/docs-sync.mjs --write`），不手写；`kernel` 是 crate 不是单元（方向由 Cargo 强制），适配器（`presentation/`、`entry/`）不入表。",
    "<!-- END:unit-table -->",
  ].join("\n");
}

/** 突变范围表：单元 / 文件 / 调度，全部取自各单元 spec 的 mutation 块；单元数与文件数现算。 */
function renderMutationScope() {
  const { loadSpecs } = require("./lib/spec.js");
  const { specs, problems } = loadSpecs(ROOT);
  if (problems.length) throw new Error(problems.join("；"));
  const declared = specs.filter((s) => s.mutation);
  const rows = [];
  for (const s of declared) {
    for (const f of s.mutation.files) rows.push("| `" + s.unit + "` | `" + f + "` | " + s.mutation.schedule + " |");
  }
  const weekly = declared.filter((s) => s.mutation.schedule === "weekly");
  const weeklyFiles = weekly.reduce((n, s) => n + s.mutation.files.length, 0);
  return [
    "<!-- BEGIN:mutation-scope -->",
    "| 单元 | 文件 | 调度 |",
    "| --- | --- | --- |",
    ...rows,
    "",
    "> " + weekly.length + " 个单元、周检 " + weeklyFiles + " 个文件；本表由 `tests/specs/*.yaml` 的 `mutation` 块生成（`node tests/docs-sync.mjs --write`），不手写。",
    "<!-- END:mutation-scope -->",
  ].join("\n");
}

/** 依赖边：单元之间的边只有一处来源（units.js 的 edgesOf），种类级聚合与单元级边表都由它推。 */
const BT = String.fromCharCode(96);
function dependencyFacts() {
  const { parseUnits, dirsOf, edgesOf, levelOf } = require("./gates/structure/units.js");
  const { kinds, problems } = parseUnits(ROOT);
  if (problems.length) throw new Error(problems.join("；"));
  const same = [];
  const crossPairs = [];
  for (const [key, hit] of edgesOf(ROOT, dirsOf(ROOT))) {
    const parts = key.split(">");
    const from = parts[0];
    const to = parts[1];
    const a = kinds.get(from);
    const b = kinds.get(to);
    if (a === undefined || b === undefined) continue;
    if (a === b) same.push({ kind: a, from: from, to: to, refs: hit.refs });
    else crossPairs.push({ from: from, to: to, refs: hit.refs, fromKind: a, toKind: b });
  }
  const byKind = new Map();
  for (const e of crossPairs) {
    const k = e.fromKind + ">" + e.toKind;
    const got = byKind.get(k) || { from: e.fromKind, to: e.toKind, refs: 0, pairs: 0 };
    got.refs += e.refs;
    got.pairs++;
    byKind.set(k, got);
  }
  return { kinds: kinds, levelOf: levelOf, same: same, crossPairs: crossPairs, byKind: [...byKind.values()] };
}

const KIND_LABEL = { pure: "纯", mechanism: "状态与机制", usecase: "用例" };
const kindName = (k) => (k || "?") + " · " + (KIND_LABEL[k] || "?");
const byCount = (a, b) => b.refs - a.refs || (a.from < b.from ? -1 : a.from > b.from ? 1 : 0);
const unitCell = (name) => BT + name + BT;

/** 种类级：跨种类边只有向内一条路，聚合后的单元对数与引用处数由代码现算。 */
function renderDependencyKinds() {
  const { kinds, levelOf, byKind } = dependencyFacts();
  const order = ["pure", "mechanism", "usecase"];
  const countOf = (k) => [...kinds.values()].filter((v) => v === k).length;
  const links = byKind.slice().sort((a, b) => levelOf(a.from) - levelOf(b.from) || levelOf(a.to) - levelOf(b.to));
  const fence = BT + BT + BT;
  const rows = links.map((l) => "| " + kindName(l.from) + " | " + kindName(l.to) + " | " + l.pairs + " | " + l.refs + " |");
  const refs = links.reduce((n, l) => n + l.refs, 0);
  const pairs = links.reduce((n, l) => n + l.pairs, 0);
  const id = (k) => "K_" + k;
  return [
    "<!-- BEGIN:dependency-kinds -->",
    fence + "mermaid",
    "flowchart RL",
    ...order.slice().reverse().map((k) => "  " + id(k) + '["' + kindName(k) + "<br/>" + countOf(k) + ' 个单元"]'),
    ...links.map((l) => "  " + id(l.from) + ' -->|"' + l.refs + " 处 / " + l.pairs + ' 对"| ' + id(l.to)),
    fence,
    "",
    "| 从 | 到 | 单元对 | 引用处 |",
    "| --- | --- | --- | --- |",
    ...rows,
    "",
    "> " + links.length + " 种跨种类边、" + pairs + " 对单元、" + refs + " 处引用；本段由 " + unitCell("tests/gates/structure/units.js") + " 现算（" + unitCell("node tests/docs-sync.mjs --write") + "），不手写。",
    "<!-- END:dependency-kinds -->",
  ].join("\n");
}

/** 同种类：同类之间只受无环约束，不再有手写的先后序。 */
function renderDependencySame() {
  const { same, levelOf } = dependencyFacts();
  const rows = same.slice().sort((a, b) => levelOf(a.kind) - levelOf(b.kind) || byCount(a, b))
    .map((e) => "| " + kindName(e.kind) + " | " + unitCell(e.from) + " | " + unitCell(e.to) + " | " + e.refs + " |");
  return [
    "<!-- BEGIN:dependency-same -->",
    "| 种类 | 从 | 到 | 引用处 |",
    "| --- | --- | --- | --- |",
    ...rows,
    "",
    "> " + rows.length + " 对同种类边；同种类之间没有先后，只受「不成环」约束（判据 " + unitCell("structure/dependency") + " 的强连通分量）。",
    "<!-- END:dependency-same -->",
  ].join("\n");
}

/** 跨种类：每一种「从哪个种类到哪个种类」都在这里，条数即闭包判据的证据面。 */
function renderDependencyCross() {
  const { crossPairs, levelOf } = dependencyFacts();
  const rows = crossPairs.slice().sort((a, b) => levelOf(b.fromKind) - levelOf(a.fromKind) || byCount(a, b))
    .map((e) => "| " + unitCell(e.from) + " | " + unitCell(e.to) + " | " + kindName(e.fromKind) + " → " + kindName(e.toKind) + " | " + e.refs + " |");
  return [
    "<!-- BEGIN:dependency-cross -->",
    "| 从 | 到 | 方向 | 引用处 |",
    "| --- | --- | --- | --- |",
    ...rows,
    "",
    "> " + rows.length + " 对跨种类边；方向一律向内（用例 → 机制 → 纯），成环与反向由 " + unitCell("tests/gates/structure/units.js") + " 与 " + unitCell("structure/dependency") + " 判红，本表只记现状。",
    "<!-- END:dependency-cross -->",
  ].join("\n");
}
const TARGETS = [
  { file: "README.md", marker: "platform-status", source: "platform-status", lang: "zh" },
  { file: "README_EN.md", marker: "platform-status-en", source: "platform-status", lang: "en" },
  { file: "docs/product.md", marker: "platform-status", source: "platform-status", lang: "zh" },
  { file: "docs/vm/README.md", marker: "platform-status", source: "platform-status", lang: "zh" },
  { file: "rules/testing/levels.md", marker: "gate-steps", source: "gate-steps" },
  { file: "rules/testing/execution-ci.md", marker: "success-markers", source: "success-markers" },
  { file: "rules/testing/execution-ci.md", marker: "mutation-scope", source: "mutation-scope" },
  { file: "rules/architecture/direction.md", marker: "unit-table", source: "unit-table" },
  { file: "docs/architecture/dependency-map.md", marker: "dependency-kinds", source: "dependency-kinds" },
  { file: "docs/architecture/dependency-map.md", marker: "dependency-same", source: "dependency-same" },
  { file: "docs/architecture/dependency-map.md", marker: "dependency-cross", source: "dependency-cross" },
];

function render(target, payload) {
  if (target.source === "platform-status") {
    const text = target.lang === "en" ? payload.en : payload.zh;
    return "<!-- BEGIN:" + target.marker + " -->\n> " + text + "\n<!-- END:" + target.marker + " -->";
  }
  if (target.source === "unit-table") return payload;
  if (target.source === "gate-steps") return payload;
  if (target.source === "success-markers") return payload;
  if (target.source === "mutation-scope") return payload;
  if (target.source === "dependency-kinds") return payload;
  if (target.source === "dependency-same") return payload;
  if (target.source === "dependency-cross") return payload;
  throw new Error("未知来源：" + target.source);
}

function main() {
  const write = process.argv.includes("--write");
  const payload = {
    "platform-status": platformStatus(),
    "gate-steps": renderGateSteps(),
    "success-markers": renderSuccessMarkers(),
    "mutation-scope": renderMutationScope(),
    "unit-table": renderUnitTable(),
    "dependency-kinds": renderDependencyKinds(),
    "dependency-same": renderDependencySame(),
    "dependency-cross": renderDependencyCross(),
  };
  const problems = [];
  let changed = 0;
  for (const t of TARGETS) {
    const abs = path.join(ROOT, t.file);
    if (!fs.existsSync(abs)) { problems.push("缺文件：" + t.file); continue; }
    const text = fs.readFileSync(abs, "utf8");
    const re = new RegExp("<!-- BEGIN:" + t.marker + " -->[\\s\\S]*?<!-- END:" + t.marker + " -->");
    const want = render(t, payload[t.source]);
    if (!re.test(text)) { problems.push(t.file + "：缺生成段标记 " + t.marker); continue; }
    const cur = text.match(re)[0];
    if (cur !== want) {
      changed++;
      if (write) fs.writeFileSync(abs, text.replace(re, want), "utf8");
      else problems.push(t.file + "：生成段与来源不一致（跑 node tests/docs-sync.mjs --write）");
    }
  }
  const st = payload["platform-status"];
  console.log("[docs-sync] platform-status：VERIFIED_HOSTS=[" + st.verified.join(",") + "]，未验=" + (st.unverified.join(",") || "无"));
  console.log("[docs-sync] gate-steps：" + t0Steps().length + " 项；success-markers：" + require("./lib/markers.js").MARKERS.length + " 条");
  console.log("[docs-sync] 目标 " + TARGETS.length + " 份，需更新 " + changed + " 份" + (write ? "（已写入）" : ""));
  for (const p of problems) console.log("  - " + p);
  if (problems.length) process.exit(1);
}
main();