/**
 * 结构审查·用例不碰实现：src/tests 的用例只经**入站面**（`::api`）、**出站端口**（`::ports`）装配被测对象；
 * 不得直接引用单元内部的任何其它分区（`::service` / `::domain` / `::detail` / `::engine` / `::prompt_log` / `::work_cli` 等）。
 * 目的：实现会频繁搬家，用例只钉**行为与旅程**；装配细节收敛到替身与组合根两处，搬家不再改用例。
 * 豁免：替身与装配脚手架（doubles / builders / prelude / fakes / detail 契约本身）——它们就是"怎么装"的那一层。
 * 真实适配器边界用例统一放 `src/tests/detail/`：那里与替身层同等级，不受本门禁约束。
 * 判据来源：rules/testing.md「测试只钉行为」与 docs/architecture.md R10。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");
const { mask } = require("../../lib/rust-mask.js");

// 替身与装配层：按单元装配被测对象本就是它们的职责；用例文件不在豁免内。
const SCAFFOLD = [
  "src/tests/doubles.rs",
  "src/tests/doubles/",
  "src/tests/builders/",
  "src/tests/fakes.rs",
  "src/tests/prelude.rs",
  "src/tests/detail.rs",
  "src/tests/detail/",
  "src/tests/helpers/",
];

// 任意 crate::units::… 路径只要在单元之后的片段里不含 api / ports，就是穿过入站面直接取实现。
const UNIT_PATH = /crate::units::[A-Za-z0-9_:]+/g;

function internalPath(pathText) {
  const parts = pathText.split("::").slice(3); // 去掉 crate / units / pure|resource|business
  return !(parts.includes("api") || parts.includes("ports"));
}

function testsApiOnly(root) {
  const problems = [];
  const base = path.join(root, "src", "tests");
  if (!fs.existsSync(base)) {
    problems.push("src/tests 不存在：无法核对用例是否只经入站面/端口取实现");
    return problems;
  }
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) {
        walk(p);
        continue;
      }
      if (!e.name.endsWith(".rs")) continue;
      const r = rel(root, p);
      if (SCAFFOLD.some((s) => (s.endsWith("/") ? r.startsWith(s) : r === s))) continue;
      const src = mask(fs.readFileSync(p, "utf8"));
      const lines = src.split(/\r?\n/);
      for (let i = 0; i < lines.length; i++) {
        for (const m of lines[i].matchAll(UNIT_PATH)) {
          if (!internalPath(m[0])) continue;
          problems.push(
            `${r}:${i + 1} 用例不得直接引用单元的单元内实现（${m[0]}）——改走 ::api / ::ports，装配细节放替身层/组合根：${lines[i].trim()}`
          );
        }
      }
    }
  };
  walk(base);
  return problems;
}

module.exports = { testsApiOnly };
