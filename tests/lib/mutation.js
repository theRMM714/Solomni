/**
 * 突变范围的唯一声明处：各单元 `tests/specs/<unit>.yaml` 里的 `mutation` 块。
 * 目的：谁需要突变谁自己登记，门禁与 CI 都从这里读；不再维护第二份手写清单（旧 `tests/mutation-scope.json` 已删）。
 * 声明只是菜单，不是闸门：每周只跑 `schedule: weekly` 的单元，手动抽查用 `--unit` 指定。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { loadSpecs } = require("./spec.js");

const SCHEDULES = ["weekly", "none"];
/** 路径里出现这些字符说明写成了 glob：突变范围要具体文件，路径一搬走门禁才会判红。 */
const GLOB = /[*?[\]]/;

/** 单元的全部合法子树：单元住在三个角色桶之一（pure / resource / business），前缀按桶各认一份。 */
function unitPrefixes(unit) {
  if (unit === "kernel") return ["crates/kernel/src/kernel/"];
  return ["src/units/pure/" + unit + "/", "src/units/resource/" + unit + "/", "src/units/business/" + unit + "/"];
}

/**
 * 校验全部 mutation 声明，返回问题列表（空数组=通过）。
 * 只判声明自身是否自洽：schedule 合法、文件存在、落在本单元、不重复、不写 glob、有 case 兜底。
 */
function validate(root) {
  const { specs, problems } = loadSpecs(root);
  const out = problems.slice();
  const owner = new Map();
  for (const spec of specs) {
    const m = spec.mutation;
    if (!m) continue;
    const name = spec.file;
    if (!SCHEDULES.includes(m.schedule)) out.push(name + "：mutation.schedule 只认 weekly / none，收到 " + m.schedule);
    if (!spec.cases.length) out.push(name + "：声明了 mutation 却没有任何 case（突变要有测试兜底，否则变异体全是 survived）");
    for (const file of m.files) {
      if (GLOB.test(file)) {
        out.push(name + "：mutation.files 不许写 glob —— `" + file + "`（列具体文件，路径漂移才会被判红）");
        continue;
      }
      if (!unitPrefixes(spec.unit).some((p) => file.startsWith(p))) {
        out.push(name + "：mutation.files 不在本单元范围（应为 " + unitPrefixes(spec.unit).join(" 或 ") + "…）：`" + file + "`");
      }
      if (file.startsWith("src/tests/")) {
        out.push(name + "：mutation.files 不许指向 src/tests/（测试不给自己做突变）：`" + file + "`");
      }
      const prev = owner.get(file);
      if (prev) {
        if (prev !== spec.unit) out.push("mutation.files 被两个单元重复声明：`" + file + "`（" + prev + " / " + spec.unit + "）");
      } else owner.set(file, spec.unit);
      if (!fs.existsSync(path.join(root, file))) {
        out.push(name + "：mutation.files 指向不存在的文件：`" + file + "`（搬文件时同次改声明）");
      }
    }
  }
  return out;
}

/**
 * 收集一次突变运行的范围。
 * scope=weekly 取所有 `schedule: weekly` 的单元；scope=unit 取指定单元（不论 schedule）。
 * 返回 { problems, scope, unit, units: [{ unit, files }], files }；problems 非空时不应开跑。
 */
function collect(root, opts) {
  const options = opts || {};
  const scope = String(options.scope || "weekly");
  const unit = String(options.unit || "");
  const empty = () => ({ problems: [], scope, unit, units: [], files: [] });
  const fail = (problems) => Object.assign(empty(), { problems });
  if (scope !== "weekly" && scope !== "unit") {
    return fail(["scope 只认 weekly / unit，收到：" + scope + (scope === "capability" ? "（旧单元抽查改成 --scope unit --unit <单元名>）" : "")]);
  }
  if (scope === "unit" && !unit) {
    return fail(["scope=unit 需要 --unit <单元名>：可选值见 tests/specs/*.yaml 的 unit 行"]);
  }
  const problems = validate(root);
  if (problems.length) return fail(problems);
  const { specs } = loadSpecs(root);
  let picked;
  if (scope === "weekly") {
    picked = specs.filter((s) => s.mutation && s.mutation.schedule === "weekly");
  } else {
    const spec = specs.find((s) => s.unit === unit);
    if (!spec) return fail(["未知单元：" + unit + "（tests/specs/ 下没有 " + unit + ".yaml）"]);
    if (!spec.mutation) return fail(["单元 " + unit + " 没有 mutation 声明（tests/specs/" + unit + ".yaml 里加 mutation 块）"]);
    picked = [spec];
  }
  const units = picked.map((s) => ({ unit: s.unit, files: s.mutation.files.slice() }));
  const files = [];
  for (const u of units) for (const f of u.files) files.push(f);
  if (!files.length) {
    return fail([(scope === "weekly" ? "没有任何单元声明 `mutation.schedule: weekly`" : "单元 " + unit + " 的 mutation.files 是空的") + "：范围为空，拒绝空跑"]);
  }
  return { problems: [], scope, unit, units, files };
}

/** `cargo mutants --list --json` 的输出随范围线性增长，Node 默认 1 MiB 的管道缓冲装不下；显式放大并留足余量。 */
const LIST_MAX_BUFFER = 64 * 1024 * 1024;

/** 数 --list 输出的变异体：优先整段 JSON，其次逐行 JSONL，最后退回纯文本「file:line:col: …」。 */
function countMutants(text) {
  const t = String(text).trim();
  if (!t) return 0;
  try {
    const parsed = JSON.parse(t);
    if (Array.isArray(parsed)) return parsed.length;
    if (parsed && Array.isArray(parsed.mutants)) return parsed.mutants.length;
  } catch {
    // 不是整段 JSON，继续按行解析
  }
  const lines = t.split(/\r?\n/).filter((l) => l.trim());
  if (lines.every((l) => l.trim().startsWith("{"))) {
    let n = 0;
    for (const l of lines) {
      try { JSON.parse(l); n++; } catch { /* 表头或告警行，跳过 */ }
    }
    return n;
  }
  return lines.filter((l) => /\.rs:\d+:\d+:/.test(l)).length;
}

/**
 * `strategy.matrix` 的形状收口：GitHub 只接受对象，分片要挂在 `include` 下。
 * 直接喂数组会得到「A sequence was not expected」，job 根本不会创建——所以这里统一出对象，调用方别再自己拼。
 */
function matrixOf(shards) {
  return { include: shards.map((s) => ({ shard: s })) };
}

/**
 * 报告在 ci-mutation 分支上的键：同一键每次覆盖，只留最近一次。
 * weekly 一场一份；unit 抽查按单元分键，否则不同单元的抽查会互相覆盖。
 */
function reportKey(report) {
  const scope = String((report && report.scope) || "");
  const unit = String((report && report.unit) || "");
  return scope === "unit" && unit ? "unit-" + unit : scope;
}

module.exports = { SCHEDULES, unitPrefixes, validate, collect, countMutants, matrixOf, reportKey, LIST_MAX_BUFFER };
