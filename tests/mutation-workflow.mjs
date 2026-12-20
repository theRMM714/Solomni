// 突变工作流自检：钉住「plan 产出 → GitHub 矩阵消费」「分片 0 起（k<n）」「没有分片必须失败」「缺片必须判红」「报告键只认 unit」「发布先确认报告再动分支」等契约。
// 为什么要单开一个自检：这三处出错时 workflow 仍是**语法合法**的（矩阵求值是 GitHub 侧运行时错误，
// 脚本里的静默 exit 0 也不是语法问题），actionlint / zizmor 都判绿——只能靠本地断言把语义钉住。
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const mutation = require("./lib/mutation.js");
const merge = require("./lib/mutation-merge.js");
const markers = require("./lib/markers.js");

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (...p) => fs.readFileSync(path.join(ROOT, ...p), "utf8");
const WF = read(".github", "workflows", "mutants.yml");
const PLAN = read("tests", "mutation-plan.mjs");
const MERGE_CLI = read("tests", "ci-mutation-merge.mjs");
const PUBLISH = read("tests", "ci-mutation-publish.mjs");
const MUTATION_CLI = read("tests", "ci-mutation.mjs");
const MERGE_LIB = read("tests", "lib", "mutation-merge.js");

/** 目的：把分片清单包成 GitHub 的矩阵对象；数组会被 strategy 判「A sequence was not expected」。 */
function checkMatrixShape() {
  const matrix = mutation.matrixOf(["0/3", "1/3", "2/3"]);
  assert.ok(matrix && typeof matrix === "object" && !Array.isArray(matrix), "matrixOf 必须给对象：strategy.matrix 不接受裸数组");
  assert.deepEqual(matrix, { include: [{ shard: "0/3" }, { shard: "1/3" }, { shard: "2/3" }] }, "分片清单必须挂在 include 下，每项一个 shard");
  assert.deepEqual(mutation.matrixOf([]), { include: [] }, "空分片也要是对象（形状稳定，调用方不用分支）");

  // 产出端与消费端必须同形：plan 写 p.matrix，workflow 读 needs.plan.outputs.matrix。
  assert.ok(WF.includes("JSON.stringify(p.matrix)"), "plan 必须把 matrix 对象写进 GITHUB_OUTPUT");
  assert.ok(!WF.includes("JSON.stringify(p.include)"), "不许再写 p.include：裸数组就是 run 45190171729 的根因");
  assert.ok(WF.includes("matrix: ${{ fromJSON(needs.plan.outputs.matrix) }}"), "mutation 的矩阵必须仍从 plan 输出读");
  assert.ok(WF.includes("needs.plan.result == 'success'"), "plan 没成功时不许造分片 job");
}

/** 目的：plan 脚本真跑一次，确认落盘的 JSON 就是 workflow 消费的形状（不靠猜）。 */
function checkPlanOutput() {
  const run = spawnSync(process.execPath, [path.join(ROOT, "tests", "mutation-plan.mjs"), "--fallback=2"], {
    cwd: ROOT,
    encoding: "utf8",
    timeout: 5 * 60 * 1000,
  });
  assert.equal(run.status, 0, "mutation-plan 必须能跑通：" + String(run.stderr || run.stdout).slice(-400));
  const plan = JSON.parse(read("target", "mutation-plan.json"));
  assert.equal(plan.include, undefined, "计划里不该再有 include 字段（形状已收口到 matrix）");
  assert.ok(plan.matrix && typeof plan.matrix === "object" && !Array.isArray(plan.matrix), "计划必须带 matrix 对象");
  assert.ok(Array.isArray(plan.matrix.include), "plan.matrix.include 必须是数组");
  assert.equal(plan.matrix.include.length, plan.shards.length, "矩阵项数必须等于分片数");
  plan.shards.forEach((s, i) => assert.equal(plan.matrix.include[i].shard, s, "第 " + i + " 片必须对得上 matrix.include[" + i + "].shard"));
}

/** 目的：分片索引必须 0 起且 k<n——cargo-mutants 的 --shard 拒绝 k=n（run 46444428688 末片 n/n 被拒的根因）。 */
function checkShardIndexBase() {
  // plan 真跑一次：无论走计数还是 --fallback，分片都必须是 0/n…(n-1)/n（与环境是否装 cargo-mutants 无关）。
  const run = spawnSync(process.execPath, [path.join(ROOT, "tests", "mutation-plan.mjs"), "--fallback=3"], {
    cwd: ROOT, encoding: "utf8", timeout: 5 * 60 * 1000,
  });
  assert.equal(run.status, 0, "mutation-plan --fallback=3 必须跑通：" + String(run.stderr || run.stdout).slice(-400));
  const plan = JSON.parse(read("target", "mutation-plan.json"));
  const n = plan.shards.length;
  assert.ok(n >= 1, "至少一片");
  plan.shards.forEach((s, i) => assert.equal(s, i + "/" + n, "第 " + i + " 片必须 " + i + "/" + n + "（0 起连续）"));
  assert.equal(plan.shards[0], "0/" + n, "首片必须 0/n");
  assert.equal(plan.shards[n - 1], (n - 1) + "/" + n, "末片必须 (n-1)/n（k<n），不是 n/n");
  // ci-mutation 校验源必须是 0<=k<n。
  assert.ok(MUTATION_CLI.includes("shardIndex >= 0 && shardIndex < shardCount"), "ci-mutation 校验必须是 0<=k<n");
  // 行为验证：k=n（2/2）必须在调 cargo 前就被拒、退出 2。
  const bad = spawnSync(process.execPath, [path.join(ROOT, "tests", "ci-mutation.mjs")], {
    cwd: ROOT, encoding: "utf8", timeout: 60 * 1000,
    env: Object.assign({}, process.env, { MUTATION_SHARD: "2/2" }),
  });
  assert.equal(bad.status, 2, "MUTATION_SHARD=2/2（k=n）必须被拒、退出 2");
  assert.ok(/越界/.test(String(bad.stderr || "")), "拒绝时要说明越界");
}

/** 目的：数变异体的解析与管道缓冲；默认 1 MiB 会让 --list 的输出 ENOBUFS 并悄悄退回固定片数。 */
function checkCounting() {
  const many = Array.from({ length: 5000 }, (_, i) => ({ file: "src/x.rs", line: i + 1, col: 1 }));
  assert.equal(mutation.countMutants(JSON.stringify(many)), 5000, "整段 JSON 数组要数得对");
  assert.equal(mutation.countMutants(JSON.stringify({ mutants: many })), 5000, "--list --json 的 {mutants:[…]} 形状要数得对");
  assert.equal(mutation.countMutants(many.map((m) => JSON.stringify(m)).join("\n")), 5000, "逐行 JSONL 要数得对");
  assert.equal(mutation.countMutants("src/x.rs:3:7: replace + with -\nsrc/y.rs:9:2: replace < with >"), 2, "纯文本按 file:line:col 行数");
  assert.equal(mutation.countMutants(""), 0, "空输出算 0，不算错");
  assert.ok(mutation.LIST_MAX_BUFFER >= 8 * 1024 * 1024, "LIST_MAX_BUFFER 必须显著高于 Node 默认的 1 MiB");
  assert.ok(PLAN.includes("maxBuffer: mutation.LIST_MAX_BUFFER"), "plan 脚本必须把 LIST_MAX_BUFFER 传给 spawnSync");
}

/** 目的：--workspace 与按包目标不能退回「只测根 package」——kernel 抽成 workspace crate 后 151 个变异体曾静默消失；声明了却 0 个变异体的文件也必须判红。 */
function checkWorkspaceAndZeroYield() {
  const pkgs = [
    { name: "solomni", manifest_path: path.join(ROOT, "Cargo.toml") },
    { name: "solomni-kernel", manifest_path: path.join(ROOT, "crates", "kernel", "Cargo.toml") },
  ];
  const groups = mutation.groupFilesByPackage(["src/x.rs", "crates/kernel/src/kernel/x.rs"], pkgs, ROOT);
  assert.deepEqual(groups.map((g) => g.package.name).sort(), ["solomni", "solomni-kernel"], "两个包的文件要分到各自的 package");
  assert.deepEqual(groups.find((g) => g.package.name === "solomni-kernel").files, ["crates/kernel/src/kernel/x.rs"]);
  assert.deepEqual(mutation.testArgsForPackage("solomni"), ["--bin", "solomni"]);
  assert.deepEqual(mutation.testArgsForPackage("solomni-kernel"), ["--lib"], "kernel crate 用 --lib，不能沿用根的 --bin solomni");
  assert.throws(() => mutation.testArgsForPackage("new-crate"), /定义突变测试目标/, "新包没有登记测试目标要显式失败，不许默认跑全 workspace");
  assert.throws(() => mutation.groupFilesByPackage([path.join(ROOT, "..", "outside.rs")], pkgs, ROOT), /不属于任何 workspace package/);

  assert.ok(PLAN.includes('"--workspace"'), "plan 的 --list 必须带 --workspace，否则 kernel crate 静默漏选");
  assert.ok(PLAN.includes("zeroYieldFiles"), "plan 必须对 0 个变异体的声明文件判红");
  assert.ok(MUTATION_CLI.includes("groupFilesByPackage"), "ci-mutation 必须按 package 分组调用");
  assert.ok(MUTATION_CLI.includes("--package"), "ci-mutation 必须显式 --package，不能靠默认根 package");
  assert.ok(MUTATION_CLI.includes("fs.mkdirSync(MUTANTS_OUT, { recursive: true })"), "mutants.out 父目录要先建：cargo-mutants 只建 --output 的末级目录");

  const arr = [{ file: "a.rs" }, { file: "a.rs" }, { file: "b.rs" }];
  assert.deepEqual(mutation.mutantsByFile(JSON.stringify(arr)), { total: 3, byFile: { "a.rs": 2, "b.rs": 1 } });
  assert.deepEqual(mutation.mutantsByFile(JSON.stringify({ mutants: arr })).byFile, { "a.rs": 2, "b.rs": 1 });
  assert.equal(mutation.mutantsByFile(arr.map((m) => JSON.stringify(m)).join("\n")).total, 3);
  assert.equal(mutation.mutantsByFile("a.rs:1:2: replace\nb.rs:3:4: delete").byFile["a.rs"], 1);
  assert.deepEqual(mutation.zeroYieldFiles(["a.rs", "b.rs"], { "a.rs": 2 }), ["b.rs"], "声明了却 0 个变异体的文件要被抓出来");
  assert.deepEqual(mutation.zeroYieldFiles(["a.rs"], { "a.rs": 1 }), [], "有产出的文件不误报");

  assert.equal(mutation.statusOfExitCode(0), "all-caught");
  assert.equal(mutation.statusOfExitCode(2), "missed");
  assert.equal(mutation.statusOfExitCode(3), "timeout");
  assert.equal(mutation.statusOfExitCode(4), "baseline-failed");
  assert.equal(mutation.statusOfExitCode(1), "error");
  assert.equal(mutation.worstStatus(["all-caught", "timeout", "missed"]), "missed", "多包合并取最坏状态");
  assert.equal(mutation.worstStatus(["all-caught"]), "all-caught");
  assert.equal(mutation.worstStatus(["missed", "baseline-failed"]), "baseline-failed");
  assert.equal(mutation.EXIT_BY_STATUS[mutation.worstStatus(["timeout", "missed"])], 2, "合并状态要折回 cargo-mutants 的退出码");
}

/** 目的：没有分片报告时合并必须抛错（不是空跑通过），否则发布环节会清掉上一份结论。 */
function checkMergeEmpty(tmp) {
  fs.mkdirSync(path.join(tmp, "target", "shards"), { recursive: true });
  assert.throws(() => merge.mergeShards(tmp), merge.NoShardReportsError, "没有分片报告时必须抛 NoShardReportsError");
  assert.ok(!fs.existsSync(path.join(tmp, "target", "mutation-report.json")), "失败时不许留下半份报告");
  assert.ok(!MERGE_CLI.includes("process.exit(0)"), "合并入口不许对空分片静默成功");
  assert.ok(MERGE_CLI.includes("process.exit(1)"), "合并入口必须对空分片给非零退出");
  assert.ok(!PUBLISH.includes("::warning title=ci-mutation 未发布::"), "发布脚本不许把「报告缺失」降级成 warning");
  assert.ok(PUBLISH.includes("::error title=ci-mutation 未发布::"), "发布脚本必须把「报告缺失」判成错误");
}

/** 目的：分片真合并——状态取最坏、文件拼齐、报告落盘。 */
function checkMergeShards(tmp) {
  const shard = (name, body, missed) => {
    const dir = path.join(tmp, "target", "shards", name, "target");
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, "mutation-report.json"), JSON.stringify(body));
    if (missed) fs.writeFileSync(path.join(dir, "missed.txt"), missed + "\n");
  };
  shard("mutation-shard-0", {
    scope: "weekly", shard: "0/2", shards: 2, status: "missed", summary: "1 个漏网", unit: null,
    files: ["src/units/pure/permission/domain/permission.rs"], exitCode: 2, ms: 1000,
  }, "src/units/pure/permission/domain/permission.rs:12:5: replace == with !=");
  shard("mutation-shard-1", {
    scope: "weekly", shard: "1/2", shards: 2, status: "all-caught", summary: "全捕获", unit: null,
    files: ["src/units/pure/permission/domain/permission.rs"], exitCode: 0, ms: 900,
  });

  const { report, reportPath } = merge.mergeShards(tmp);
  assert.equal(report.status, "missed", "两片取最坏：missed 压过 all-caught");
  assert.equal(report.exitCode, 2, "missed 对应退出码 2");
  assert.equal(report.shards, 2, "分片数按报告条数");
  assert.equal(report.shardsExpected, 2, "期望片数读自分片 body.shards");
  assert.equal(report.shardReports.length, 2, "逐片记录要齐");
  assert.deepEqual(report.files, ["src/units/pure/permission/domain/permission.rs"], "文件清单去重");
  assert.ok(fs.existsSync(reportPath), "报告必须落盘");
  assert.equal(JSON.parse(fs.readFileSync(reportPath, "utf8")).status, "missed", "落盘报告与返回值一致");
  const missedTxt = fs.readFileSync(path.join(tmp, "mutants.out", "missed.txt"), "utf8");
  assert.ok(missedTxt.includes("mutation-shard-0"), "漏网清单要标出片名");
  assert.ok(missedTxt.includes("replace == with !="), "漏网清单要带原始行");
  assert.equal(report.unit, null, "weekly 没有单元，unit 必须为 null");
}

/** 目的：缺片（某片超时/被取消没写报告）必须抛错判红——不能拿剩余片冒充完整结论照发（假绿）。 */
function checkMergeIncomplete() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "solomni-mutation-incomplete-"));
  try {
    const shard = (name, body) => {
      const d = path.join(dir, "target", "shards", name, "target");
      fs.mkdirSync(d, { recursive: true });
      fs.writeFileSync(path.join(d, "mutation-report.json"), JSON.stringify(body));
    };
    const body = (s) => ({ scope: "weekly", shard: s, shards: 3, status: "all-caught", summary: "全捕获", unit: null, files: [], exitCode: 0, ms: 100 });
    // 期望 3 片，只到 0/3 与 2/3，缺 1/3（模拟该片超时被取消、没写报告）。
    shard("mutation-shard-0", body("0/3"));
    shard("mutation-shard-2", body("2/3"));
    assert.throws(() => merge.mergeShards(dir), (e) => {
      assert.ok(e instanceof merge.IncompleteShardsError, "缺片必须抛 IncompleteShardsError");
      assert.ok(/1\/3/.test(e.message), "错误信息要指出缺 1/3");
      assert.equal(e.expected, 3, "期望片数 3");
      assert.equal(e.got, 2, "实收片数 2");
      return true;
    }, "缺片时必须抛 IncompleteShardsError");
    assert.ok(!fs.existsSync(path.join(dir, "target", "mutation-report.json")), "缺片失败时不许留下半份报告");
    // 入口必须把缺片判成错误（非零退出），不许静默成功。
    assert.ok(MERGE_CLI.includes("IncompleteShardsError"), "合并入口必须识别 IncompleteShardsError");
    assert.ok(MERGE_CLI.includes("::error title=突变分片不齐::"), "合并入口必须对缺片判红");
    assert.ok(MERGE_LIB.includes("class IncompleteShardsError"), "合并库必须定义 IncompleteShardsError");
    // 补齐缺片后应正常合并（证明检测不误伤完整结论）。
    shard("mutation-shard-1", body("1/3"));
    const ok = merge.mergeShards(dir);
    assert.equal(ok.report.shards, 3, "补齐后 3 片正常合并");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

/** 目的：报告在 ci-mutation 分支上的键——weekly 一档、unit 抽查按单元分档，别让不同单元互相覆盖。 */
function checkReportKey() {
  assert.equal(mutation.reportKey({ scope: "weekly" }), "weekly", "weekly 的键就是 weekly");
  assert.equal(mutation.reportKey({ scope: "unit", unit: "permission" }), "unit-permission", "unit 抽查要按单元分键");
  assert.equal(mutation.reportKey({ scope: "unit" }), "unit", "没说单元时退回 scope，不许拼出 unit-undefined");
  assert.equal(mutation.reportKey({ scope: "weekly", unit: null }), "weekly", "weekly 带 unit 也不改键");
  assert.ok(PUBLISH.includes("reportKey(report)"), "发布脚本必须用 reportKey，键规则只留一处");
  for (const [name, text] of [["tests/ci-mutation.mjs", MUTATION_CLI], ["tests/lib/mutation-merge.js", MERGE_LIB], ["tests/ci-mutation-publish.mjs", PUBLISH]]) {
    assert.ok(!text.includes("capability"), name + " 不许再留 capability：单元抽查的字段就叫 unit");
  }
}

/** 目的：发布 job 的步骤顺序——先确认报告在，再重建分支；反过来就是「清空 + warning」。 */
function checkPublishOrder() {
  const at = (s) => WF.indexOf(s);
  const download = at("取回突变产物");
  const verify = at("确认报告存在");
  const wipe = at("把 ci-mutation 重建为空分支");
  const publish = at("tests/ci-mutation-publish.mjs");
  assert.ok(download > 0, "发布 job 必须先取回突变产物");
  assert.ok(verify > download, "确认报告存在必须排在取产物之后");
  assert.ok(wipe > verify, "重建空分支必须排在确认报告之后——顺序反了就会丢掉上一份 weekly 结论");
  assert.ok(publish > wipe, "写入分支必须排在重建之后");
  assert.ok(WF.includes("target/mutation-report.json"), "确认步骤必须判报告文件");
  assert.ok(WF.includes("needs.merge.result == 'success'"), "合并没成功时不许发布");
}

/** 目的：同工作流新派发要直接取消上一轮；发布组的并发仍不取消，避免打断发布。 */
function checkConcurrency() {
  assert.match(
    WF,
    /concurrency:\s*\n\s*group: ci-mutation-run\s*\n\s*cancel-in-progress: true/,
    "ci-mutation-run 必须 cancel-in-progress: true，新派发不能排在旧提交后面"
  );
  assert.match(
    WF,
    /concurrency:\s*\n\s*group: ci-mutation-publish\s*\n\s*cancel-in-progress: false/,
    "ci-mutation-publish 不能取消：发布必须完整"
  );
}

function selfTest() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "solomni-mutation-workflow-"));
  try {
    checkMatrixShape();
    checkPlanOutput();
    checkShardIndexBase();
    checkCounting();
    checkWorkspaceAndZeroYield();
    checkMergeEmpty(tmp);
    checkMergeShards(tmp);
    checkMergeIncomplete();
    checkReportKey();
    checkPublishOrder();
    checkConcurrency();
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

try {
  selfTest();
  console.log("突变工作流契约：矩阵对象 / 计划落盘 / 分片0起(k<n) / 计数缓冲 / workspace 分组 / 按包测试目标 / 0 产出自检 / 状态合并 / 空分片失败 / 分片合并 / 缺片判红 / 报告键 / 发布顺序 / 取消旧run 全通过");
  console.log(markers.TEXT.MUTATION_WORKFLOW_OK);
} catch (e) {
  console.error("突变工作流自检失败：" + String(e && e.message ? e.message : e));
  process.exit(1);
}
