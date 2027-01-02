/**
 * 门禁清单：**哪一项检查在哪、读哪些路径、属于哪条车道**只在这里登记。
 * 目的：--list 从这份清单读、--changed 从同一份 inputs 反查、自测按这份清单查完整性——
 *   影响面清单不另写一份，避免"第二权威"。
 * 车道没有第二份顺序表：`lane` 字段决定 gate 进哪条车道，**数组声明顺序即车道顺序**，
 *   所以加一条 gate 只需登记一处，漏登车道在结构上不可能发生（详见 LANES）。
 * 纯文本：gate 不起 cargo，也不改源码/受版本管理文件；docs 的两项会 spawn 已有的 docs-gov.mjs / docs-sync.mjs（判据不搬家）；
 *   唯一写盘是 structure/graph 按设计覆盖被 .gitignore 忽略的仓库根 Structure.html。
 */
"use strict";
const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");
const { matchAny } = require("../lib/fsutil.js");

const S = {
  targets: require("./structure/targets.js"),
  ledgers: require("./structure/ledgers.js"),
  map: require("./structure/map.js"),
  comments: require("./structure/comments.js"),
  platform: require("./structure/platform.js"),
  cfgBoundaries: require("./structure/cfg-boundaries.js"),
  kernelTests: require("./structure/kernel-tests.js"),
  testsApi: require("./structure/tests-api.js"),
  selftest: require("./structure/selftest.js"),
  docsTruth: require("./structure/docsTruth.js"),
  dependency: require("./structure/dependency.js"),
  units: require("./structure/units.js"),
  kernelMechanisms: require("./structure/kernel-mechanisms.js"),
  presentationInbound: require("./structure/presentation-inbound.js"),
  entryTiers: require("./structure/entry-tiers.js"),
  graph: require("./structure/graph.js"),
  values: require("./structure/values.js"),
  capability: require("./structure/capability.js"),
  resourceNames: require("./structure/resource-names.js"),
  terms: require("./structure/terms.js"),
  kernelProducts: require("./structure/kernel-products.js"),
  kernelVocabulary: require("./structure/kernel-vocabulary.js"),
  envSurface: require("./structure/env-surface.js"),
  fsSurface: require("./structure/fs-surface.js"),
  processSurface: require("./structure/process-surface.js"),
  receiptCodes: require("./structure/receipt-codes.js"),
  toolUsage: require("./structure/tool-usage.js"),
  rootEntries: require("./structure/root-entries.js"),
  diskOwners: require("./structure/disk-owners.js"),
  ioOwners: require("./structure/io-owners.js"),
  unitBuckets: require("./structure/unit-buckets.js"),
  toolPaths: require("./structure/tool-paths.js"),
  webLayers: require("./structure/webLayers.js"),
  size: require("./structure/size.js"),
  moduleFiles: require("./structure/module-files.js"),
  permissionValues: require("./structure/permission-values.js"),
  importNames: require("./structure/import-names.js"),
  deadParams: require("./structure/dead-params.js"),
  similar: require("./structure/similar-functions.js"),
  specs: require("./structure/specs.js"),
  mutation: require("./structure/mutation.js"),
};
const D = {
  portals: require("./docs/portals.js"),
  rootRouter: require("./docs/root-router.js"),
  unitIndex: require("./docs/unit-index.js"),
  templates: require("./docs/templates.js"),
  generated: require("./docs/generated.js"),
};

/**
 * 每条记录：id（--only 用）/ lane（决定进哪条车道）/ 所属报告步骤 / kind / inputs（--changed 反查用）/ 执行函数；
 * 再加 `selftest: true` 表示它自证门禁自身可信，额外进自测车道（见 LANE_ORDER_SELFTEST）。
 */
const GATES = [
  { id: "docs/portals", lane: "docs", step: "T0 文档审查", kind: "text", inputs: ["*.md", "docs/**/*.md", "rules/**/*.md"], run: (root) => D.portals.portals(root) },
  { id: "docs/root-router", lane: "docs", step: "T0 文档审查", kind: "text", inputs: ["*.md", "AGENTS.md"], run: (root) => D.rootRouter.rootRouter(root) },
  { id: "docs/index", lane: "docs", step: "T0 文档审查", kind: "text", inputs: ["docs/**/README.md", "docs/README.md"], run: (root) => D.unitIndex.unitIndex(root) },
  { id: "docs/templates", lane: "docs", step: "T0 文档审查", kind: "spawn", inputs: ["docs/templates/**", "docs/**/*.md", "rules/**/*.md", "*.md"], run: (root) => D.templates.templates(root) },
  { id: "docs/generated", lane: "docs", step: "T0 文档审查", kind: "spawn", inputs: ["docs/**/*.md", "rules/**/*.md", "README.md", "README_EN.md", "docs/product.md", "src/units/business/vm/domain/exec.rs", "tests/**/gaps.yaml", "tests/specs/*.yaml", "tests/gates/steps.js", "tests/lib/markers.js", "units.yaml", "tests/gates/structure/units.js"], run: (root) => D.generated.generated(root) },
  { id: "structure/targets", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["Cargo.toml", "tests/**/*.rs"], run: (root, ctx) => S.targets.registration(root, ctx) },
  { id: "structure/orphans", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["Cargo.toml", "tests/**/*.rs"], run: (root, ctx) => S.targets.orphans(root, ctx) },
  { id: "structure/gap-format", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["tests/**/gaps.yaml"], run: (root) => S.ledgers.gapFormat(root) },
  { id: "structure/gap-paths", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["tests/**/gaps.yaml"], run: (root) => S.ledgers.gapPaths(root) },
  { id: "structure/unit-map", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["docs/**/unit-map.md", "src/**/*.rs"], run: (root) => S.map.unitMap(root) },
  { id: "structure/doc-refs", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs", "crates/**/*.rs", "docs/**/*.md", "rules/**/*.md"], run: (root) => S.map.docRefs(root) },
  { id: "structure/comment-contract", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs", "tests/**/*.rs"], run: (root) => S.comments.contract(root).problems },
  { id: "structure/comment-hygiene-tests", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["src/**/*.rs", "tests/**/*.rs"], run: (root) => S.comments.hygieneSelfTests(root) },
  { id: "structure/fence-literals", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs"], run: (root) => S.platform.fenceLiterals(root) },
  { id: "structure/batch-ascii", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["**/*.cmd", "**/*.bat"], run: (root) => S.platform.batchAscii(root) },
  { id: "structure/fence-prose", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["tests/**/*.rs"], run: (root) => S.platform.fenceProse(root) },
  { id: "structure/selftest/parsers", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/lib/**/*.js"], run: (root) => S.selftest.parsers(root) },
  { id: "structure/selftest/outside", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/lib/**/*.js"], run: (root) => S.selftest.outside(root) },
  { id: "structure/selftest/root-paths", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/**/*.js", "*.js"], run: (root) => S.selftest.rootPaths(root) },
  { id: "structure/selftest/gap-paths", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/structure/ledgers.js", "tests/gates/structure/selftest.js"], run: () => S.selftest.gapPaths() },
  { id: "structure/selftest/unit-direction", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/structure/units.js", "tests/gates/structure/selftest.js"], run: () => S.selftest.unitDirection() },
  { id: "structure/selftest/list", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/registry.js"], run: (root) => selfTest(root) },
  { id: "structure/selftest/receipt-codes", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/structure/receipt-codes.js"], run: () => S.receiptCodes.selfTest() },
  { id: "structure/selftest/tool-usage", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/structure/tool-usage.js"], run: () => S.toolUsage.selfTest() },
  { id: "structure/selftest/steps", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/steps.js"], run: (root) => require("./steps.js").selfTest(root) },
  { id: "structure/selftest/authority", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/**/*.js"], run: (root) => require("./structure/selftest-authority.js").authoritySelfTest(root) },
  { id: "structure/selftest/runner", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/lib/cli.js", "tests/lib/spec.js", "tests/lib/plan.js", "tests/gates/structure/selftest.js"], run: (root) => S.selftest.runnerSelfTest(root) },
  { id: "structure/selftest/specs", lane: "structure", step: "T0 结构审查", kind: "text", selftest: true, inputs: ["tests/gates/structure/specs.js", "tests/lib/spec.js", "tests/lib/plan.js", "tests/gates/structure/selftest.js"], run: () => S.selftest.specsSelfTest() },
  { id: "structure/ignore-ban", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs", "tests/**/*.rs"], run: (root) => S.platform.ignoreBan(root) },
  { id: "structure/cfg-boundaries", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs"], run: (root) => S.cfgBoundaries.boundaries(root) },
  { id: "structure/prompt-keys", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["docs/prompt/prompts.md", "prompts/**/*.yaml"], run: (root) => S.docsTruth.promptKeys(root) },
  { id: "structure/systools", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["agents/**/*.yaml", "docs/systool.md", "docs/agentloop/tools-and-roles.md"], run: (root) => S.docsTruth.systools(root) },
  { id: "structure/links", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["links.yaml", "dependencies.yaml", "env.js", "src/**/*.rs"], run: (root) => S.ledgers.links(root) },
  { id: "structure/deps-sha256", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["dependencies.yaml"], run: (root) => S.ledgers.depsSha256(root) },
  {
    id: "structure/receipt-codes",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/pure/receipt/domain.rs", "crates/kernel/src/kernel/contracts/note.rs", "src/**/*.rs", "crates/**/*.rs"],
    run: (root, ctx) => {
      const r = S.receiptCodes.receiptCodes(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/tool-usage",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/**/commands.yaml", "docs/**/*.md", "rules/**/*.md", "prompts/**/*.yaml", "locales/**/*.ftl", "*.md"],
    run: (root, ctx) => {
      const r = S.toolUsage.scan(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  { id: "structure/dependency", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs"], run: (root) => S.dependency.direction(root) },
  {
    id: "structure/units",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["units.yaml", "src/units/**/*.rs"],
    run: (root, ctx) => {
      const r = S.units.units(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/resource-names",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/pure/layout/domain.rs", "src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.resourceNames.resourceNames(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/terms",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: [
      "src/**/*.rs",
      "docs/**/*.md",
      "rules/**/*.md",
      "prompts/**/*.yaml",
      "agents/**/*.yaml",
      "modules/**/*.yaml",
      "tests/**/*.js",
      "tests/**/*.rs",
      "*.md",
    ],
    run: (root, ctx) => {
      const r = S.terms.terms(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/kernel-mechanisms",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["docs/kernel/mechanisms.yaml", "crates/kernel/src/kernel/**/*.rs"],
    run: (root, ctx) => {
      const r = S.kernelMechanisms.kernelMechanisms(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/presentation-inbound",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["docs/presentation/inbound.yaml", "src/presentation/**/*.rs"],
    run: (root, ctx) => {
      const r = S.presentationInbound.presentationInbound(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/entry-tiers",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["docs/entry/layers.yaml", "src/entry/**/*.rs", "src/entry.rs", "src/main.rs"],
    run: (root, ctx) => {
      const r = S.entryTiers.entryTiers(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/values",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/**/*.rs"],
    run: (root, ctx) => {
      const r = S.values.values(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/graph",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    notesOnly: true,
    inputs: ["units.yaml", "src/units/**/*.rs", "docs/presentation/inbound.yaml", "docs/entry/layers.yaml", "docs/kernel/mechanisms.yaml"],
    run: (root, ctx) => {
      const r = S.graph.graph(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  { id: "structure/module-files", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs", "tests/**/*.rs"], run: (root) => S.moduleFiles.layout(root) },
  {
    id: "structure/web-layers",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/presentation/web/assets/**/*.js", "src/presentation/web/assets/index.html"],
    run: (root, ctx) => {
      const r = S.webLayers.webLayers(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/file-size",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.size.fileSize(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/capability-internal",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/**/*.rs"],
    run: (root, ctx) => {
      const r = S.capability.internal(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/root-entries",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: [".gitignore", "modules/**", "src/units/pure/layout/domain.rs"],
    run: (root, ctx) => {
      const r = S.rootEntries.rootEntries(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/disk-owners",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/pure/layout/domain.rs", "src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.diskOwners.diskOwners(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/unit-buckets",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/units/**", "units.yaml"],
    run: (root, ctx) => {
      const r = S.unitBuckets.unitBuckets(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/io-owners",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.ioOwners.ioOwners(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/kernel-products",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["crates/kernel/src/kernel/**/*.rs"],
    run: (root, ctx) => {
      const r = S.kernelProducts.kernelProducts(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/env-surface",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.envSurface.envSurface(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/fs-surface",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.fsSurface.fsSurface(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/process-surface",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.processSurface.processSurface(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  {
    id: "structure/tool-paths",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      const r = S.toolPaths.toolPaths(root);
      ctx.stats.notes = (ctx.stats.notes || []).concat(r.notes);
      return r.problems;
    },
  },
  { id: "structure/permission-values", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs"], run: (root) => S.permissionValues.permissionValues(root) },
  { id: "structure/import-names", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/**/*.rs"], run: (root) => S.importNames.importNames(root) },
  {
    id: "structure/dead-params",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    notesOnly: true,
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      ctx.stats.notes = (ctx.stats.notes || []).concat(S.deadParams.deadParamsNotes(root));
      return [];
    },
  },
  {
    id: "structure/similar-functions",
    lane: "structure",
    step: "T0 结构审查",
    kind: "text",
    notesOnly: true,
    inputs: ["src/**/*.rs"],
    run: (root, ctx) => {
      ctx.stats.notes = (ctx.stats.notes || []).concat(S.similar.similarNotes(root));
      return [];
    },
  },
  { id: "structure/kernel-vocabulary", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["crates/kernel/src/kernel/**/*.rs"], run: (root) => S.kernelVocabulary.kernelVocabulary(root) },
  { id: "structure/kernel-tests", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["crates/kernel/src/kernel/**/*.rs"], run: (root) => S.kernelTests.kernelTests(root) },
  { id: "structure/tests-api", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["src/tests/**/*.rs"], run: (root) => S.testsApi.testsApiOnly(root) },
  { id: "structure/specs", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["tests/specs/**/*.yaml", "tests/journeys/**/*.js", "tests/cross-platform/e2e/driver.js", "tests/cross-platform/e2e/browser.cjs", "tests/cross-platform/e2e/versioned.js", "src/units/**/commands.yaml", "src/tests/**/*.rs"], run: (root) => S.specs.specsGate(root) },
  { id: "structure/mutation", lane: "structure", step: "T0 结构审查", kind: "text", inputs: ["tests/specs/**/*.yaml", "src/**/*.rs"], run: (root) => S.mutation.mutationGate(root) },
];

/** id → gate 记录：runGates / find / 自检共用的索引。 */
const BY_ID = new Map(GATES.map((g) => [g.id, g]));

/**
 * 车道 = 由 GATES 派生的有序 id 列表：`lane` 决定归属、声明顺序决定次序。
 * 报告里 problems 的拼接次序跟着它走——要调报告顺序就调 GATES 的声明顺序。
 */
const LANES = {
  docs: GATES.filter((g) => g.lane === "docs").map((g) => g.id),
  structure: GATES.filter((g) => g.lane === "structure").map((g) => g.id),
};

/** --docs / 全量 T0：文档审查在前、结构审查在后（T0 步骤顺序见 rules/testing/levels.md 的生成段）。 */
const LANE_ORDER_ALL = LANES.docs.concat(LANES.structure);

/**
 * 自测车道 = 带 `selftest` 标记的 gate，按声明顺序，不是又一张手工表。
 * 这些 gate 同时也在结构车道里跑（`lane: "structure"`），所以自检是验收必经；
 * 单列一条车道只为 `--only=selftest` 的诊断：不写报告、只跑门禁自身的可信度。
 */
const LANE_ORDER_SELFTEST = GATES.filter((g) => g.selftest).map((g) => g.id);

function laneIds(name) {
  if (name === "docs") return LANES.docs.slice();
  if (name === "structure") return LANES.structure.slice();
  if (name === "all") return LANE_ORDER_ALL.slice();
  if (name === "selftest") return LANE_ORDER_SELFTEST.slice();
  return null;
}

function find(id) {
  return BY_ID.get(id) || null;
}

/** 跑一组 gate：问题按清单顺序拼接（报告 detail 依赖这个顺序）。 */
function runGates(root, ids) {
  const ctx = { stats: {} };
  const problems = [];
  for (const id of ids) {
    const g = BY_ID.get(id);
    if (!g) throw new Error("未知 gate：" + id);
    for (const p of g.run(root, ctx) || []) problems.push(p);
  }
  return {
    problems,
    notes: ctx.stats.notes || [],
    targets: ctx.stats.targets || [],
    testFiles: ctx.stats.testFiles || 0,
  };
}

function runLane(root, name) {
  const ids = laneIds(name);
  if (!ids) throw new Error("未知车道：" + name);
  return runGates(root, ids);
}

/** 清单自检：id 唯一、lane 取值合法且落进验收车道、selftest 标记有效、字段齐全、inputs 至少命中一个受版本管理的文件（防漂移）。 */
function selfTest(root) {
  const problems = [];
  const bad = (msg) => problems.push("门禁清单自检失败：" + msg);
  const seen = new Set();
  for (const g of GATES) {
    if (!g.id) bad("有 gate 缺 id");
    if (seen.has(g.id)) bad("gate id 重复：" + g.id);
    seen.add(g.id);
    if (g.lane !== "structure" && g.lane !== "docs") bad(g.id + " 的 lane 只能是 structure / docs");
    if (!g.step) bad(g.id + " 缺所属步骤名");
    if (!g.kind) bad(g.id + " 缺 kind");
    if (typeof g.run !== "function") bad(g.id + " 缺 run");
    if (!Array.isArray(g.inputs) || !g.inputs.length) bad(g.id + " 缺 inputs（--changed 依赖它反查）");
  }
  // 车道与自测子集都由清单派生，"引用不存在的 gate / 重复 / 漏进顺序表"这三类在结构上不可能发生，
  // 因此不写只会恒真的断言；这里只判仍然会错的事。
  // 每条 gate 必须落在某条验收车道里（lane 写错 = 该 gate 在任何车道都跑不到，等于静默失效）。
  const inLane = new Set(LANE_ORDER_ALL);
  for (const g of GATES) if (!inLane.has(g.id)) bad("gate 没落进任何验收车道：" + g.id);
  // 自测标记：漏标 = `--only=selftest` 静默少一项；标在 docs 车道的 gate 上 = 它不进结构验收，自检成了旁路。
  if (!LANE_ORDER_SELFTEST.length) bad("没有任何 gate 标了 selftest：自测车道为空");
  for (const g of GATES) {
    if (g.selftest && g.lane !== "structure") bad("gate 标了 selftest 但不在 structure 车道：" + g.id);
    if (!g.selftest && /^structure\/selftest\//.test(g.id)) bad("自测命名空间的 gate 缺 selftest 标记：" + g.id);
  }
  // inputs 至少命中一个 git 跟踪文件：glob 写错时 --changed 会静默失效。
  let files = null;
  try {
    // 含未跟踪但未被忽略的文件：新增 gate / lib 在提交前也要能自检通过。
    files = execFileSync("git", ["ls-files", "--cached", "--others", "--exclude-standard"], { cwd: root, encoding: "utf8", maxBuffer: 32 * 1024 * 1024 }).split(/\r?\n/).filter(Boolean);
  } catch (e) {
    files = null; // 没有 git（导出包 / 压缩探针）：跳过这一条，不假装验过
  }
  if (files) {
    for (const g of GATES) {
      for (const p of g.inputs) {
        if (!files.some((f) => matchAny([p], f))) bad(g.id + " 的 inputs 没命中任何受版本管理的文件：" + p);
      }
    }
    // 盘上的 gate 模块与登记一一对应：新增模块没在 S/D/T 里 require（漏登）要报出来，不能静默失联。
    const helpers = new Set(["unitpath.js", "selftest-authority.js"]);
    for (const sub of ["structure", "docs"]) {
      const dir = path.join(root, "tests", "gates", sub);
      if (!fs.existsSync(dir)) continue;
      for (const file of fs.readdirSync(dir)) {
        if (!file.endsWith(".js") || helpers.has(file)) continue;
        const full = path.resolve(dir, file);
        const loaded = Object.keys(require.cache).some((k) => path.resolve(k) === full);
        if (!loaded) bad("tests/gates/" + sub + "/" + file + " 没有在 registry 里 require（漏登门禁或误放 helper）");
      }
    }
  }
  return problems;
}

/** --list / --changed 共用的只读视图（不含函数，方便 JSON 化）。 */
function listModel() {
  return GATES.map((g) => ({ id: g.id, lane: g.lane, step: g.step, kind: g.kind, selftest: !!g.selftest, notesOnly: !!g.notesOnly, inputs: g.inputs.slice() }));
}

module.exports = { GATES, LANES, LANE_ORDER_ALL, LANE_ORDER_SELFTEST, laneIds, find, runGates, runLane, selfTest, listModel };