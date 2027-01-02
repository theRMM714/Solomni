// e2e 夹具的版本化写动作注入 helper（driver.js 与 browser.cjs 共用）。
// 约束：每个版本化写动作前都重新读 /api/state 的域版本并注入 expected_version；不得缓存打开时的旧值，
//       也不得省略字段放宽生产入口；未知受保护动作或指令清单与映射漂移直接失败。
"use strict";
const fs = require("node:fs");
const path = require("node:path");

const REGISTRY_ACTIONS = new Set([
  "upsert_provider",
  "remove_provider",
  "upsert_model",
  "remove_model",
  "set_core_model",
  "probe_model_tools",
  "upsert_agent",
  "remove_agent",
  "set_settings",
]);

const MODULES_ACTIONS = new Set([
  "set_module_config",
  "reset_module_config",
  "set_module_enabled",
  "trust_module",
  "untrust_module",
]);

const RESIDENTS_ACTIONS = new Set([
  "upsert_mcp_connection",
  "remove_mcp_connection",
]);

const CONDITIONAL_ACTIONS = new Set(["control_resident", "control_mcp_connection"]);

// 这三个是 CLI 聚合入口（config / resident / mcp），不是 E2E 直接调用的 HTTP 写动作；
// 其读写分支由 CLI 适配层按动作注入版本。
const CLI_AGGREGATE_COMMANDS = new Set(["config", "resident", "mcp"]);

const PROTECTED_ACTIONS = new Set([
  ...REGISTRY_ACTIONS,
  ...MODULES_ACTIONS,
  ...RESIDENTS_ACTIONS,
  ...CONDITIONAL_ACTIONS,
]);

/** 从生产 commands.yaml 的 expected_version 参数反查所有受版本保护的指令名。 */
function protectedActionsFromCommands(root) {
  const files = [
    "src/units/business/catalog/registry/commands.yaml",
    "src/units/business/catalog/modules/commands.yaml",
    "src/units/business/residents/commands.yaml",
  ];
  const found = new Set();
  for (const rel of files) {
    const text = fs.readFileSync(path.join(root, rel), "utf8");
    let current = null;
    let protectedParam = false;
    const flush = () => {
      if (current && protectedParam && !CLI_AGGREGATE_COMMANDS.has(current)) found.add(current);
    };
    for (const line of text.split(/\r?\n/)) {
      const name = /^  - name: ([A-Za-z0-9_.-]+)\s*$/.exec(line);
      if (name) {
        flush();
        current = name[1];
        protectedParam = false;
        continue;
      }
      if (current && /^ {6}expected_version:\s*$/.test(line)) {
        protectedParam = true;
      }
    }
    flush();
  }
  return found;
}

/** 目的：返回指令清单与夹具映射不一致的问题列表（本地静态守卫与 E2E 启动共用）。 */
function versionedMappingProblems(root) {
  const problems = [];
  let actual;
  try {
    actual = protectedActionsFromCommands(root);
  } catch (e) {
    return ["版本化写动作守卫：读取生产指令清单失败：" + e.message];
  }
  for (const action of actual) {
    if (!PROTECTED_ACTIONS.has(action)) {
      problems.push(
        "版本化写动作守卫：生产指令 " + action + " 需要 expected_version，但 E2E helper 未登记域映射",
      );
    }
  }
  for (const action of PROTECTED_ACTIONS) {
    if (!actual.has(action)) {
      problems.push(
        "版本化写动作守卫：E2E helper 登记了 " + action + "，但生产指令清单已不再要求 expected_version",
      );
    }
  }
  return problems;
}

function assertVersionedMapping(root) {
  const base = root || path.resolve(__dirname, "..", "..", "..");
  const problems = versionedMappingProblems(base);
  if (problems.length) throw new Error(problems.join("；"));
}

/** 目的：返回写动作的版本域；非版本动作返回 null；条件动作的未知 action 直接失败。 */
function versionedDomain(action, body) {
  if (REGISTRY_ACTIONS.has(action)) return "registry";
  if (MODULES_ACTIONS.has(action)) return "modules";
  if (RESIDENTS_ACTIONS.has(action)) return "residents";
  if (action === "control_resident") {
    const op = body && body.action;
    if (op === "enable" || op === "disable") return "modules";
    if (op === "approve" || op === "keep_old") return "residents";
    if (op === "start" || op === "stop") return null;
    throw new Error(
      "E2E versioned helper：control_resident 缺少或遇到未登记动作（" +
        String(op) +
        "）——请显式登记其版本域",
    );
  }
  if (action === "control_mcp_connection") {
    const op = body && body.action;
    if (op === "enable" || op === "disable" || op === "approve" || op === "keep_old") {
      return "residents";
    }
    if (op === "start" || op === "stop") return null;
    throw new Error(
      "E2E versioned helper：control_mcp_connection 缺少或遇到未登记动作（" +
        String(op) +
        "）——请显式登记其版本域",
    );
  }
  return null;
}

/** 目的：给控制台 / 浏览器夹具造同一个版本化写入口；每个版本化动作前重新读取 /api/state。 */
function createVersionedWriter(api, root) {
  assertVersionedMapping(root);
  return async function versionedWrite(action, body) {
    const input = body || {};
    const domain = versionedDomain(action, input);
    if (!domain) {
      return api("POST", "/api/commands/" + action, input);
    }
    if (Object.prototype.hasOwnProperty.call(input, "expected_version")) {
      throw new Error(
        "E2E versioned helper：" + action + " 不接受手写 expected_version，必须由 helper 每次读取 /api/state 注入",
      );
    }
    const state = await api("GET", "/api/state");
    if (!state || state.status !== 200 || !state.json) {
      throw new Error(
        "E2E versioned helper：读取 /api/state 取 " +
          domain +
          "_version 失败（status " +
          (state && state.status) +
          "）",
      );
    }
    const key = domain + "_version";
    const version = state.json[key];
    if (!Number.isInteger(version) || version < 0) {
      throw new Error(
        "E2E versioned helper：/api/state 未返回整数 " + key + "（动作 " + action + "）",
      );
    }
    return api("POST", "/api/commands/" + action, Object.assign({}, input, { expected_version: version }));
  };
}

if (require.main === module) {
  assertVersionedMapping(process.argv[2]);
  console.log("E2E-VERSIONED-OK");
}

module.exports = {
  createVersionedWriter,
  versionedDomain,
  versionedMappingProblems,
  assertVersionedMapping,
  protectedActionsFromCommands,
};
