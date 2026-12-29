/**
 * 开发环境清单：**唯一真相**——setup-dev.js 按它装，run-tests.js 按它查 / 跳过。
 * 管：开发与门禁需要的 Rust 组件、交叉 target、项目内工具（crates）、前端 node 依赖（npm）与只探测的运行时 / 系统前置。
 * 不管：运行环境（那是产品 provision 与 env.js 的事）；安装方式（下载链在 env.js，编排在 setup-dev.js）。
 * 约束：条目写「名字 + 为什么 + 是否必装」；要下载的（zig / crates）另登记版本与本平台下载源（URL 与校验值成对在 links.yaml）。
 *      required=false 的缺项不阻断 `--check`（`--strict` 才要求全齐）；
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
  // 可选：权威验收是 CI 的 Windows / Linux 原生矩阵（macOS 由手动工作流按需验证）；缺交叉 C 工具链 / Apple SDK 的机器按 env-skip 如实记账。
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
    version: "0.17.1",
    install: ".tools/zig/0.17.1",
    sources: {
      "windows-x86_64": "toolchain.zig.0.17.1.windows-x86_64",
      "linux-x86_64": "toolchain.zig.0.17.1.linux-x86_64",
      "macos-x86_64": "toolchain.zig.0.17.1.macos-x86_64",
      "macos-aarch64": "toolchain.zig.0.17.1.macos-aarch64",
    },
  },

  // 预编译钉住安装（env.js 的开发工具安装链）：落 .tools/bin，门禁从 PATH 找。
  // 版本与本平台下载源登记在此，URL 与 sha256 成对在 links.yaml（devtool 域）；
  // 上游没发本平台预编译时退路是钉住版本的源码编译（同一落点与旁证）。
  // 安装写版本旁证（<二进制>.version），与清单版本不符即换装——「存在即已装」会放过与清单不符的版本。
  // 供应链是 T0 安全项，必装；覆盖率工具只服务手动模式。
  crates: [
    {
      name: "cargo-audit", version: "0.23.0", why: "T0 供应链（cargo audit）", required: true,
      sources: {
        "windows-x86_64": "devtool.cargo-audit.0.23.0.windows-x86_64",
        "linux-x86_64": "devtool.cargo-audit.0.23.0.linux-x86_64",
        "macos-x86_64": "devtool.cargo-audit.0.23.0.macos-x86_64",
        "macos-aarch64": "devtool.cargo-audit.0.23.0.macos-aarch64",
      },
    },
    {
      name: "cargo-deny", version: "0.22.3", why: "T0 供应链（cargo deny check）", required: true,
      // 上游 0.22.3 只发 aarch64-apple-darwin，没有 Intel macOS 预编译：那个宿主走源码编译退路。
      sources: {
        "windows-x86_64": "devtool.cargo-deny.0.22.3.windows-x86_64",
        "linux-x86_64": "devtool.cargo-deny.0.22.3.linux-x86_64",
        "macos-aarch64": "devtool.cargo-deny.0.22.3.macos-aarch64",
      },
    },
    {
      name: "cargo-llvm-cov", version: "0.9.4", why: "覆盖率发现模式（--coverage）", required: false,
      sources: {
        "windows-x86_64": "devtool.cargo-llvm-cov.0.9.4.windows-x86_64",
        "linux-x86_64": "devtool.cargo-llvm-cov.0.9.4.linux-x86_64",
        "macos-x86_64": "devtool.cargo-llvm-cov.0.9.4.macos-x86_64",
        "macos-aarch64": "devtool.cargo-llvm-cov.0.9.4.macos-aarch64",
      },
    },
  ],

  // 前端 node 依赖：装法是一次 npm ci（方式归 setup-dev.js），版本由 package.json 与 package-lock.json 钉——
  // 这里只登记「门禁要用哪个包、为什么」，不重复登记版本（否则就是第二个真相源，锁文件一改就漂）。
  // required=false 的缺项不阻断 --check：浏览器腿只在 L4 车道要，缺了那条自己会说清楚。
  npm: [
    { name: "typescript", why: "T0 前端类型检查（node_modules/typescript/bin/tsc -p tsconfig.json）", required: true },
    { name: "playwright", why: "L4 端到端的浏览器腿（tests/cross-platform/e2e/browser.cjs）", required: false },
  ],

  // 只探测、不代装：node / python 由 env.js 统一引导装进项目内；git / curl / tar 属系统前置，
  // 项目不伸手系统包管理——缺了就如实说出来（下载装不成 / 影响面反查降级），不静默。
  probe: [
    { name: "node", why: "前端冒烟与 node 模块工具" },
    { name: "python", why: "python 模块工具与真实 MCP 端到端" },
    { name: "git", why: "影响面反查（--changed）、卫生工具与覆盖率取差异；缺了按全量降级" },
    { name: "curl", why: "env.js 下载工具链（非 Windows 没有它装不成）" },
    { name: "tar", why: "解包下载的归档（Windows 由系统 tar / PowerShell 兜底）" },
  ],
};
