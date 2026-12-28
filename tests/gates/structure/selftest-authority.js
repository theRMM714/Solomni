/**
 * 结构审查·门禁自证：权威文件/工具缺失时门禁必须报问题，不能静默全绿。
 * 每个被检查的门禁都拿一个空的临时根调用一次；返回空问题即失败。
 */
"use strict";
const fs = require("fs");
const path = require("path");

function authoritySelfTest(root) {
  const problems = [];
  const dir = path.join(root, ".tmp", "selftest-authority-" + process.pid);
  fs.mkdirSync(dir, { recursive: true });
  const cases = [
    ["docs/generated", () => require("../docs/generated.js").generated(dir)],
    ["docs/templates", () => require("../docs/templates.js").templates(dir)],
    ["docs/root-router", () => require("../docs/root-router.js").rootRouter(dir)],
    ["structure/prompt-keys", () => require("./docsTruth.js").promptKeys(dir)],
    ["structure/systools", () => require("./docsTruth.js").systools(dir)],
    ["structure/kernel-tests", () => require("./kernel-tests.js").kernelTests(dir)],
    ["structure/permission-values", () => require("./permission-values.js").permissionValues(dir)],
    ["structure/import-names", () => require("./import-names.js").importNames(dir)],
    ["structure/tests-api", () => require("./tests-api.js").testsApiOnly(dir)],
  ];
  try {
    for (const [id, call] of cases) {
      let got;
      try { got = call(); } catch (e) { got = [String(e && e.message ? e.message : e)]; }
      if (!Array.isArray(got) || got.length === 0) {
        problems.push("门禁自检失败：" + id + " 在权威文件/目录缺失时返回空问题（应判红）");
      }
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
  return problems;
}

module.exports = { authoritySelfTest };