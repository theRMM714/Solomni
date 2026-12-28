//! 目的：把「经 HTTP 驱动真二进制」这一种派发形态收在一处。
//! 管：把选中的旅程 id 交给 e2e 编排器（它起夹具与真二进制），按 E2E-OK 判成败；
//!   整段环境跳过（退出码 0、无 E2E-OK、有 E2E-SKIP）单独带回 `skip`（不是失败，也不是普通 pass），
//!   并把驱动打出的 `[探针]` 跳过带回调用方。
//! 不管：旅程里的断言（在 tests/cross-platform/e2e/driver.js）；夹具准备（在 orchestrator.js）。
//! 联动：tests/journeys/index.js 的 id；run-tests.js 的子集执行（子集不写报告，跳过只能靠这里带出来）。

const path = require("path");
const markers = require("../lib/markers.js");
const parsers = require("../lib/parsers.js");

module.exports = {
  name: "http",
  title: "经 HTTP 驱动真二进制（e2e 旅程）",
  run(ids, ctx, serial, root) {
    // 段选择走环境变量：编排器只负责起夹具与真二进制，不关心选哪几段。
    process.env.E2E_JOURNEY = ids.join(",");
    const e2e = path.join(root, "tests", "cross-platform", "e2e", "orchestrator.js");
    // 预算与 e2e 步骤同一份：虚拟机档真机验收（SOLOMNI_VM_LIVE=1）要真起 guest，缺省 20 分钟装不下。
    const steps = require("../gates/steps.js");
    const r = ctx.proc.sh(process.execPath, [e2e], steps.vmLiveBudget(steps.E2E_TIMEOUT_MS));
    const e2eSkip = markers.TEXT.E2E_SKIP || "E2E-SKIP";
    const ok = r.code === 0 && r.out.includes(markers.TEXT.E2E_OK);
    // 整段环境跳过：编排器把驱动的退出码 20 翻成 E2E-SKIP，既不是通过也不能算失败。
    const skipped = r.code === 0 && !ok && r.out.includes(e2eSkip);
    // 驱动段内的环境档跳过（如虚拟机档没开 opt-in）也走 `[探针]`：不带出来就成了"整段旅程通过"的假绿。
    const skips = parsers.skipsIn(r.out);
    if (skipped) {
      return [{
        ok: true,
        skip: true,
        label: "旅程 " + ids.join(","),
        detail: "E2E-SKIP（整段环境跳过）" + (skips.length ? "（环境跳过 " + skips.length + " 条）" : ""),
        tail: r.out,
        skips,
      }];
    }
    const detail = ok
      ? "E2E-OK" + (skips.length ? "（环境跳过 " + skips.length + " 条）" : "")
      : "日志 " + r.log;
    return [{ ok, label: "旅程 " + ids.join(","), detail, tail: r.out, skips }];
  },
};
