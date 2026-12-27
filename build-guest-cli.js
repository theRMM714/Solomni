#!/usr/bin/env node
/**
 * 构建虚拟机 guest 的 Linux `solomni-mini` 客户端，产出到 data/.vm/guest-cli/solomni。
 * 管：选目标三元组、复用项目内工具链/交叉 C 编译器、构建 solomni-mini 的 release 二进制。
 * 不管：启动产品、装 guest；该产物由 `--build-guest-tools` 编入独立 guest-tools 层，产品端点可按会话把同一份 mini 复制进沙箱。
 * 用法：node build-guest-cli.js [--yes]
 */
"use strict";
const { spawnSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const env = require("./env.js");

if (require.main === module) env.reexecProjectNode();

const ROOT = __dirname;

function die(message) {
  console.error("[guest-cli] " + message);
  process.exit(1);
}

(async () => {
  const ready = await env.ensure({ yes: process.argv.includes("--yes") });
  const cargo = ready.cargo;
  const cargoEnv = ready.env;
  env.pinTemp(cargoEnv);
  const arch = process.arch === "arm64" ? "aarch64" : "x86_64";
  const triple = arch + "-unknown-linux-gnu";
  const hostTriple = process.platform === "linux" && (process.arch === "x64" || process.arch === "arm64");
  const cross = hostTriple ? null : env.crossCC(triple);
  const buildEnv = Object.assign({}, cargoEnv);
  let linkerFile = null;
  if (!hostTriple) {
    if (!cross || !cross.env) {
      die("交叉构建 Linux guest CLI 需要 Zig 与 Rust target（" + triple + "）：先运行 node setup-dev.js --yes" +
        (cross ? "（" + cross.why + "）" : ""));
    }
    Object.assign(buildEnv, cross.env);
    const zig = env.devZigDep();
    if (!zig) die("开发清单没有 Zig 交叉 C 编译器条目");
    const zigcc = path.join(zig.install, "bin", "zigcc.js");
    linkerFile = path.join(ROOT, ".tmp", "guest-cli-linker-" + process.pid + (process.platform === "win32" ? ".cmd" : ".sh"));
    fs.mkdirSync(path.dirname(linkerFile), { recursive: true });
    if (process.platform === "win32") {
      fs.writeFileSync(linkerFile, "@echo off\r\n\"" + process.execPath + "\" \"" + zigcc + "\" --target=" + triple + " %*\r\n");
    } else {
      fs.writeFileSync(linkerFile, "#!/bin/sh\nexec \"" + process.execPath + "\" \"" + zigcc + "\" --target=" + triple + " \"$@\"\n");
      fs.chmodSync(linkerFile, 0o755);
    }
    buildEnv["CARGO_TARGET_" + triple.toUpperCase().replace(/-/g, "_") + "_LINKER"] = linkerFile;
  }
  const r = spawnSync(cargo, ["build", "--bin", "solomni-mini", "--release", "--target", triple], {
    cwd: ROOT,
    env: buildEnv,
    stdio: "inherit",
  });
  if (linkerFile) {
    try { fs.unlinkSync(linkerFile); } catch (_) {}
  }
  if (r.error) die("cargo 无法执行：" + r.error.message);
  if (r.status !== 0) die("guest 的 solomni-mini 构建失败（退出码 " + r.status + "）");
  const built = path.join(ROOT, "target", triple, "release", "solomni-mini");
  if (!fs.existsSync(built)) die("构建成功但找不到 " + path.relative(ROOT, built));
  const outDir = path.join(ROOT, "data", ".vm", "guest-cli");
  fs.mkdirSync(outDir, { recursive: true });
  const out = path.join(outDir, "solomni");
  fs.copyFileSync(built, out);
  if (process.platform !== "win32") fs.chmodSync(out, 0o755);
  console.log("[guest-cli] 已产出 solomni-mini：" + path.relative(ROOT, out) + "（" + fs.statSync(out).size + " 字节）");
})();
