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

module.exports = { parsers, outside, rootPaths };
