/**
 * 开发环境清单：**唯一真相**——setup-dev.js 按它装，run-tests.js 按它查 / 跳过。
 * 管：开发与门禁需要的 Rust 组件、交叉 target、项目内工具（crates）与只探测的运行时。
 * 不管：运行环境（那是产品 provision 与 env.js 的事）；安装方式（在 setup-dev.js 一处）。
 * 约束：条目只写「名字 + 为什么 + 是否必装」。required=false 的缺项不阻断 `--check`（`--strict` 才要求全齐）；
 *      必装 = T0 判据本身（缺了这一步没有结论），可选项 = 提前发现 / 手动模式，CI 另有覆盖。
 */
"use strict";

module.exports = {
  // rustup component add：必装项缺了门禁只能靠 CI；可选项目只服务手动覆盖率。
  components: [
    { name: "rustfmt", why: "T0 格式（cargo fmt --check）", required: true },
    { name: "clippy", why: "T0 静态检查（cargo clippy -D warnings）", required: true },
    // add 的名字是 llvm-tools-preview，装完后 component list 里登记为 llvm-tools（listed）。
    { name: "llvm-tools-preview", listed: "llvm-tools", why: "覆盖率发现模式（node run-tests.js --coverage）", required: false },
  ],

  // rustup target add + cargo clippy --target：平台专属 #[cfg] 与平台测试目标本机不编译，靠它提前发现。
  // hosts 是"该在哪种宿主上装"：只看本机能验证的目标，不给注定 env-skip 的目标排队。
  // zig 是该目标 C 依赖（ring 经 rustls）要的交叉 C 编译器在 Zig 里的目标名；没有它就只能 cargo check。
  // 可选：权威验收是 CI 三平台原生矩阵；缺交叉 C 工具链 / Apple SDK 的机器按 env-skip 如实记账。
  targets: [
    { triple: "x86_64-unknown-linux-gnu", hosts: ["windows", "macos"], zig: "x86_64-linux-gnu", why: "Linux 专属 #[cfg] 与 Linux 测试目标", required: false },
    { triple: "x86_64-pc-windows-gnu", hosts: ["linux", "macos"], zig: "x86_64-windows-gnu", why: "Windows 专属 #[cfg] 与 Windows 测试目标", required: false },
    // Apple 目标只要宿主有 Apple SDK（只有 macOS 有）；Zig 里没有 SDK，故 zig 为 null。
    { triple: "aarch64-apple-darwin", hosts: ["macos"], zig: null, why: "macOS 专属 #[cfg] 与 macOS 测试目标", required: false },
    { triple: "x86_64-apple-darwin", hosts: ["macos"], zig: null, why: "macOS 专属 #[cfg] 与 macOS 测试目标", required: false },
  ],

  // 交叉静态检查要的 C 编译器：宿主没有目标平台的 C 工具链时（Windows 目标在 macOS / Linux 上、
  // Linux 目标在 Windows 上），用 Zig 出目标平台的目标文件，clippy 才跑得起来。
  // 版本与产品运行期的 cc 同源（dependencies.yaml 的 toolchain.cc.*），下载源与校验值在 links.yaml。
  // 装到 .tools/zig/<版本>：与产品运行期那份（.tools/toolchains/<目标>/cc）分开，免得两份包装互相覆盖。
  zig: {
    version: "0.15.2",
    install: ".tools/zig/0.15.2",
    sources: {
      "windows-x86_64": "toolchain.zig.0.15.2.windows-x86_64",
      "linux-x86_64": "toolchain.zig.0.15.2.linux-x86_64",
      "macos-x86_64": "toolchain.zig.0.15.2.macos-x86_64",
      "macos-aarch64": "toolchain.zig.0.15.2.macos-aarch64",
    },
  },

  // cargo install --locked --root .tools：落 .tools/bin，门禁从 PATH 找。
  // 供应链是 T0 安全项，必装；覆盖率工具只服务手动模式。
  crates: [
    { name: "cargo-audit", why: "T0 供应链（cargo audit）", required: true },
    { name: "cargo-deny", why: "T0 供应链（cargo deny check）", required: true },
    { name: "cargo-llvm-cov", why: "覆盖率发现模式（--coverage）", required: false },
  ],

  // 只探测、不代装：安装由 env.js 统一引导（node env.js setup --yes，与 Rust 同等待遇）；缺了相关测试会如实 env-skip（探针行可见）。
  probe: [
    { name: "node", why: "前端冒烟与 node 模块工具" },
    { name: "python", why: "python 模块工具与真实 MCP 端到端" },
  ],
};
