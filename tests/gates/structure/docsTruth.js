/**
 * 结构审查·真相源比对：提示词键表 ↔ prompts 册子、systools 表 ↔ 门户。
 * 为什么机器查：这些"某份文档列出另一处清单"的段落，人一定会忘记同步。
 */
"use strict";
const fs = require("fs");
const path = require("path");

/** 提示词键表：docs/prompt/prompts.md 的「结构与键」是"每份文件里有什么键"的唯一权威，双向比对。 */
function promptKeys(root) {
  const problems = [];
  const promptsDoc = path.join(root, "docs", "prompt", "prompts.md");
  const promptsRoot = path.join(root, "prompts");
  if (!fs.existsSync(promptsDoc)) problems.push("缺 docs/prompt/prompts.md：无法核对提示词键表");
  if (!fs.existsSync(promptsRoot)) problems.push("缺 prompts/：无法核对提示词册");
  if (!fs.existsSync(promptsDoc) || !fs.existsSync(promptsRoot)) return problems;
  const stated = new Map(); // 文件（相对 prompts/）→ 表里提到的顶层键
  let tableFile = null;
  for (const line of fs.readFileSync(promptsDoc, "utf8").split(/\r?\n/)) {
    if (!line.trim().startsWith("|")) continue;
    const cells = line.split("|").map((c) => c.trim());
    if (cells.length < 4) continue;
    if (/^[-: ]+$/.test(cells[1]) && /^[-: ]+$/.test(cells[2])) continue; // 分隔行
    const cell = cells[1].replace(/`/g, "").trim();
    if (cell) tableFile = cell;
    if (!tableFile || !tableFile.endsWith(".yaml")) continue;
    if (!stated.has(tableFile)) stated.set(tableFile, new Set());
    for (const m of cells[2].matchAll(/`([A-Za-z_][A-Za-z0-9_]*)/g)) stated.get(tableFile).add(m[1]);
  }
  const topKeys = (abs) =>
    new Set(
      fs.readFileSync(abs, "utf8").split(/\r?\n/)
        .map((l) => { const m = l.match(/^([A-Za-z_][A-Za-z0-9_]*):/); return m && m[1]; })
        .filter(Boolean),
    );
  for (const [file, keys] of stated) {
    const abs = path.join(promptsRoot, file);
    if (!fs.existsSync(abs)) { problems.push("提示词键表列了不存在的文件：" + file); continue; }
    const top = topKeys(abs);
    for (const k of keys) if (!top.has(k)) problems.push("提示词键表里的键已不存在：" + file + " 的 " + k);
    for (const k of top) if (!keys.has(k)) problems.push("提示词的键没进键表：" + file + " 的 " + k + "（docs/prompt/prompts.md「结构与键」）");
  }
  const walkPrompts = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) { walkPrompts(p); continue; }
      if (!e.name.endsWith(".yaml")) continue;
      const relf = path.relative(promptsRoot, p).replace(/\\/g, "/");
      if (!stated.has(relf)) problems.push("提示词册的文件没进键表：" + relf);
    }
  };
  walkPrompts(promptsRoot);
  return problems;
}

/** 随包真相源：`systools/` 已解散；内置预设 `agents/presets.yaml` 要被门户点名，旧的 `systools/` 不得回来。 */
function systools(root) {
  const problems = [];
  if (fs.existsSync(path.join(root, "systools"))) {
    problems.push("systools/ 已解散：命令声明在 各单元的 commands.yaml，保留名归各布局所有者，内置预设归 agents/presets.yaml");
  }
  const presets = path.join(root, "agents", "presets.yaml");
  if (!fs.existsSync(presets)) {
    problems.push("缺 agents/presets.yaml：无法核对内置 agent 预设");
    return problems;
  }
  const tablesDoc = ["docs/systool.md", "docs/agentloop/tools-and-roles.md"]
    .map((f) => { const abs = path.join(root, f); return fs.existsSync(abs) ? fs.readFileSync(abs, "utf8") : ""; })
    .join("\n");
  if (!tablesDoc.includes("presets.yaml")) {
    problems.push("agents/presets.yaml 没被 docs/systool.md 或 docs/agentloop/tools-and-roles.md 提到（随包真相源要进门户）");
  }
  return problems;
}

module.exports = { promptKeys, systools };