/**
 * 术语门禁：`docs/conventions.md` 是唯一口径，源码、提示词册、声明表、模块与文档跟着它写。
 * 判据：`BANNED` 里的词在扫描面内**一次都不许出现**；零豁免、没有基线文件可销账。
 *   收进来的条件：这个词没有任何一层是它的家——它把一个运行期概念和一个声明层概念揉在一起，
 *   读到的人分不清指哪个。只该改一条术语、其它场合仍然正确的词不进这张表。
 * 除外两处：口径表要能列出被拒的写法；本文件要能写出要判的词（它自己也在 tests/ 扫描面内）。
 * 扫描面：src / prompts / systools / modules / docs / tests 下 .rs / .md / .yaml / .yml 与根目录 *.md。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");

/** 要判的词 → 该改成什么。 */
const BANNED = [{ word: "席位", fix: "运行期的位置写「席」，声明层的槽写「参与者位」" }];

/** 口径表：它必须能写剔除词，否则没人知道该写什么。 */
const AUTHORITY = "docs/conventions.md";
/** 本文件：判据自己得写出被判的词。 */
const SELF = "tests/gates/structure/terms.js";

const TREES = ["src", "prompts", "systools", "modules", "docs", "tests"];
const SUFFIXES = [".rs", ".md", ".yaml", ".yml"];

/** 目的：收集扫描面里的文本文件（相对路径，带 / 分隔）。 */
function walk(root) {
  const out = [];
  const walkDir = (dir) => {
    if (!fs.existsSync(dir)) return;
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walkDir(p);
      else if (SUFFIXES.some((s) => e.name.endsWith(s))) out.push(rel(root, p));
    }
  };
  for (const t of TREES) walkDir(path.join(root, t));
  for (const e of fs.readdirSync(root, { withFileTypes: true })) {
    if (e.isFile() && e.name.endsWith(".md")) out.push(e.name);
  }
  return out;
}

/** 目的：扫一遍，回执命中行与扫描面大小。 */
function terms(root) {
  const problems = [];
  let scanned = 0;
  for (const f of walk(root)) {
    if (f === AUTHORITY || f === SELF) continue;
    scanned++;
    fs.readFileSync(path.join(root, f), "utf8")
      .split("\n")
      .forEach((line, i) => {
        for (const b of BANNED) {
          if (!line.includes(b.word)) continue;
          problems.push(`术语：${f}:${i + 1} 出现「${b.word}」——${b.fix}`);
        }
      });
  }
  return {
    problems,
    notes: [`术语：扫了 ${scanned} 个文本文件，判 ${BANNED.length} 个剔除词（口径见 ${AUTHORITY}）`],
  };
}

module.exports = { terms };
