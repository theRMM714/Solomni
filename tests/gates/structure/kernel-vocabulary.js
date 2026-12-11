/**
 * 结构审查·内核词汇：kernel 是通用地基库，代码里不得出现产品名词。
 * 判据：生产代码（剔除测试模块）掩掉注释与字符串后，不得出现 agent / session / tool /
 *   module / workspace / model / prompt / turn / sandbox / vm 这些独立单词。
 * 理由：内核的可复用性取决于它不认识产品概念；机制词（fence / ledger / confine / service）允许。
 * 例外：第三方 HTTP 客户端的类型名 `ureq::Agent` / `reqwest::Agent` 不算产品词汇，先剔除再判。
 * 零豁免：命中即失败，没有基线文件可销账。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");
const { mask } = require("../../lib/rust-mask.js");

/** 产品名词（大小写不敏感、按整词匹配）。 */
const WORDS = [
  "agent",
  "session",
  "tool",
  "module",
  "workspace",
  "model",
  "prompt",
  "turn",
  "sandbox",
  "vm",
];

/** 测试文件不判：夹具与探针可以造产品形态的数据。 */
function isTestFile(r) {
  const segs = r.split("/");
  if (segs.includes("tests")) return true;
  const base = segs[segs.length - 1];
  return base === "tests.rs" || base.endsWith("_tests.rs") || base.endsWith("_test.rs");
}

function kernelVocabulary(root) {
  const problems = [];
  const base = path.join(root, "crates", "kernel", "src", "kernel");
  if (!fs.existsSync(base)) return ["找不到内核源码目录：crates/kernel/src/kernel"];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) {
        walk(p);
        continue;
      }
      if (!e.name.endsWith(".rs")) continue;
      const r = rel(root, p);
      if (isTestFile(r)) continue;
      // 掩掉注释与字符串：判的是标识符与代码里的词，不是文案。
      let code = mask(fs.readFileSync(p, "utf8"));
      // 第三方 HTTP 客户端的类型名与 UA 常量不是产品词汇。
      code = code.replace(/\b(?:ureq|reqwest|tiny_http|user_agent)::Agent\b/gi, "HttpClient");
      code = code.replace(/\bUserAgent\b/g, "HttpClient");
      code.split("\n").forEach((line, i) => {
        for (const word of WORDS) {
          const re = new RegExp("\\b" + word + "\\b", "i");
          if (!re.test(line)) continue;
          problems.push(
            r + ":" + (i + 1) + " 内核代码出现产品名词「" + word + "」：" + line.trim().slice(0, 120),
          );
        }
      });
    }
  };
  walk(base);
  return problems;
}

module.exports = { kernelVocabulary };
