/**
 * 结构审查·跨平台文本门禁：平台专属代码本地不编译（unix 的 #[cfg] 在 Windows 上不存在，反之亦然），
 * 这些错只在别的平台炸，所以只能按文本挡住：FenceSpec 字面量必带 ro、探针不许按守门进程的中文散文断言、
 * 批处理脚本只允许 ASCII、跳过只准写平台门控那一种形态（见 ignoreBan）。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");
const { normPath, batchNonAscii } = require("../../lib/parsers.js");

/** FenceSpec 字面量完整性：每个字面量都要写全字段（ro 与 rw 同层）；只认字面量，排除 struct/impl/fn。
 *  字段简写（`ro,`）算写了：门禁看的是字段在不在，不是写法。 */
function fenceLiterals(root) {
  const problems = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) { walk(p); continue; }
      if (!e.name.endsWith(".rs")) continue;
      const lines = fs.readFileSync(p, "utf8").split(/\r?\n/);
      lines.forEach((line, i) => {
        const t = line.trim();
        if (!t.endsWith("FenceSpec {")) return;
        if (t.includes("->")) return;
        if (/^(pub\s+)?(struct|enum|impl|fn)\b/.test(t)) return;
        let end = i + 1;
        while (end < lines.length && !/^\s*\};?\s*$/.test(lines[end])) end++;
        const body = lines.slice(i + 1, end).join("\n");
        if (!/^\s*ro\s*[:,]/m.test(body)) {
          problems.push(rel(root, p) + ":" + (i + 1) + " 的 FenceSpec 字面量缺 ro（平台专属代码本地不编译，CI 才会炸）");
        }
      });
    }
  };
  walk(path.join(root, "src"));
  return problems;
}

/** 批处理脚本只允许 ASCII：cmd 按代码页解释字节，非 ASCII 注释会吞掉下一行（只在中文 Windows 上炸）。 */
function batchAscii(root) {
  const problems = [];
  // 只扫仓库内容：工具链、产物、运行期记录与端到端夹具都不是仓库的一部分。
  const SKIP = new Set([
    ".git", "node_modules", "platform", "target", ".tools", ".vm",
    ".home", "session", "logs", "runtimes", "mutants.out", "mutants.out.old",
  ]);
  const walkDir = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      const r = normPath(path.relative(root, p));
      if (e.isDirectory()) {
        if (SKIP.has(e.name) || r === "tests/cross-platform/e2e/root" || r.startsWith("tests/cross-platform/e2e/root/")) continue;
        walkDir(p);
        continue;
      }
      if (!/\.(cmd|bat)$/i.test(e.name)) continue;
      const hit = batchNonAscii(fs.readFileSync(p));
      if (hit.bom) {
        problems.push(r + " 以 UTF-8 BOM 开头（cmd 会把首行读成不存在的命令）：批处理脚本只允许 ASCII，见 MODULE_SPEC 的「跨平台」");
      }
      if (hit.line) {
        problems.push(r + ":" + hit.line + " 含非 ASCII 字节（cmd 按代码页解释会吞掉下一行）：批处理脚本只允许 ASCII，见 MODULE_SPEC 的「跨平台」");
      }
    }
  };
  walkDir(root);
  return problems;
}

/** 探针不许按守门进程的中文散文断言：围栏结论只走结构化回报（fence.degraded / fence.refused / fence.failed），
 *  散文一改，按文本断言的探针会静默失去约束——而它偏偏只在别的平台的 CI 上才跑得到。 */
function fenceProse(root) {
  const problems = [];
  const banned = [
    "landlock 规则被拒绝",
    "seccomp 规则被拒绝",
    "seatbelt profile 被拒绝",
    "文件系统围栏未生效",
    "网络围栏未生效",
    "容器围栏未生效",
    "按如实降级继续执行",
    "按本次执行的围栏要求拒绝执行",
  ];
  const walkProse = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) { walkProse(p); continue; }
      if (!e.name.endsWith(".rs")) continue;
      fs.readFileSync(p, "utf8").split(/\r?\n/).forEach((line, i) => {
        if (line.trim().startsWith("//")) return;
        const hit = banned.find((s) => line.includes(s));
        if (hit) {
          problems.push(rel(root, p) + ":" + (i + 1) + " 按守门进程的中文散文断言（「" + hit + "」）：围栏结论改按结构化回报断言，散文是开发者通道，不承诺稳定");
        }
      });
    }
  };
  const tests = path.join(root, "tests");
  if (fs.existsSync(tests)) walkProse(tests);
  return problems;
}

/** 跳过只有一种合法形态：平台门控的 `#[cfg_attr(not(target_os = "…"), ignore = "理由")]`
 *  ——平台测试目标在别的宿主上照常编译（好让 `cargo clippy --all-targets` 看见它），但不跑。
 *  其余一律不许：跳过必须显式、可判（进缺口账或 env-skip），不能用测试框架的 ignore 藏起来。
 *  约束：rustfmt 会把长属性折成多行（理由一长就折），所以按拼起来的整块属性判，不按单行。 */
const PLATFORM_IGNORE = /^#\[cfg_attr\(\s*not\(\s*target_os\s*=\s*"(?:windows|macos|linux)"\s*\)\s*,\s*ignore\s*=\s*"[^"]+"\s*\)\]$/;
const IGNORE_ADVICE = "跳过只准写平台门控形态 #[cfg_attr(not(target_os = \"…\"), ignore = \"理由\")]；其它写法被禁止（跳过要如实记账，不能用框架 ignore 藏起来）";
/** 属性块拼成一行：从起行到括号配平（理由里不出现 ASCII 括号，够用）。 */
function attributeBlock(lines, from) {
  let block = lines[from].trim();
  let depth = (block.match(/\(/g) || []).length - (block.match(/\)/g) || []).length;
  let i = from;
  while (depth > 0 && i + 1 < lines.length) {
    i++;
    block += " " + lines[i].trim();
    depth += (lines[i].match(/\(/g) || []).length - (lines[i].match(/\)/g) || []).length;
  }
  return { block, end: i };
}
function ignoreBan(root) {
  const problems = [];
  for (const d of [path.join(root, "src"), path.join(root, "tests")]) {
    const scanIgnore = (dir) => {
      for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, e.name);
        if (e.isDirectory()) { scanIgnore(p); continue; }
        if (!e.name.endsWith(".rs")) continue;
        const lines = fs.readFileSync(p, "utf8").split(/\r?\n/);
        for (let i = 0; i < lines.length; i++) {
          const t = lines[i].trim();
          if (!t.startsWith("#[")) continue;
          const { block, end } = attributeBlock(lines, i);
          if (!/\bignore\b/.test(block)) { i = end; continue; }
          if (!PLATFORM_IGNORE.test(block)) problems.push(IGNORE_ADVICE + "：" + rel(root, p) + ":" + (i + 1));
          i = end;
        }
      }
    };
    scanIgnore(d);
  }
  return problems;
}

module.exports = { fenceLiterals, batchAscii, fenceProse, ignoreBan };
