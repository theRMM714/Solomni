/**
 * 结构审查·工具用法事实源：内置工具的调用用法只在各单元 commands.yaml，不在提示词、locale 或工具文档里另抄一份。
 * 判据：① 全部文档 / 提示词 / locale 不出现补丁语法与 solomni filetools 的具体子命令 / 旗语；
 *   ② 提示词只保留通用调用旗标（--help / --schema / --json / --all），不出现 filetools 用法；
 *   ③ 工具/契约文档不出现 commands.yaml 里 agent: true 命令的参数旗标（通用旗标除外）。
 * 模块工具仍在各自 module.yaml；这里只守内置工具，不把模块声明搬进 commands.yaml。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { rel } = require("../../lib/fsutil.js");

const PATCH_MARKER = /\*\*\*\s*(?:SEARCH|REPLACE|Expect|End File|Update File|Add File|Begin Patch|End Patch)\b/gi;
const FILETOOLS_USAGE = /solomni\s+filetools\s+(?:read|list|grep|diff|write|edit|patch|delete|move|--[a-z])/gi;
const FLAG = /(?<![\w-])--[a-z][a-z0-9-]*/g;
const BASE_GENERIC_FLAGS = new Set(["--help", "--schema", "--json", "--all"]);
const PROMPT_MARKER = /filetools/i;
/** 这几处是内置工具契约、提示词与本地化文案的落点；开发 / 测试命令文档不在这里。 */
const CONTRACT_PREFIXES = ["docs/agentloop/", "docs/session/", "docs/filetools/", "docs/prompt/", "docs/i18n/", "docs/receipt/"];
const CONTRACT_FILES = new Set(["README.md", "README_EN.md", "docs/product.md", "docs/systool.md", "rules/conventions.md"]);

function walk(root, dir, ext, out = []) {
  const abs = path.join(root, dir);
  if (!fs.existsSync(abs)) return out;
  for (const e of fs.readdirSync(abs, { withFileTypes: true })) {
    if (e.isDirectory()) {
      if (e.name === "node_modules" || e.name === "target" || e.name === ".git") continue;
      walk(root, path.join(dir, e.name), ext, out);
    } else if (e.name.endsWith(ext)) out.push(rel(root, path.join(abs, e.name)));
  }
  return out;
}

/** 代理工具集合：会话类型表的固定工具组 + 版本工具组 + 节点注入的 submit_report。 */
function agentTools(root) {
  const out = new Set(["submit_report"]);
  const profiles = fs.readFileSync(path.join(root, "agents/presets.yaml"), "utf8");
  for (const m of profiles.matchAll(/^\s*tools:\s*\[(.*?)\]\s*$/gm)) {
    for (const id of m[1].split(",")) if (id.trim()) out.add(id.trim());
  }
  const policy = fs.readFileSync(path.join(root, "src/units/business/workbench/domain/policy.rs"), "utf8");
  for (const name of ["SHARED_TOOLS", "VERSION_READ_TOOLS"]) {
    const block = policy.match(new RegExp("pub const " + name + ": &\\[&str\\] = &\\[([\\s\\S]*?)\\];"));
    if (block) for (const m of block[1].matchAll(/"([a-z_]+)"/g)) out.add(m[1]);
  }
  return out;
}

/** 通用/全局旗标：不属于某个工具参数；全局表来自 CLI 旗语唯一声明 src/presentation/cli/argv.rs。 */
function genericFlags(root) {
  const out = new Set(BASE_GENERIC_FLAGS);
  const source = fs.readFileSync(path.join(root, "src/presentation/cli/argv.rs"), "utf8");
  for (const m of source.matchAll(/long: "(--[a-z0-9-]+)"/g)) out.add(m[1]);
  return out;
}

/** 从 commands.yaml 提取代理工具的参数旗标；通用/全局旗标不算。 */
function toolFlags(root) {
  const out = new Map();
  const agents = agentTools(root);
  const generic = genericFlags(root);
  for (const f of walk(root, "src/units", ".yaml")) {
    if (!f.endsWith("/commands.yaml")) continue;
    let cmd = "";
    let isTool = false;
    let inParams = false;
    let params = [];
    const finish = () => {
      if (!cmd || !isTool || !agents.has(cmd)) return;
      for (const p of params) {
        const flag = "--" + p.replace(/_/g, "-");
        if (!generic.has(flag)) out.set(flag, (out.get(flag) || []).concat(cmd));
      }
    };
    for (const line of fs.readFileSync(path.join(root, f), "utf8").split(/\r?\n/)) {
      const head = line.match(/^  - name: (\S+)/);
      if (head) { finish(); cmd = head[1]; isTool = false; inParams = false; params = []; continue; }
      if (/^    agent:\s*true\s*$/.test(line)) isTool = true;
      if (/^    params:\s*$/.test(line)) { inParams = true; continue; }
      if (inParams && /^    [A-Za-z0-9_-]+:/.test(line)) { inParams = false; }
      if (inParams) {
        const p = line.match(/^      ([A-Za-z0-9_]+):\s*$/);
        if (p) params.push(p[1]);
      }
    }
    finish();
  }
  return out;
}

function contractFile(relPath) {
  return CONTRACT_FILES.has(relPath) || CONTRACT_PREFIXES.some((p) => relPath.startsWith(p));
}

/** 文本判据（纯函数，自测直接调用）。返回命中说明；不读写仓库。 */
function textProblems(relPath, text, flags, generic = BASE_GENERIC_FLAGS) {
  const out = [];
  for (const m of text.matchAll(PATCH_MARKER)) out.push(relPath + ": 文档 / 提示词 / locale 出现补丁语法 " + m[0]);
  for (const m of text.matchAll(FILETOOLS_USAGE)) out.push(relPath + ": 文档 / 提示词 / locale 出现 filetools 调用用法 " + m[0]);
  const isPrompt = relPath.startsWith("prompts/");
  const strict = isPrompt || contractFile(relPath);
  if (strict) {
    for (const m of text.matchAll(FLAG)) {
      if (generic.has(m[0])) continue;
      if (isPrompt || flags.has(m[0])) out.push(relPath + ": 具体工具旗标 " + m[0] + (flags.has(m[0]) ? "（属于 " + [...new Set(flags.get(m[0]))].join("、") + "）" : "") + " 回到 commands.yaml");
    }
  }
  if (isPrompt && PROMPT_MARKER.test(text)) out.push(relPath + ": 提示词不应点名或复述 filetools 用法");
  return out;
}

function scan(root) {
  const flags = toolFlags(root);
  const generic = genericFlags(root);
  const files = new Set([
    ...walk(root, "docs", ".md"),
    ...walk(root, "rules", ".md"),
    ...walk(root, "prompts", ".yaml"),
    ...walk(root, "locales", ".ftl"),
  ]);
  for (const e of fs.readdirSync(root, { withFileTypes: true })) {
    if (e.isFile() && e.name.endsWith(".md")) files.add(e.name);
  }
  const problems = [];
  for (const f of [...files].sort()) {
    const text = fs.readFileSync(path.join(root, f), "utf8");
    problems.push(...textProblems(f, text, flags, generic));
  }
  return { problems, notes: ["工具用法：扫了 " + files.size + " 份文档 / 提示词 / locale；内置工具参数旗标 " + flags.size + " 个"] };
}

function selfTest() {
  const problems = [];
  const flags = new Map([["--expect", ["filetools_write"]]]);
  const mustHit = [
    ["docs/agentloop/x.md", "wire --expect here", "--expect"],
    ["prompts/shared/x.yaml", "用 --expect", "--expect"],
    ["docs/session/x.md", "*** SEARCH", "补丁语法"],
    ["docs/session/x.md", "solomni filetools read", "filetools 调用"],
    ["prompts/shared/x.yaml", "solomni filetools", "filetools"],
  ];
  for (const [file, text, want] of mustHit) {
    const got = textProblems(file, text, flags).join("\n");
    if (!got.includes(want)) problems.push("工具用法门禁自测漏报（" + text + "）：期望含 " + want + "，实得 " + JSON.stringify(got));
  }
  const allowed = [
    ["prompts/shared/x.yaml", "用 --help 或 --schema 查用法", []],
    ["docs/testing/x.md", "node expo.js --expect-dest", []],
    ["docs/agentloop/x.md", "参数、格式与用法以 commands.yaml 为准", []],
  ];
  for (const [file, text, want] of allowed) {
    const got = textProblems(file, text, flags);
    if (JSON.stringify(got) !== JSON.stringify(want)) problems.push("工具用法门禁自测误报（" + text + "）：实得 " + JSON.stringify(got));
  }
  return problems;
}

module.exports = { scan, selfTest, textProblems, toolFlags, genericFlags };
