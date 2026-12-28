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

/** 分片/多包报告的状态严重度：下标越大越坏；与 mutation-merge 的 ORDER 同序。 */
const STATUS_ORDER = ["all-caught", "timeout", "missed", "error", "baseline-failed"];
const EXIT_BY_STATUS = { "all-caught": 0, timeout: 3, missed: 2, error: 1, "baseline-failed": 4 };

/** cargo-mutants 的退出码语义（0 全捕获 / 2 有未捕获 / 3 有超时 / 4 基线挂；其它都是 error）。 */
function statusOfExitCode(code) {
  if (code === 0) return "all-caught";
  if (code === 2) return "missed";
  if (code === 3) return "timeout";
  if (code === 4) return "baseline-failed";
  return "error";
}

/** 多个 package 各自退出后合成一个分片结论：最坏状态优先。 */
function worstStatus(statuses) {
  let worst = "all-caught";
  for (const raw of statuses) {
    const s = STATUS_ORDER.includes(raw) ? raw : "error";
    if (STATUS_ORDER.indexOf(s) > STATUS_ORDER.indexOf(worst)) worst = s;
  }
  return worst;
}

/**
 * 按 package 归组突变文件：cargo metadata 的 package.manifest_path 是绝对路径，取能覆盖该文件的最长包根。
 * 根 Cargo.toml 同时有 [workspace] 与 [package] 时 cargo-mutants 默认只测根 package，`-f crates/...`
 * 会静默返回 0 个变异体；按这个分组逐包调 `--package` 才能把 kernel 重新纳入。
 */
function groupFilesByPackage(files, packages, root) {
  const base = root || process.cwd();
  const groups = new Map();
  for (const file of files) {
    const abs = path.resolve(base, file);
    let owner = null;
    let ownerLen = -1;
    for (const p of packages) {
      const dir = path.dirname(path.resolve(p.manifest_path));
      if ((abs === dir || abs.startsWith(dir + path.sep)) && dir.length > ownerLen) {
        owner = p;
        ownerLen = dir.length;
      }
    }
    if (!owner) throw new Error("突变文件不属于任何 workspace package：" + file);
    if (!groups.has(owner.name)) groups.set(owner.name, { package: owner, files: [] });
    groups.get(owner.name).files.push(file);
  }
  return [...groups.values()];
}

/** 每个被纳入的 package 用哪个 cargo test 目标：不能把根 bin 的过滤参数套到别的 crate 上。 */
const TEST_ARGS_BY_PACKAGE = {
  solomni: ["--bin", "solomni"],
  "solomni-kernel": ["--lib"],
  "solomni-cli": ["--lib"],
  "solomni-diff": ["--lib"],
  "solomni-download": ["--lib", "--tests"],
  "solomni-filetools": ["--lib"],
  "solomni-fs": ["--lib", "--tests"],
  "solomni-work": ["--lib", "--tests"],
};
function testArgsForPackage(name) {
  const args = TEST_ARGS_BY_PACKAGE[name];
  if (!args) throw new Error("没有为包 " + name + " 定义突变测试目标：先在 tests/lib/mutation.js 的 TEST_ARGS_BY_PACKAGE 登记，不许默认跑全 workspace");
  return args.slice();
}

/** `cargo mutants --list --json` 的条目（整段 JSON 数组 / {mutants:[…]} / 逐行 JSONL）；认不出的输出返回空，由调用方显式报错。 */
function listEntries(text) {
  const t = String(text).trim();
  if (!t) return [];
  try {
    const parsed = JSON.parse(t);
    if (Array.isArray(parsed)) return parsed;
    if (parsed && Array.isArray(parsed.mutants)) return parsed.mutants;
  } catch {
    // 逐行 JSONL，继续往下解析
  }
  const lines = t.split(/\r?\n/).filter((l) => l.trim());
  if (lines.length && lines.every((l) => l.trim().startsWith("{"))) {
    const out = [];
    for (const l of lines) {
      try { out.push(JSON.parse(l)); } catch { /* 表头或告警行，跳过 */ }
    }
    return out;
  }
  return [];
}

/** 每文件的变异体数量；`--list` 总数为 0 的声明文件（重导出壳 / 被漏掉的 package）要用它判出来。 */
function mutantsByFile(text) {
  const byFile = {};
  let total = 0;
  for (const m of listEntries(text)) {
    total++;
    const f = m && typeof m.file === "string" ? m.file : "";
    if (f) byFile[f] = (byFile[f] || 0) + 1;
  }
  return { total, byFile };
}

/** 声明了却一个变异体都没有的文件：静默 0 产出会让范围缩水而不变红。 */
function zeroYieldFiles(files, byFile) {
  const counts = byFile || {};
  return files.filter((f) => !(counts[f] > 0));
}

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

/** 数 --list 输出的变异体：整段 JSON 或逐行 JSONL；认不出就是 0，不猜。 */
function countMutants(text) {
  return mutantsByFile(text).total;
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

module.exports = {
  SCHEDULES, unitPrefixes, validate, collect, countMutants, mutantsByFile, zeroYieldFiles, listEntries,
  STATUS_ORDER, EXIT_BY_STATUS, statusOfExitCode, worstStatus, groupFilesByPackage, testArgsForPackage,
  matrixOf, reportKey, LIST_MAX_BUFFER,
};
