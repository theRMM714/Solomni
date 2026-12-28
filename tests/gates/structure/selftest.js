/**
 * 结构审查·门禁自测：决定红绿的解析器与快照比较必须能自证（会静默全绿的门禁比缺工具更危险）。
 * 解析器自测跟着函数走（tests/lib/parsers.js）；项目外写自测含"监视根派生"一条；
 * 根用法自测守两个坑：拿传入的 root 拼 require 目标、按 root 的字符长度切路径（根可能是相对路径）。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { gateParserSelfTest } = require("../../lib/parsers.js");
const { outsideSelfTest, watchRootsSelfTest } = require("../../lib/outside.js");
const { rel } = require("../../lib/fsutil.js");

function parsers(root) {
  return gateParserSelfTest(root);
}

function outside(root) {
  return outsideSelfTest().concat(watchRootsSelfTest());
}

const SKIP_DIRS = new Set(["node_modules", ".git", "target", ".tmp", ".home"]);

/** 被扫的 JS 源：tests/ 全树 + 仓库根的入口脚本（require 的用法只在这些地方出现）。 */
function jsSources(root) {
  const out = [];
  const walk = (dir) => {
    if (!fs.existsSync(dir)) return;
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) {
        if (SKIP_DIRS.has(e.name)) continue;
        walk(p);
      } else if (e.name.endsWith(".js")) out.push(p);
    }
  };
  walk(path.join(root, "tests"));
  for (const e of fs.readdirSync(root, { withFileTypes: true })) {
    if (e.isFile() && e.name.endsWith(".js")) out.push(path.join(root, e.name));
  }
  return out;
}

/**
 * 根用法自测：调用方传入的根可能是相对路径（`.`），两处会因此出错——
 *   ① 用 `join(root, …)` 拼 require 目标：结果不以 ./ 开头，node 按裸模块标识符解析并报 MODULE_NOT_FOUND；
 *      只有 resolve 出来的绝对路径对任意根都成立。
 *   ② 按根的字符长度切路径求相对路径：切出来的东西既不是真路径，也会被拿去读盘报 ENOENT——
 *      求相对路径统一用 tests/lib/fsutil.js 的 rel()。
 */
const ROOT_REQUIRE = /require\(\s*(?:path\.)?join\(\s*(?:ctx\.)?\w*root\w*\b/i;
// 只认名字里带 root 的根变量（root / ctx.root / ROOT / rootDir…）；换了别的名字（如形参写成 r）这条抓不到——
// 它是文本闸，兜不住任意别名；真正的防线是「求相对路径只有 fsutil.rel 一处」。
const ROOT_SLICE = /(?:\.slice|\.substring)\(\s*(?:ctx\.)?\w*root\w*\.length\b/i;

function rootPaths(root) {
  const problems = [];
  for (const file of jsSources(root)) {
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    for (let i = 0; i < lines.length; i++) {
      const t = lines[i].trim();
      if (t.startsWith("//") || t.startsWith("*")) continue; // 说明文字的命中不算违规
      const where = rel(root, file) + ":" + (i + 1);
      if (ROOT_REQUIRE.test(lines[i])) problems.push(where + " require 的目标由传入的 root 拼出：改用 resolve，传相对根时 join 的结果会被当成裸模块标识符");
      else if (ROOT_SLICE.test(lines[i])) problems.push(where + " 按传入的 root 的字符长度切路径：改用 tests/lib/fsutil.js 的 rel()，根是相对路径时切出来的是假路径");
    }
  }
  return problems;
}

/** 缺口账路径判据（ledgers.gapPaths）的自测：它是一条**否定式**检查——判据一漏，残留就静默通过，
 *  比缺门禁更危险，所以每个边界各钉一次：现状字段判 / 计划字段不判 / 内联与块标量都判 /
 *  字段顺序无关 / 判据目录随仓库派生 / 排除项真的被排除。
 * 约束：「不判」的用例带防真空检查——先确认夹具里那个目录存在、那个文件不存在，
 *  否则排除项没生效也会因为路径本来就对不上而"通过"。 */
function gapPaths() {
  const problems = [];
  const ledgers = require("./ledgers.js");
  const base = fs.mkdtempSync(path.join(require("os").tmpdir(), "solomni-gap-selftest-"));
  const TAIL = "  accept: 全绿\n  blocked_by: 无\n";
  // [用例名, why/how/accept 正文, 期望命中的路径, 防真空断言]
  const cases = [
    ["block-why", "  why: |\n    判据在 `src/gone.rs` 里。\n" + TAIL, ["src/gone.rs"]],
    ["inline-why", "  why: 判据在 `src/gone.rs`。\n" + TAIL, ["src/gone.rs"]],
    ["inline-two-lines", "  why: 首行 `src/gone-a.rs`，\n    次行 `src/gone-b.rs`。\n" + TAIL, ["src/gone-a.rs", "src/gone-b.rs"]],
    ["folded-why", "  why: >-\n    载体在 `src/gone-fold.rs`。\n" + TAIL, ["src/gone-fold.rs"]],
    ["how-blocks-new-file", "  why: 判据在 `src/there.rs`。\n  how: |\n    1) 新建 `src/newprobe.rs`。\n" + TAIL, []],
    ["how-inline-new-file", "  why: 判据在 `src/there.rs`。\n  how: 新建 `src/newprobe.rs`\n" + TAIL, []],
    ["accept-not-judged", "  why: 判据在 `src/there.rs`。\n  accept: 见 `tests/nope.rs`\n  blocked_by: 无\n", []],
    ["derived-dir-judged", "  why: 载体在 `tooling/gone.rs`。\n" + TAIL, ["tooling/gone.rs"]],
    ["runtime-root-skipped", "  why: 兜底用 `data/.vm/virtiofsd/virtiofsd`。\n" + TAIL, [], (d) => fs.existsSync(path.join(d, "data")) && !fs.existsSync(path.join(d, "data", ".vm"))],
    ["product-anchor-skipped", "  why: 登记处落在 `.home/providers.yaml`。\n" + TAIL, [], (d) => fs.existsSync(path.join(d, ".home")) && !fs.existsSync(path.join(d, ".home", "providers.yaml"))],
    ["bare-name-skipped", "  why: 清单写成 module.yaml 的形态。\n" + TAIL, []],
    ["placeholder-skipped", "  why: 记在 tests/<平台>/gaps.yaml 与 tests/*/x.rs。\n" + TAIL, []],
    ["why-is-last-key", "  why: |\n    判据在 `src/last-gone.rs`。\n", ["src/last-gone.rs"]],
  ];
  try {
    for (const [name, fields, expect, guard] of cases) {
      const dir = path.join(base, name);
      for (const d of ["src", "tests", "tooling", "data", ".home"]) {
        fs.mkdirSync(path.join(dir, d), { recursive: true });
        fs.writeFileSync(path.join(dir, d, "there.rs"), "");
      }
      fs.writeFileSync(path.join(dir, "tests", "gaps.yaml"), "- id: demo." + name + "\n  scope: linux\n  level: T1\n" + fields);
      const got = ledgers.gapPaths(dir);
      const matched = got.length === expect.length && expect.every((p) => got.filter((g) => g.includes("：" + p)).length === 1);
      if (!matched) problems.push("gap-paths 自测不符（" + name + "）：期望 " + JSON.stringify(expect) + "，实得 " + JSON.stringify(got));
      if (guard && !guard(dir)) problems.push("gap-paths 自测的夹具真空（" + name + "）：排除项没生效也会假通过");
    }
    // 条目头之前的文件注释写的是账本口径，不是某条缺口的现状
    const head = path.join(base, "head");
    fs.mkdirSync(path.join(head, "src"), { recursive: true });
    fs.mkdirSync(path.join(head, "tests"), { recursive: true });
    fs.writeFileSync(path.join(head, "src", "there.rs"), "");
    fs.writeFileSync(
      path.join(head, "tests", "gaps.yaml"),
      "# 平台层的缺口记在 tests/gone-head.rs 与 src/gone-head.rs。\n- id: demo.head\n  scope: linux\n  level: T1\n  why: 判据在 `src/there.rs`。\n  accept: 全绿\n  blocked_by: 无\n",
    );
    const headGot = ledgers.gapPaths(head);
    if (headGot.length) problems.push("gap-paths 自测不符（head-note）：条目头之前的注释不该判，实得 " + JSON.stringify(headGot));
  } catch (e) {
    problems.push("gap-paths 自测跑不起来（不等于通过）：" + e.message);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
  return problems;
}

/** 单元方向判据（闭包 B/C）的自测：它是一条**否定式**检查——闭包一漏就越界静默通过，
 *  所以每条规则各钉一次：B 直接命中 / B 传递命中 / C 直接命中 / C 传递命中 /
 *  合法图零命中 / 同种类成环不判（成环归 dependency.js，这里只保证不死循环）。 */
function unitDirection() {
  const problems = [];
  const { directionProblems } = require("./units.js");
  const edges = (pairs) => {
    const out = new Map();
    for (const [from, to] of pairs) out.set(from + ">" + to, { file: "（自测夹具）", refs: 1, forward: false });
    return out;
  };
  const kinds = (obj) => new Map(Object.entries(obj));
  const cases = [
    ["B 直接命中", { a: "pure", b: "mechanism" }, [["a", "b"]], true],
    ["B 传递命中", { a: "pure", b: "pure", c: "mechanism" }, [["a", "b"], ["b", "c"]], true],
    ["C 直接命中", { a: "mechanism", b: "usecase" }, [["a", "b"]], true],
    ["C 传递命中", { a: "mechanism", b: "mechanism", c: "usecase" }, [["a", "b"], ["b", "c"]], true],
    ["合法图零命中", { a: "usecase", b: "mechanism", c: "pure" }, [["a", "b"], ["a", "c"], ["b", "c"]], false],
  ];
  for (const [name, k, pairs, want] of cases) {
    let got;
    try {
      got = directionProblems(kinds(k), edges(pairs));
    } catch (e) {
      problems.push("单元方向自测跑不起来（" + name + "）：" + e.message);
      continue;
    }
    if ((got.length > 0) !== want) problems.push("单元方向自测不符（" + name + "）：期望" + (want ? "判红" : "判绿") + "，实得 " + JSON.stringify(got));
  }
  // 成环不在这里报（那是 structure/dependency 的强连通分量），但也不许把门禁卡死。
  let cyclic;
  try {
    cyclic = directionProblems(kinds({ a: "mechanism", b: "mechanism" }), edges([["a", "b"], ["b", "a"]]));
  } catch (e) {
    problems.push("单元方向自测跑不起来（同种类成环）：" + e.message);
    cyclic = null;
  }
  if (cyclic && cyclic.length) problems.push("单元方向自测不符（同种类成环）：成环不归这里判，实得 " + JSON.stringify(cyclic));
  return problems;
}

/** 运行器参数 / 规格目标判据自测：拼错开关必须显式拒绝；0 测试的父模块与同名目录不能被当成可派发目标。 */
function runnerSelfTest(root) {
  const problems = [];
  const cli = require("../../lib/cli.js");
  const spec = require("../../lib/spec.js");
  const plan = require("../../lib/plan.js");
  const bad = cli.parse(["--skip-e2ee"]);
  if (!bad.invalid) problems.push("runner 自测：未知参数 --skip-e2ee 没有判 invalid（拼错开关会静默整跑）");
  const good = cli.parse(["--changed", "--run", "--unit=proxy", "--tier=T1", "--only=selftest", "--serial"]);
  if (good.invalid || !good.changed || !good.run || good.unit[0] !== "proxy" || good.tier[0] !== "T1" || good.only[0] !== "selftest" || !good.serial) {
    problems.push("runner 自测：合法开关组合解析失败：" + JSON.stringify(good));
  }
  if (cli.usage().includes("17 个业务单元")) problems.push("runner 自测：--help 仍写死过期的 17 个业务单元");
  if (typeof plan.isEmpty !== "undefined") problems.push("runner 自测：plan.isEmpty 应已删除（无调用方）");
  const dir = path.join(root, ".tmp", "selftest-runner-" + process.pid);
  try {
    fs.mkdirSync(path.join(dir, "tests", "fakeonly"), { recursive: true });
    if (spec.platformTargetExists(dir, "fakeonly")) problems.push("runner 自测：只有同名目录（无 main.rs）被当成平台目标");
    fs.writeFileSync(path.join(dir, "tests", "fakeonly", "main.rs"), "#[test] fn t() {}\n");
    if (!spec.platformTargetExists(dir, "fakeonly")) problems.push("runner 自测：有 main.rs 的平台目标没被认出来");
    fs.mkdirSync(path.join(dir, "src", "tests", "demo"), { recursive: true });
    fs.writeFileSync(path.join(dir, "src", "tests", "demo.rs"), "mod child;\n");
    fs.writeFileSync(path.join(dir, "src", "tests", "demo", "child.rs"), "#[test] fn child() {}\n");
    if (spec.cargoTargetHasTests(dir, "tests::demo")) problems.push("runner 自测：只有子模块的父模块被当成有测试");
    if (!spec.cargoTargetHasTests(dir, "tests::demo::child")) problems.push("runner 自测：含测试的子模块没被认出来");
    const zero = plan.verify(dir, [{ id: "cargo/tests::demo", tier: "T1" }]);
    if (!zero.some((p) => p.includes("没有 #[test]"))) problems.push("runner 自测：声明的 0 测试父模块没有判红");
    const ok = plan.verify(dir, [{ id: "cargo/tests::demo::child", tier: "T1" }]);
    if (ok.length) problems.push("runner 自测：合法子模块声明被拒：" + ok.join("；"));
  } catch (e) {
    problems.push("runner 自测跑不起来（不等于通过）：" + e.message);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
  return problems;
}

/** spec 声明门禁（共享、unit、精确模块覆盖）的正反自测。 */
function specsSelfTest() {
  const problems = [];
  const { unitProblems, duplicateProblems, coverageProblems } = require("./specs.js");
  const entry = (id, unit, shared) => ({ id, unit, spec: "tests/specs/" + unit + ".yaml", shared: !!shared });
  const unshared = [entry("cargo/tests::a", "alpha"), entry("cargo/tests::a", "beta"), entry("cargo/tests::x", "alpha"), entry("cargo/tests::x", "beta")];
  const dup = duplicateProblems(unshared);
  if (!dup.some((p) => p.includes("cargo/tests::a")) || !dup.some((p) => p.includes("cargo/tests::x"))) problems.push("spec 自测：跨单元未标 shared 的重复没有被判红");
  const shared = unshared.map((e) => (e.id === "cargo/tests::x" ? Object.assign({}, e, { shared: true }) : e));
  const dup2 = duplicateProblems(shared);
  if (dup2.some((p) => p.includes("cargo/tests::x"))) problems.push("spec 自测：每条都标 shared 的跨单元共享仍被判红");
  if (!dup2.some((p) => p.includes("cargo/tests::a"))) problems.push("spec 自测：未标 shared 的重复被 shared 掩盖");
  if (!duplicateProblems([entry("cargo/tests::y", "alpha"), entry("cargo/tests::y", "alpha")]).length) problems.push("spec 自测：同单元重复没有被判红");
  if (unitProblems(unshared, new Set(["alpha", "beta"])).length) problems.push("spec 自测：合法 unit 被拒");
  if (!unitProblems([entry("cargo/tests::z", "ghost")], new Set(["alpha"])).length) problems.push("spec 自测：不在 units.yaml 的 unit 没有判红");
  const cov = coverageProblems(["tests::demo", "tests::demo::child"], [entry("cargo/tests::demo", "alpha")]);
  if (!cov.some((p) => p.includes("tests::demo::child"))) problems.push("spec 自测：父模块前缀吞掉了未声明的子模块");
  if (cov.some((p) => p.includes("tests::demo.rs") || (p.includes("tests::demo ") && !p.includes("tests::demo::child")))) problems.push("spec 自测：已精确声明的模块被误报");
  return problems;
}

module.exports = { parsers, outside, rootPaths, gapPaths, unitDirection, runnerSelfTest, specsSelfTest };
