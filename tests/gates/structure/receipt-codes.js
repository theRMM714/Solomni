/**
 * 结构审查·回执码生产者：码表里的每个码必须有生产调用方。
 * 判据：两份码表里声明的每个码常量，在生产源码（src/ 与 crates/，剔除测试专用文件、#[cfg(test)] 模块与注释 / 字面量）里
 *   至少被引用一次。只在测试里出现或完全没人用 = 死码：删码、删 locale 文案与只测试它的断言；将来真有生产者再加回来。
 * 不管：码表与 locale 的覆盖（在 i18n 的 catalog_covers_every_code）；码值是否有序不重复（在 receipt 的单测）。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");
const { mask } = require("../../lib/rust-mask.js");
const { stripTestModules } = require("./dependency.js");

const DEFS = ["src/units/pure/receipt/domain.rs", "crates/kernel/src/kernel/contracts/note.rs"];
const TEST_FILE = /(^|\/)(tests(\/|\.rs$)|test\.rs$)|_tests\.rs$/;

/** 生产源码：只收 src/ 与 crates/；测试专用文件由 TEST_FILE 判定，内联测试由 stripTestModules 剔除。 */
function walkRs(root, dir, out = []) {
  const abs = path.join(root, dir);
  if (!fs.existsSync(abs)) return out;
  for (const e of fs.readdirSync(abs, { withFileTypes: true })) {
    if (e.isDirectory()) {
      if (e.name === "node_modules" || e.name === "target" || e.name === ".git") continue;
      walkRs(root, path.join(dir, e.name), out);
    } else if (e.name.endsWith(".rs")) out.push(rel(root, path.join(abs, e.name)));
  }
  return out;
}

function definitions(root) {
  const out = [];
  for (const def of DEFS) {
    const text = fs.readFileSync(path.join(root, def), "utf8");
    for (const m of text.matchAll(/pub const ([A-Z][A-Z0-9_]+): &str = "([^"]+)";/g)) {
      out.push({ name: m[1], code: m[2], def });
    }
  }
  return out;
}

function productionSources(root) {
  const files = [...walkRs(root, "src"), ...walkRs(root, "crates")].filter((f) => !TEST_FILE.test(f));
  return files.map((f) => ({ rel: f, text: mask(stripTestModules(fs.readFileSync(path.join(root, f), "utf8"))) }));
}

/** 纯分类：定义文件自己不算引用；名字按词边界匹配，注释与字面量已被掩码。 */
function deadCodes(defs, sources) {
  return defs.filter((d) => {
    const re = new RegExp("\\b" + d.name + "\\b");
    return !sources.some((s) => s.rel !== d.def && re.test(s.text));
  });
}

function receiptCodes(root) {
  const defs = definitions(root);
  const sources = productionSources(root);
  const dead = deadCodes(defs, sources);
  const problems = dead.map(
    (d) => "回执码 " + d.name + " (" + d.code + ") 在 " + d.def + " 登记，但生产代码里没有生产者——删掉码与对应 locale 文案，或把生产调用方补上",
  );
  return {
    problems,
    notes: ["回执码：扫了 " + defs.length + " 个码、" + sources.length + " 个生产源文件；无生产者的码 " + dead.length + " 个"],
  };
}

/** 门禁自测：定义文件自己不算生产引用；测试专用路径识别覆盖目录 / 文件 / 后缀三种形态。 */
function selfTest() {
  const problems = [];
  const defs = [
    { name: "LIVE_CODE", code: "demo.live", def: "src/defs.rs" },
    { name: "DEAD_CODE", code: "demo.dead", def: "src/defs.rs" },
  ];
  const sources = [
    { rel: "src/defs.rs", text: "pub const LIVE_CODE: &str = \"demo.live\"; pub const DEAD_CODE: &str = \"demo.dead\";" },
    { rel: "src/use.rs", text: "let c = LIVE_CODE;" },
  ];
  const got = deadCodes(defs, sources).map((d) => d.name).join(",");
  if (got !== "DEAD_CODE") problems.push("回执码生产者自测不符（定义文件自引用不算生产者）：实得 " + JSON.stringify(got));
  for (const [file, want] of [
    ["src/a.rs", false],
    ["src/tests.rs", true],
    ["src/tests/a.rs", true],
    ["crates/x/src/tests.rs", true],
    ["crates/x/src/tests/a.rs", true],
    ["crates/x/src/a_tests.rs", true],
  ]) {
    if (TEST_FILE.test(file) !== want) problems.push("回执码生产者自测不符（测试文件判定 " + file + "）：期望 " + want);
  }
  return problems;
}

module.exports = { receiptCodes, selfTest };
