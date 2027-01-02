/**
 * 结构审查·测试声明：`tests/specs/*.yaml` 是测试清单的**唯一声明处**，这里做三方对账。
 *
 * 为什么要有它：用例散在 Rust 文件与 e2e 里时，"某单元有哪些用例"只能靠文件名猜；
 * 重构搬目录会让清单静默失真（删掉的用例没人发现、声明的用例早就搬走）。
 * 对账方向（任一处不一致都判红）：
 *   1. 声明 → 实现：cargo 目标文件存在且自身有测试、旅程在 `tests/journeys/index.js` 里、平台目标 `tests/<平台>/main.rs` 存在；
 *   2. 实现 → 声明：`src/tests` 下带测试的文件、旅程清单里的每一段，都必须被某份 spec 声明；
 *   3. 驱动 → 旅程清单：驱动里 `await journey('x'` 的 id 必须就是清单里的 id（声明了不跑 = 空转）。
 */
"use strict";

const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");
const plan = require("../../lib/plan.js");
const { splitCaseId } = require("../../lib/spec.js");
const journeys = require("../../journeys/index.js");
const { versionedMappingProblems } = require("../../cross-platform/e2e/versioned.js");

const HAS_TEST = /#\[(?:tokio::)?test\]/;

/** src/tests 下带测试的文件（模块路径形态：tests::api::session）。 */
function testModules(root) {
  const base = path.join(root, "src", "tests");
  const out = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) {
        walk(p);
        continue;
      }
      if (!e.name.endsWith(".rs")) continue;
      if (!HAS_TEST.test(fs.readFileSync(p, "utf8"))) continue;
      const relPath = rel(root, p).replace(/^src[\\/]/, "").replace(/\.rs$/, "");
      out.push(relPath.split(/[\\/]/).join("::"));
    }
  };
  if (fs.existsSync(base)) walk(base);
  return out;
}

/** 驱动里真的存在的旅程段（`await journey('id', …`）。 */
function driverJourneys(root) {
  const file = path.join(root, "tests", "cross-platform", "e2e", "driver.js");
  if (!fs.existsSync(file)) return [];
  const out = [];
  for (const m of fs.readFileSync(file, "utf8").matchAll(/await journey\('([a-z0-9-]+)'/g)) out.push(m[1]);
  return out;
}

/** unit 字段必须落在 units.yaml 或三个元/内核特例。 */
function unitProblems(entries, allowedUnits) {
  return entries
    .filter((e) => !allowedUnits.has(e.unit))
    .map((e) => "测试声明：" + e.spec + " 的 unit " + e.unit + " 不在 units.yaml（也不是 kernel/_contracts/_platforms）");
}

/** 重复 id：同单元永远错；跨单元共享只在每条都显式 shared: true 时允许。 */
function duplicateProblems(entries) {
  const problems = [];
  const byId = new Map();
  for (const e of entries) {
    if (!byId.has(e.id)) byId.set(e.id, []);
    byId.get(e.id).push(e);
  }
  for (const [id, list] of byId) {
    if (list.length < 2) continue;
    const units = new Set(list.map((e) => e.unit));
    if (units.size === 1) problems.push("测试声明：" + list[0].spec + " 里 " + id + " 重复");
    else if (!list.every((e) => e.shared)) {
      problems.push("测试声明：用例 " + id + " 被 " + [...units].join("、") + " 重复声明；跨单元共享必须在每处标 shared: true（否则归属不明）");
    }
  }
  return problems;
}

/** 带测试的文件必须被精确模块 id 声明（父模块前缀不能吞掉子模块）。 */
function coverageProblems(modules, entries) {
  const declared = new Set();
  for (const e of entries) {
    const s = splitCaseId(e.id);
    if (s && s.kind === "cargo") declared.add(s.target);
  }
  return modules
    .filter((mod) => !declared.has(mod))
    .map((mod) => "测试声明：src/" + mod.split("::").join("/") + ".rs 有用例但没有被精确声明——在对应单元的 tests/specs/<单元>.yaml 里加一条 cargo/" + mod + "（不能用父模块前缀代替）");
}

function specsGate(root) {
  const problems = [];
  const { entries, problems: parseProblems } = plan.collect(root);
  problems.push(...parseProblems);

  // 单元字段必须落在 units.yaml（或三个元/内核特例）；否则 --unit=<真实单元> 会静默选空。
  const unitsFile = path.join(root, "units.yaml");
  const allowedUnits = new Set(["kernel", "_contracts", "_platforms"]);
  if (!fs.existsSync(unitsFile)) problems.push("测试声明：缺 units.yaml，无法核对 spec 的 unit 字段");
  else {
    for (const m of fs.readFileSync(unitsFile, "utf8").matchAll(/^([a-z_][a-z0-9_]*):\s*(?:pure|mechanism|usecase)\s*$/gm)) allowedUnits.add(m[1]);
  }
  problems.push(...unitProblems(entries, allowedUnits));
  problems.push(...duplicateProblems(entries));
  problems.push(...plan.verify(root, entries));

  // 反向：带测试的文件必须被**精确模块**声明（父模块前缀不能吞掉子模块，否则子文件删/搬无人知道）。
  problems.push(...coverageProblems(testModules(root), entries));

  // 旅程双向对账：清单 ↔ 声明 ↔ 驱动。
  const declaredJourneys = new Set();
  for (const e of entries) {
    const s = splitCaseId(e.id);
    if (s && s.kind === "e2e") declaredJourneys.add(s.target);
  }
  for (const j of journeys.JOURNEYS) {
    if (!declaredJourneys.has(j.id)) problems.push("测试声明：旅程 " + j.id + " 没有出现在任何 tests/specs/*.yaml 里");
  }
  for (const id of declaredJourneys) {
    if (!journeys.BY_ID.has(id)) problems.push("测试声明：specs 里的旅程 " + id + " 不在 tests/journeys/index.js 里");
  }
  const inDriver = new Set(driverJourneys(root));
  for (const j of journeys.JOURNEYS) {
    if (!inDriver.has(j.id)) problems.push("测试声明：旅程 " + j.id + " 在驱动里没有对应的段（await journey('" + j.id + "', …)）——声明空转");
  }
  for (const id of inDriver) {
    if (!journeys.BY_ID.has(id)) problems.push("测试声明：驱动里的段 " + id + " 没登记进 tests/journeys/index.js");
  }
  problems.push(...versionedMappingProblems(root));
  return problems;
}

module.exports = { specsGate, testModules, driverJourneys, unitProblems, duplicateProblems, coverageProblems };
