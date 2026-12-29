#!/usr/bin/env node
/**
 * 目的：工具链缓存的身份哈希——CI quality / e2e / cache-seed / coverage 的工具链缓存键唯一计算点。
 * 管：rust-version（根 Cargo.toml）+ dependencies.yaml / links.yaml / dev-tools.js 内容的 sha256；--self-test 自证判定。
 * 不管：Cargo.toml 的其余部分（lints / profile / 依赖声明不改工具链身份；依赖编译缓存走 Cargo.lock 键）、
 *      缓存恢复 / 保存（在组合动作与工作流）、工具链安装（env.js / setup-dev.js）。
 * 联动：.github/actions/quality、.github/actions/e2e、.github/workflows/cache-seed.yml、.github/workflows/coverage.yml；
 *      test.yml 的工作流静态检查 job 跑 --self-test；契约见 rules/testing/execution-ci.md 的「CI」节。
 */
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const IDENTITY_FILES = ["dependencies.yaml", "links.yaml", "dev-tools.js"];

/** 目的：纯函数——工具链身份 → sha256 十六进制；CI 与自测共用同一实现。 */
export function toolchainKey(identity) {
  const material = JSON.stringify({ rustVersion: identity.rustVersion, files: identity.files });
  return crypto.createHash("sha256").update(material, "utf8").digest("hex");
}

/** 目的：从仓库读工具链身份：rust-version 经 env.js 的唯一解析器，三份清单 / 台账取全文。 */
export function readIdentity() {
  const env = require(path.join(ROOT, "env.js"));
  const files = {};
  for (const name of IDENTITY_FILES) files[name] = fs.readFileSync(path.join(ROOT, name), "utf8");
  return { rustVersion: env.requiredRustVersion(), files };
}

/** 目的：自证——身份不变键不变、任一输入变键必变；读取点钉住真实仓库。 */
function selfTest() {
  const assert = (cond, msg) => { if (!cond) { console.error("TOOLCHAIN-KEY-SELFTEST-FAIL：" + msg); process.exit(1); } };
  const base = { rustVersion: "1.101", files: { "dependencies.yaml": "deps-a", "links.yaml": "links-a", "dev-tools.js": "tools-a" } };
  const k0 = toolchainKey(base);
  assert(/^[0-9a-f]{64}$/.test(k0), "键要是 64 位十六进制");
  assert(toolchainKey(JSON.parse(JSON.stringify(base))) === k0, "同一身份必须同键（Cargo.toml 的 lint / 注释变化不进身份）");
  assert(toolchainKey({ ...base, rustVersion: "1.102" }) !== k0, "rust-version 变化必须换键");
  for (const name of IDENTITY_FILES) {
    const changed = { ...base, files: { ...base.files, [name]: base.files[name] + "-changed" } };
    assert(toolchainKey(changed) !== k0, name + " 变化必须换键");
  }
  const real = readIdentity();
  const m = fs.readFileSync(path.join(ROOT, "Cargo.toml"), "utf8").match(/^\s*rust-version\s*=\s*"([^"]+)"/m);
  assert(real.rustVersion === (m ? m[1] : null), "rust-version 要与根 Cargo.toml 一致");
  for (const name of IDENTITY_FILES) {
    assert(real.files[name] === fs.readFileSync(path.join(ROOT, name), "utf8"), name + " 要取全文");
  }
  assert(/^[0-9a-f]{64}$/.test(toolchainKey(real)), "真实仓库身份要算得出键");
  console.log("TOOLCHAIN-KEY-SELFTEST-OK");
}

function main() {
  if (process.argv.includes("--self-test")) { selfTest(); return; }
  process.stdout.write(toolchainKey(readIdentity()) + "\n");
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();