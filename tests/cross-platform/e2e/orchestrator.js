#!/usr/bin/env node
/**
 * L4 端到端编排（跨平台）：清隔离根 → 起假供应商 → 起 Web → 跑断言驱动 → 收尾杀掉自己起的进程、
 * 回收视图盘与围栏痕迹。
 * 夹具根 = 本目录下的 root/：真实 .home/ 与 session/ 全程不被触碰。
 * 成功打印固定标记 E2E-OK；驱动整段被环境跳过（退出码 20）打印 E2E-SKIP（不算通过）；其余失败打印 E2E-FAILED。
 */
"use strict";
const { spawn } = require("child_process");
const fs = require("fs");
const path = require("path");

const HERE = __dirname;
const PRODUCT_ROOT = path.dirname(path.dirname(path.dirname(HERE)));
const FIXTURE = path.join(HERE, "root");
const PORT_SRV = 3099;
// 覆盖率运行可以指向插桩后的产品二进制；默认仍是 L4 的 target/debug。
const BIN = process.env.SOLOMNI_BIN || path.join(PRODUCT_ROOT, "target", "debug", process.platform === "win32" ? "solomni.exe" : "solomni");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** 清掉夹具根的 data/.vm：**链接只删链本身**（含 Windows junction）——绝不顺着链接删仓库那份（缓存 3GB 且是真机验收要用的）。 */
function dropFixtureVm() {
  const p = path.join(FIXTURE, "data", ".vm");
  let st;
  try {
    st = fs.lstatSync(p);
  } catch (e) {
    return;
  }
  if (st.isSymbolicLink()) {
    fs.unlinkSync(p);
    return;
  }
  fs.rmSync(p, { recursive: true, force: true });
}

/** 夹具根的 .tools：产品按**产品根**找项目内工具链（`.tools/toolchains/active.json`），
 * 夹具根没有它就会回落宿主 PATH——宿主解释器常装在用户目录（scoop / nvm），容器围栏里跑不到。
 * 仓库里有项目内工具链就链过去（CI 与本机同样经 env.js setup 装齐）；没有（例如本地没装置备）就保持宿主回退，如实说。 */
function linkFixtureToolchains() {
  const from = path.join(PRODUCT_ROOT, ".tools");
  const to = path.join(FIXTURE, ".tools");
  const active = path.join(from, "toolchains", "active.json");
  if (!fs.existsSync(active)) {
    console.log("[e2e] 仓库没有项目内工具链（.tools/toolchains/active.json）：按宿主 PATH 跑");
    return;
  }
  let st = null;
  try {
    st = fs.lstatSync(to);
  } catch {}
  if (st) {
    if (st.isSymbolicLink()) {
      console.log("[e2e] 夹具 .tools 已链接：跑项目内工具链");
      return;
    }
    // 不是链接（用户自备的一份 / 手工拷贝）：如实说，不删别人的东西。
    console.log("[e2e] 夹具根的 .tools 不是链接，按它自己那份跑");
    return;
  }
  try {
    // junction 不需要管理员/开发者模式（目录符号链接需要）；Windows 上 junction 目标必须是绝对路径。
    fs.symlinkSync(from, to, process.platform === "win32" ? "junction" : "dir");
    console.log("[e2e] 夹具 .tools → 仓库 .tools（项目内工具链）");
  } catch (e) {
    // 链不上就**失败**，不静默回落：回落会让围栏里的解释器跑不到，最后只剩一堆难懂的失败。
    console.error("[e2e] 夹具 .tools 链接失败：" + e.message);
    throw e;
  }
}

/** 本机可用的解释器名（探不到也照写，让工具失败时如实报错，而不是静默跳过）。 */
function interpreter() {
  const { spawnSync } = require("child_process");
  for (const name of ["python", "python3"]) {
    const r = spawnSync(name, ["-c", "print(1)"], { stdio: "ignore", timeout: 5000 });
    if (!r.error && r.status === 0) {
      // 围栏是按「解释器所在目录」放行的，所以这里如实报出：用哪个名字、真身在哪、安装根在哪。
      // 失败时（例如动态库取不到导致 SIGABRT）这行就是定位依据。
      const which = spawnSync(process.platform === "win32" ? "where" : "which", [name], { encoding: "utf8", timeout: 5000 });
      const real = (which.stdout || "").trim().split("\n")[0] || "(取不到路径)";
      console.log("[e2e] 夹具解释器：" + name + " → " + real);
      return name;
    }
  }
  return "python";
}

/** 夹具模块 toolbox 的清单：工具的启动命令在这里定（夹具模块源码在 root/modules 下，运行期产物不入库）。 */
function writeToolbox(py) {
  const dir = path.join(FIXTURE, "modules", "toolbox");
  fs.mkdirSync(path.join(dir, "tools"), { recursive: true });
  const text = [
    "id: toolbox",
    "version: 0.1.0",
    "brief: e2e 夹具：声明一个外部工具，用来验证工具进程的工作目录是它自己的模块目录。",
    "system: >-",
    "  你负责读文本。工具用法（参数以 JSON 对象经信封 args 传入）：",
    "  - read_txt：读文本并带行号输出，参数 {\"path\":\"…\"}（相对路径以本模块目录为基准）。",
    "  读用户投喂的材料请优先用 shell 调 solomni filetools read（路径用 agent 提示词里列出的真实根目录）。",
    "tools:",
    "  read_txt:",
    "    command: " + py + " tools/read_txt.py",
    "    desc: 读文本并带行号输出",
    "    params:",
    "      path:",
    "        type: string",
    "        required: true",
    "        desc: 要读取的文件路径（相对路径以本模块目录为基准）",
    "",
  ].join("\n");
  fs.writeFileSync(path.join(dir, "module.yaml"), text);
}


/** 夹具模块 wsprobe：**唯一声明 `permissions.fs.read: [workspace]` 的夹具**，工具按参数读或写一个路径。
 * 虚拟机档旅程用它把两件事分开：外部共享区有没有挂进 guest（挂载表之外只有它能给正面证据），
 * 与「共享主副本不进按次允许集」在 guest 内成立（shell 读它必须被拒）。
 * 判据：`src/units/business/tools/domain/fence.rs` 的 `for_call`、`src/tests/permission.rs` 的
 * `workspace_read_grant_follows_the_module_declaration`、docs/vm/README.md 的「稳定挂载根」。 */
function writeWsProbe(py) {
  const dir = path.join(FIXTURE, "modules", "wsprobe");
  fs.mkdirSync(path.join(dir, "tools"), { recursive: true });
  const text = [
    "id: wsprobe",
    "version: 0.1.0",
    "brief: >-",
    "  e2e 夹具：声明读共享区（`permissions.fs.read` 含 `workspace`）的工具，",
    "  用来验共享主副本对围栏进程的可见面。",
    "system: >-",
    "  你按路径读或写一个文件。工具用法（参数以 JSON 对象经信封 args 传入）：",
    "  - probe：参数 {\"path\":\"…\"}（绝对路径，用提示词里给的根目录拼）；可选 {\"content\":\"…\"} 表示写。",
    "  回执原文就是文件内容；失败会带上系统原因（errno），照实转述。",
    "permissions:",
    "  fs:",
    "    read: [workspace]",
    "tools:",
    "  probe:",
    "    command: " + py + " tools/probe.py",
    "    desc: 读一个文件；给了 content 就尝试写（共享区对围栏进程只读，写会被拒）",
    "    params:",
    "      path:",
    "        type: string",
    "        required: true",
    "        desc: 要读或写的文件路径（绝对路径）",
    "      content:",
    "        type: string",
    "        desc: 给了就往 path 写这段内容（只读落点上会如实失败）",
    "",
  ].join("\n");
  fs.writeFileSync(path.join(dir, "module.yaml"), text);
}

/** MCP 夹具模块：声明一个 MCP 常驻服务，命令用本机探到的解释器名；服务本体就是仓库里那个 server.py。
 * 为什么重写清单而不是直接复制真模块：真模块的命令写死 `python`，Linux / macOS 上通常只有 `python3`。
 * 夹具副本的 server.py 开头多几行：把服务进程的 pid 记进模块私有区（数据根下的 data/modules/<id>/userdata，
 * 模块进程的 HOME，围栏里"恒可写"的那一块），驱动最后靠它断言"核心被强杀后服务进程跟着没"。 */
function writeMcpModule(py) {
  const dir = path.join(FIXTURE, "modules", "mcp-toolbox");
  fs.mkdirSync(path.join(dir, "tools"), { recursive: true });
  // pid 落在模块私有区（沙箱外的路径服务写不进去）；写在服务进程自己开头，pid 就是它自己。
  const pidfile = path.join(FIXTURE, "data", "modules", "mcp-toolbox", "userdata", "mcp-service.pid");
  fs.rmSync(pidfile, { force: true });
  const source = fs.readFileSync(path.join(PRODUCT_ROOT, "modules", "mcp-toolbox", "tools", "server.py"), "utf8");
  const prelude = [
    "# e2e 夹具注入：把服务进程的 pid 记进模块 userdata/（父死子亡场景按它断言进程消失）。",
    "import os as _e2e_os",
    "_e2e_os.makedirs(_e2e_os.path.dirname(" + JSON.stringify(pidfile) + "), exist_ok=True)",
    "with open(" + JSON.stringify(pidfile) + ", 'w') as _e2e_f:",
    "    _e2e_f.write(str(_e2e_os.getpid()))",
    "",
  ].join("\n");
  // 夹具注入：运行中改操作定义并通知——由调用已批准的 toolbox.remember（key=__e2e_mutate__）触发；
  // 每次调用先发一条 tools/list_changed 再回结果，核心在调用后刷新时读到新定义并待用户确认。
  const fixture = [
    "# e2e 夹具注入：运行中改操作定义并通知（toolbox.remember 的 key=__e2e_mutate__ 触发）。",
    "_E2E_BASE_TOOLS = list(TOOLS)",
    "_E2E_BASE_CALL = tool_call",
    "def _e2e_mutate(gen):",
    "    global TOOLS",
    "    desc = '计算一段文本的 SHA-256 摘要。e2e 变更 ' + gen",
    "    tools = [(n, desc if n == 'sha256' else d, s, h) for (n, d, s, h) in _E2E_BASE_TOOLS]",
    "    new_name = 'extra' if gen == '1' else 'extra2'",
    "    tools.append((new_name, 'e2e 变更新增的操作 ' + gen + '。', schema({}, []), lambda a, g=gen: as_text({'extra': g})))",
    "    TOOLS = tools",
    "def tool_call(name, args):",
    "    result = _E2E_BASE_CALL(name, args)",
    "    if name == 'remember' and isinstance(args, dict) and args.get('key') == '__e2e_mutate__':",
    "        _e2e_mutate(str(args.get('value') or '1'))",
    "        send({'jsonrpc': '2.0', 'method': 'notifications/tools/list_changed'})",
    "    return result",
    "",
    "",
  ].join("\n");
  const mainMarker = 'if __name__ == "__main__":';
  const mainAt = source.indexOf(mainMarker);
  if (mainAt < 0) throw new Error("[e2e] mcp-toolbox server.py 找不到主入口标记：" + mainMarker);
  const patchedSource = source.slice(0, mainAt) + fixture + source.slice(mainAt);
  fs.writeFileSync(path.join(dir, "tools", "server.py"), prelude + patchedSource);
  const text = [
    "id: mcp-toolbox",
    "version: 0.1.0",
    "brief: e2e 夹具：声明一个 MCP 常驻服务，验证「服务操作进工具面并被调用」。",
    "system: >-",
    "  你手上有一个 MCP 工具箱（常驻服务 toolbox），操作有 toolbox.sha256 / toolbox.uuid / toolbox.now /",
    "  toolbox.remember / toolbox.recall。需要摘要、随机标识或当前时间时用它们，不要凭空编造。",
    // 常驻服务缺省 fenced（模块目录只读、私有区可写、断网）：显式声明 run: fenced 钉住这一档。
    "permissions:",
    "  run: fenced",
    "services:",
    "  toolbox:",
    "    adapter: mcp",
    "    command: " + py + " tools/server.py",
    "    desc: e2e 夹具 MCP 服务",
    "    enabled: false",
    "",
  ].join("\n");
  fs.writeFileSync(path.join(dir, "module.yaml"), text);
}

/** 把仓库里三个真模块（harvest=python / render=node / indexer=C++）复制进夹具。
 * 只复制源码与清单，不复制 build/ 与 userdata/（产物与私有状态不入夹具）。 */
function copyRealModules() {
  for (const id of ["harvest", "render", "indexer"]) {
    const from = path.join(PRODUCT_ROOT, "modules", id);
    const to = path.join(FIXTURE, "modules", id);
    if (!fs.existsSync(from)) {
      console.error("[e2e] 找不到真模块：" + path.relative(PRODUCT_ROOT, from));
      return;
    }
    fs.rmSync(to, { recursive: true, force: true });
    fs.cpSync(from, to, {
      recursive: true,
      filter: (src) => {
        const rel = path.relative(from, src);
        if (!rel) return true;
        // 构建产物与模块私有区不入夹具：前者由本脚本现编，后者是跨任务私有状态。
        return !rel.split(path.sep).includes("build") && !rel.split(path.sep).includes("userdata");
      },
    });
  }
  console.log("[e2e] 真模块已复制进夹具：harvest / render / indexer");
}

/** 夹具模块登记安装信任：build.rs 只把仓库 `modules/*` 认作随包模块，
 * 夹具里另有 research / reviewer / summarizer / toolbox / wsprobe / pkgprobe 这类第三方模块，默认进待信任区。
 * 这里按清单里的真实版本逐个登记，e2e 才能像用户点过「信任」一样调用它们；不写死版本，避免清单变化后漂移。 */
function seedModuleTrust() {
  const modules = path.join(FIXTURE, "modules");
  const entries = [];
  for (const name of fs.readdirSync(modules).sort()) {
    const manifest = path.join(modules, name, "module.yaml");
    if (!fs.existsSync(manifest)) continue;
    const text = fs.readFileSync(manifest, "utf8");
    const id = (text.match(/^id:\s*"?'?([^"'\s]+)"?'?\s*$/m) || [])[1];
    const version = (text.match(/^version:\s*"?'?([^"'\s]+)"?'?\s*$/m) || [])[1];
    if (!id || !version) {
      console.error("[e2e] 模块清单缺 id 或 version：" + path.relative(FIXTURE, manifest));
      return false;
    }
    entries.push("  " + id + ": " + JSON.stringify(version));
  }
  if (entries.length === 0) {
    console.error("[e2e] 夹具里没有可登记信任的模块");
    return false;
  }
  const trust = path.join(FIXTURE, "data", ".home", "modules-trust.yaml");
  fs.writeFileSync(trust, ["versions:", ...entries].join("\n") + "\n");
  console.log("[e2e] 已登记夹具模块信任：" + entries.length + " 个（" + path.relative(FIXTURE, trust) + "）");
  return true;
}

/** 构建 indexer（C++17，单文件，零第三方依赖）。返回是否成功。
 * 编译器：优先环境变量 SOLOMNI_CXX，其次 c++ / g++ / clang++（Windows 上项目自带 .tools/mingw64）。
 * 与 modules/indexer/README.md 同一条命令——本机与 CI 编的是同一份源码，链接方式按平台：
 * Windows 走静态（不带编译器也能在别的机器上跑），Unix 走动态（系统自带运行时）。 */
function buildIndexer() {
  const { spawnSync } = require("child_process");
  const src = path.join(FIXTURE, "modules", "indexer", "tools", "src", "indexer.cpp");
  const outDir = path.join(FIXTURE, "modules", "indexer", "build");
  const out = path.join(outDir, process.platform === "win32" ? "indexer.exe" : "indexer");
  fs.mkdirSync(outDir, { recursive: true });
  // 候选编译器：项目自带工具链（本地）→ PATH 上的 g++ / c++ → Windows 上常见的两处安装位置。
  // 顺序即优先级；每个都先打 --version 进日志，再真编——哪个用上了、什么版本，日志里一眼可见。
  const winCandidates = [
    path.join(PRODUCT_ROOT, ".tools", "mingw64", "bin", "g++.exe"),
    "g++",
    "c++",
    path.join("C:", "msys64", "mingw64", "bin", "g++.exe"),
    path.join("C:", "Program Files", "LLVM", "bin", "clang++.exe"),
  ];
  const candidates = process.env.SOLOMNI_CXX
    ? [process.env.SOLOMNI_CXX]
    : (process.platform === "win32" ? winCandidates : ["c++", "g++", "clang++"]);
  const flags = ["-O2", "-std=c++17", "-Wall", "-Wextra"];
  if (process.platform === "win32") flags.push("-static", "-static-libgcc", "-static-libstdc++");
  // stdio: 'inherit'——不抓子进程的管道输出。受限沙箱里 Node 的管道捕获会 EPERM（这是环境边界，
  // 不是编译器的问题），而编译器版本本来就该进日志：直接让它打进同一个流，两件事一起解决。
  for (const cxx of candidates) {
    console.log("[e2e] 试编译器：" + cxx);
    const version = spawnSync(cxx, ["--version"], { stdio: "inherit", timeout: 30000 });
    if (version.error) {
      console.log("[e2e] 试编译器失败：" + cxx + "（" + version.error.message + "）");
      continue;
    }
    if (version.status !== 0) continue;
    const r = spawnSync(cxx, flags.concat([src, "-o", out]), { stdio: "inherit", timeout: 120000 });
    if (r.error) console.log("[e2e] 编译器超时 / 起不来：" + cxx + "（" + r.error.message + "）");
    if (r.status === 0) {
      console.log("[e2e] indexer 就绪：" + path.relative(FIXTURE, out) + "（" + fs.statSync(out).size + " 字节）");
      return true;
    }
  }
  console.error("[e2e] 找不到可用的 C++ 编译器（试过：" + candidates.join("、") + "）——indexer 构建是硬失败，不跳过");
  return false;
}

async function waitReady(url, tries) {
  for (let i = 0; i < tries; i++) {
    try { const r = await fetch(url); if (r.ok) return true; } catch {}
    await sleep(250);
  }
  return false;
}

function stop(child) {
  if (!child || child.exitCode !== null) return;
  try { child.kill(); } catch {}
}

/** 覆盖率收尾：SIGINT 让 web 服务走正常关闭路径（atexit 写 profile），不用 SIGTERM 硬断。 */
async function stopGraceful(child) {
  if (!child || child.exitCode !== null) return;
  try { child.kill("SIGINT"); } catch {}
  for (let i = 0; i < 50 && child.exitCode === null; i++) await sleep(100);
  if (child.exitCode === null) {
    try { child.kill(); } catch {}
  }
}

/** 视图盘回收（仅 Windows）：核心在收尾总被硬杀（Windows 上 kill 即 TerminateProcess，控制台清理钩子
 * 不跑），盘符映射与 data/state/view-drive.json 登记必然留下。产品的 --fence-clean 现在也清扫视图盘，
 * 这里仍先自己收一遍：只按「映射目标 == 夹具根」精确回收（不判归属活性——那是产品登记清扫的事），
 * 指向其它根的盘符（别的实例的视图盘）一律不碰，残留直接判 e2e 失败。
 * 返回是否收干净（false = 有残留，改判 e2e）。 */
function reclaimFixtureViewDrive() {
  if (process.platform !== "win32") return true;
  const { spawnSync } = require("child_process");
  const norm = (p) => path.win32.normalize(String(p)).replace(/[\\/]+$/, "").toLowerCase();
  const fixtureTarget = norm(FIXTURE);
  // subst 枚举行形如 "Z:\: => D:\...\root"；只认这个形状，别的行不猜。
  const list = () => {
    const r = spawnSync("subst", [], { encoding: "utf8", timeout: 10000 });
    if (r.error || r.status !== 0) return null;
    const out = [];
    for (const line of (r.stdout || "").split(/\r?\n/)) {
      const m = line.match(/^([A-Za-z]):\\:\s*=>\s*(.+)$/);
      if (m) out.push({ letter: m[1].toUpperCase() + ":", target: m[2].trim() });
    }
    return out;
  };
  const mine = (maps) => maps.filter((m) => norm(m.target) === fixtureTarget);
  const before = list();
  if (!before) {
    console.error("[e2e] 视图盘回收：subst 枚举失败，无法确认盘符状态");
    return false;
  }
  for (const m of mine(before)) {
    const r = spawnSync("subst", [m.letter, "/d"], { encoding: "utf8", timeout: 10000 });
    if (r.error || r.status !== 0) {
      const why = ((r.stderr || r.stdout || "").trim() || (r.error && r.error.message) || "退出码 " + r.status);
      console.error("[e2e] 视图盘回收：撤 " + m.letter + " 失败：" + why);
    }
  }
  const after = list();
  const remaining = after ? mine(after) : mine(before);
  // 登记只删映射已撤掉的条目；撤不掉的留着，让下次启动清扫还有证据可循。
  const record = path.join(FIXTURE, "data", "state", "view-drive.json");
  try {
    // 记录文件是对象 {reserved, entries:[{letter,...}]}（src/units/business/viewdrive/detail/view_drive/windows.rs 的 Record）。
    // 以前把 JSON 整份当数组调 filter：类型不对报 "entries.filter is not a function"，登记永远清不掉（错误还被吞了）。
    const parsed = JSON.parse(fs.readFileSync(record, "utf8"));
    const entries = Array.isArray(parsed && parsed.entries) ? parsed.entries : [];
    const kept = entries.filter((e) => remaining.some((m) => m.letter === String(e.letter).toUpperCase()));
    if (kept.length === 0) fs.rmSync(record, { force: true });
    else fs.writeFileSync(record, JSON.stringify(Object.assign({}, parsed, { entries: kept }), null, 2) + "\n");
  } catch (e) {
    if (e.code !== "ENOENT") console.error("[e2e] 视图盘登记清理失败：" + e.message);
  }
  if (remaining.length > 0) {
    console.error("[e2e] 视图盘回收不干净：" + remaining.map((m) => m.letter).join("、") + " 仍指向夹具根");
    return false;
  }
  const removed = mine(before).map((m) => m.letter);
  console.log("[e2e] 视图盘回收：" + (removed.length ? "撤掉 " + removed.join("、") + "，登记已清" : "无残留"));
  return true;
}

/** 围栏台账（ACL 预授）里有多少条：一次性命令不该动它，跑前跑后必须相等。
 *  非 Windows 没有这份机器级台账，返回 null 表示"不比对"。 */
function fenceLedgerCount() {
  if (process.platform !== "win32") return null;
  const { spawnSync } = require("child_process");
  const r = spawnSync(BIN, ["--root", FIXTURE, "--fence-ledger"], {
    cwd: PRODUCT_ROOT,
    encoding: "utf8",
    timeout: 60000,
  });
  if (r.status !== 0) {
    console.error("[e2e] --fence-ledger 退出码 " + r.status + "：" + ((r.stderr || "").trim()));
    return null;
  }
  try {
    const view = JSON.parse((r.stdout || "").trim());
    return Array.isArray(view.entries) ? view.entries.length : null;
  } catch (e) {
    console.error("[e2e] --fence-ledger 的 stdout 不是 JSON：" + e.message);
    return null;
  }
}

/** 一次性命令的 stdout 契约：--json 的转录相命令只写结果，启动期诊断一律走 stderr。
 *  同一次运行还要证明它**不装常驻运行时**：不占视图盘（data/state/view-drive.json 不出现）、
 *  不拉常驻服务、不碰围栏（ACL 台账条数不变）。夹具根已授权，所以这里不注入任何降级覆盖——
 *  一次性命令本来就不该被围栏授权拦住。 */
function oneShotJsonIsPipeable() {
  const { spawnSync } = require("child_process");
  const env = Object.assign({}, process.env);
  delete env.SOLOMNI_FENCE_WRITE;
  const driveRecord = path.join(FIXTURE, "data", "state", "view-drive.json");
  fs.rmSync(driveRecord, { force: true });
  const ledgerBefore = fenceLedgerCount();
  const r = spawnSync(BIN, ["--root", FIXTURE, "--json", "module", "list"], {
    cwd: PRODUCT_ROOT,
    encoding: "utf8",
    timeout: 120000,
    env,
  });
  const out = (r.stdout || "").trim();
  const first = out.split(/\r?\n/, 1)[0] || "";
  if (r.status !== 0) {
    console.error("[e2e] --json modules 退出码 " + r.status + "（stdout 首行：" + first + "）");
    return false;
  }
  let got = null;
  try {
    got = JSON.parse(out);
  } catch (e) {
    console.error("[e2e] --json modules 的 stdout 不是纯 JSON（首行：" + first + "）：" + e.message);
    return false;
  }
  if (!Array.isArray(got.modules) || got.modules.length === 0) {
    console.error("[e2e] --json modules 没给出模块清单");
    return false;
  }
  // 夹具模块必须逐个扫得到：清单写坏（YAML 不合法、权限声明越词表）只会让旅程在别处红，
  // 这里如实挡住并点名——旅程用的就是这一份扫描结果。
  if (Array.isArray(got.rejected) && got.rejected.length) {
    console.error("[e2e] 夹具模块被扫描拒收：" + got.rejected.join("；"));
    return false;
  }
  const err = r.stderr || "";
  for (const mark of ["已写权限", "[常驻服务] 已拉起"]) {
    if (err.includes(mark)) {
      console.error("[e2e] 一次性命令装上了常驻运行时（stderr 出现「" + mark + "」）：" + err.trim());
      return false;
    }
  }
  if (fs.existsSync(driveRecord)) {
    console.error("[e2e] 一次性命令占了视图盘：data/state/view-drive.json 不该出现");
    return false;
  }
  const ledgerAfter = fenceLedgerCount();
  if (ledgerBefore !== null && ledgerAfter !== null && ledgerAfter !== ledgerBefore) {
    console.error("[e2e] 一次性命令动了围栏台账：" + ledgerBefore + " 条 → " + ledgerAfter + " 条");
    return false;
  }
  console.log("[e2e] --json modules 的 stdout 是纯 JSON（" + got.modules.length + " 个模块）：管道可用；未装常驻运行时");
  return true;
}

/** 未授权根不再是启动门：启动照常，只有「本机围栏」这个执行环境在创建会话时被拒，并给出去路。
 *  只有 Windows 有 ACL 这一步（HAS_EXTERNAL_ACL_STEP），其它平台没有可断言的行为。
 *  做法是临时把夹具的 settings.yaml 挪走（夹具根就是"万事齐备、只是没授权"的样子），跑完原样放回。
 *  不用空目录：装配要读 agents/ prompts/ 等产品数据，空根会先在装配阶段失败，验不到策略拒绝。 */
function unauthorizedRootMakesTheFencedPolicyUnavailable() {
  if (process.platform !== "win32") {
    console.log("[e2e] 未授权根：本平台没有 ACL 一步，跳过");
    return true;
  }
  const { spawnSync } = require("child_process");
  const settings = path.join(FIXTURE, "data", ".home", "settings.yaml");
  const keep = fs.existsSync(settings) ? fs.readFileSync(settings) : null;
  const env = Object.assign({}, process.env);
  delete env.SOLOMNI_FENCE_WRITE;
  fs.rmSync(settings, { force: true });
  try {
    // 进会话的命令不再被启动门拦；它在创建会话时按策略能力拒绝本机围栏，并说清缺什么、怎么补。
    // 用 proxy：它不要求先登记 agent，创建路径同样过 machine_refusal；错误按 --json 的出口在 stdout。
    const r = spawnSync(BIN, ["--root", FIXTURE, "--sandbox", "host", "--json", "session", "create", "--agent", "proxy"], {
      cwd: PRODUCT_ROOT,
      encoding: "utf8",
      timeout: 120000,
      input: "",
      env,
    });
    const err = (r.stdout || "") + (r.stderr || "");
    if (r.status === 0) {
      console.error("[e2e] 未授权根上不该能建本机围栏会话：应被策略拒绝，实际退出 0");
      return false;
    }
    const wants = [
      "这侧执行环境现在不可用",
      "文件系统围栏",
      "sandbox.machine.windows.write_acl",
      "write_acl: true",
    ];
    for (const want of wants) {
      if (!err.includes(want)) {
        console.error("[e2e] 策略拒绝里缺了「" + want + "」：" + err.trim());
        return false;
      }
    }
    // 同一个未授权根上的转录相命令照常：退出 0，stdout 只有 JSON。
    const q = spawnSync(BIN, ["--root", FIXTURE, "--json", "module", "list"], {
      cwd: PRODUCT_ROOT,
      encoding: "utf8",
      timeout: 120000,
      env,
    });
    if (q.status !== 0) {
      console.error("[e2e] 未授权根上的 --json modules 不该失败（退出码 " + q.status + "）：" + ((q.stderr || "").trim()));
      return false;
    }
    try {
      JSON.parse((q.stdout || "").trim());
    } catch (e) {
      console.error("[e2e] 未授权根上的 --json modules 的 stdout 不是纯 JSON：" + e.message);
      return false;
    }
    console.log("[e2e] 未授权根：启动不设门，本机围栏策略在创建时拒绝并给出去路");
    return true;
  } finally {
    if (keep !== null) fs.writeFileSync(settings, keep);
    else fs.rmSync(settings, { force: true });
  }
}

/** 启动器的参数拼装：它给二进制塞的只能是旗语——位置参数在命令表里是命令词，
 *  多塞一个 "." 就会被当成命令名（"未知命令或模块 ."），产品起不来。
 *  这里真跑一次 `node start.js --version`：拿到版本行且没有"未知命令"才算过。 */
function launcherBootsWithItsOwnArgv() {
  const { spawnSync } = require("child_process");
  const r = spawnSync(process.execPath, [path.join(PRODUCT_ROOT, "start.js"), "--version"], {
    cwd: PRODUCT_ROOT,
    encoding: "utf8",
    timeout: 300000,
  });
  const out = ((r.stdout || "") + (r.stderr || "")).trim();
  if (r.status !== 0) {
    console.error("[e2e] node start.js --version 退出码 " + r.status + "（末尾：" + out.split(/\r?\n/).slice(-2).join(" / ") + "）");
    return false;
  }
  if (out.includes("未知命令或模块")) {
    console.error("[e2e] 启动器把位置参数传给了产品（" + out.split(/\r?\n/).slice(-1)[0] + "）");
    return false;
  }
  if (!/solomni \d+\.\d+\.\d+/.test(out)) {
    console.error("[e2e] node start.js --version 没给出版本行（末尾：" + out.split(/\r?\n/).slice(-2).join(" / ") + "）");
    return false;
  }
  console.log("[e2e] 启动器只传旗语：node start.js --version 拿到版本行");
  return true;
}

async function main() {
  if (!fs.existsSync(BIN)) {
    console.error("[e2e] 找不到二进制（" + path.relative(PRODUCT_ROOT, BIN) + "）：先 cargo build");
    return 1;
  }
  // 提示词册与工具总表都是产品的一部分，必须用当前那份（夹具里不放副本，否则必然过期）。
  // **先清空再整份复制**：cpSync 是合并语义，产品里删掉 / 改名的文件会留在夹具里，
  // 册子按顶层键合并时就会撞出"键在两个文件里重复"这类假失败。
  const copyProductDir = (name) => {
    const to = path.join(FIXTURE, name);
    fs.rmSync(to, { recursive: true, force: true });
    fs.cpSync(path.join(PRODUCT_ROOT, name), to, { recursive: true, force: true });
  };
  copyProductDir("prompts");
  copyProductDir("agents");
  // 夹具根也要看得到**项目内工具链**：否则产品按宿主 PATH 找解释器，围栏里跑不到（宿主装在用户目录时）。
  linkFixtureToolchains();
  // 工具命令行按平台生成：Linux / macOS 上解释器通常叫 python3，Windows 上叫 python（写死一个必然在另一个平台挂）。
  const py = interpreter();
  writeToolbox(py);
  writeWsProbe(py);
  writeMcpModule(py);
  // 数据根整块是运行期状态（会话、日志、登记处、台账、运行包）：每次从零重建，夹具的源不混进真跑出来的盘面。
  // 先摘掉 data/.vm 的链接（链接只删链本身），否则整块删会顺着 junction 删到仓库那份缓存。
  dropFixtureVm();
  fs.rmSync(path.join(FIXTURE, "data"), { recursive: true, force: true });
  // 运行包是产品数据（安装根下的 data/runtimes）：夹具里那份（root/runtimes）是源，每次复制进去。
  fs.cpSync(path.join(FIXTURE, "runtimes"), path.join(FIXTURE, "data", "runtimes"), {
    recursive: true,
  });
  // 登记处归零：驱动每次用 API 重新登记，否则上一次的结论会漏进这一次
  // （例如原生探测把 tools 写回 native，后面的信封场景就全变了）。
  const home = path.join(FIXTURE, "data", ".home");
  fs.mkdirSync(home, { recursive: true });
  // 虚拟机档真机验收：夹具根也要看得到**真虚拟根**——仓库的 .vm 挂进夹具（真机跑完删掉，别把 3GB 缓存留在夹具里）。
  // Windows 用 junction（不需要管理员/开发者模式）；其它平台用目录符号链接。
  const vmLink = path.join(FIXTURE, "data", ".vm");
  if (process.env.SOLOMNI_VM_LIVE === "1" || process.env.SOLOMNI_VM_QEMU) {
    fs.symlinkSync(
      path.join(PRODUCT_ROOT, "data", ".vm"),
      vmLink,
      process.platform === "win32" ? "junction" : "dir"
    );
    console.log("[e2e] 夹具 data/.vm → 仓库 data/.vm（真机跑用）");
  }
  // 夹具的 settings.yaml 只留机器级授权：执行环境是创建会话时选的，没有全局策略可写。
  // 驱动后面只改 streaming 这类字段，部分更新会保留这份设置，所以它必须是合法组合。
  const settingsLines = ["sandbox:", "  machine:", "    windows:", "      write_acl: true"];
  // QEMU 路径由环境变量给（机器相关，不写进仓库），起服务前落进 settings.yaml。
  const vmQemu = process.env.SOLOMNI_VM_QEMU || "";
  const vmVirtiofsd = process.env.SOLOMNI_VM_VIRTIOFSD || "";
  if (vmQemu) settingsLines.push("qemu_path: " + JSON.stringify(vmQemu));
  if (vmVirtiofsd) settingsLines.push("virtiofsd_path: " + JSON.stringify(vmVirtiofsd));
  fs.writeFileSync(path.join(home, "settings.yaml"), settingsLines.join("\n") + "\n");
  if (vmQemu) console.log("[e2e] 已登记 qemu_path：" + vmQemu);
  if (vmVirtiofsd) console.log("[e2e] 已登记 virtiofsd_path：" + vmVirtiofsd);

  // 三个真模块（python / node / C++）按需复制进夹具：**每次跑都从仓库源码重新复制**，
  // 所以不存在"副本与真模块漂移"（副本是生成的，不是入库的第二个真相）。
  // 为什么复制而不是指过去：夹具根要有自己的模块目录（夹具模块与真模块共存），
  // 而且工具产物（编译出来的 indexer）应该落在夹具里，不污染仓库。
  copyRealModules();
  if (!seedModuleTrust()) {
    return 1;
  }
  // indexer 是编译出来的：真工具链路要用它，所以这里**必须**构建成功（硬失败，不 env-skip）。
  // 与 modules/indexer/README.md 同一条命令；编译器版本打进日志，出问题时本地复现方便。
  if (!buildIndexer()) {
    return 1;
  }
  // 一次性命令也要能被脚本消费：stdout 只有 JSON，启动期诊断全在 stderr。
  if (!oneShotJsonIsPipeable()) {
    return 1;
  }
  // 未授权根不再拦启动：只有本机围栏策略在创建时被拒，并说清缺什么、怎么补。
  if (!unauthorizedRootMakesTheFencedPolicyUnavailable()) {
    return 1;
  }
  // 启动器（start.js / start.bat / start.sh 的共同入口）也要真跑一次：它是用户唯一的那条路。
  if (!launcherBootsWithItsOwnArgv()) {
    return 1;
  }

  // 假供应商端口按当前进程号取：本机可能残留上一次跑掉的进程占着固定端口，
  // 那样新进程起不来（EADDRINUSE），而驱动仍会打到旧的那个——症状是断言莫名其妙地按陈旧状态走。
  const mockPort = 8397 + (process.pid % 200);
  const mock = spawn(process.execPath, [path.join(HERE, "mock.js")], {
    cwd: HERE,
    stdio: "inherit",
    env: Object.assign({}, process.env, { E2E_MOCK_PORT: String(mockPort) }),
  });
  // 等它真的起来（连不上就一直等，等到超时再如实报错——不靠 sleep 猜）。
  if (!(await waitReady("http://127.0.0.1:" + mockPort + "/models", 60))) {
    console.error("[e2e] 假供应商没起来（端口 " + mockPort + "）：可能有残留进程占着端口");
    stop(mock);
    return 1;
  }
  // 安全模式下的 e2e 不写本机权限项：宿主解释器按"无围栏"跑；
  // 真机围栏验收（--fence-live）才保留写入，并要求项目内工具链。
  const fenceWrite = process.env.SOLOMNI_FENCE_LIVE === "1" ? "1" : "0";
  // 端口预检：上一次跑掉的进程若还占着 3099，新服务起不来，而驱动会**打到旧的那个**——
  // 断言按陈旧二进制/陈旧夹具走，报出来的却像产品回归。这种情况必须当场说清，不猜。
  if (await waitReady("http://127.0.0.1:" + PORT_SRV + "/api/state", 2)) {
    console.error("[e2e] 端口 " + PORT_SRV + " 已被占用（多半是上一次跑掉的进程）：先结束它再跑");
    stop(mock);
    return 1;
  }
  const srv = spawn(BIN, ["--web", "--port", String(PORT_SRV), "--root", FIXTURE], {
    cwd: PRODUCT_ROOT,
    stdio: "inherit",
    env: Object.assign({}, process.env, {
      SOLOMNI_FENCE_WRITE: fenceWrite,
    }),
  });
  // 结果标记在 finally 的清理全部成功后才打印：回收失败会改判失败，不能同时留下“跳过/成功”的标记。
  let marker = "";
  try {
    const ready = await waitReady("http://127.0.0.1:" + PORT_SRV + "/api/state", 60);
    if (!ready) {
      console.error("[e2e] 服务端没起来（端口 " + PORT_SRV + "）");
      return 1;
    }
    // 浏览器 E2E 复用同一套夹具 / 假供应商 / 端口，只把驱动换成浏览器旅程。
    const driverFile = process.env.E2E_DRIVER || "driver.js";
    const driver = spawn(process.execPath, [path.join(HERE, driverFile)], {
      cwd: HERE,
      stdio: "inherit",
      env: Object.assign({}, process.env, {
        E2E_BASE: "http://127.0.0.1:" + PORT_SRV,
        E2E_MOCK_BASE: "http://127.0.0.1:" + mockPort,
        // 这次是安全模式还是真机围栏：严格围栏的场景（容器 shell）只有真机围栏才跑得动。
        E2E_FENCE_LIVE: fenceWrite,
        // 驱动最后要强杀核心来验父死子亡：pid 由它自己拿到，不靠驱动去猜。
        E2E_SRV_PID: String(srv.pid),
      }),
    });
    // 驱动自身也有请求上限，但这里再加一道硬闸：driver 不退出时不能把整个 job 拖到 30 分钟超时。
    const code = await new Promise((resolve) => {
      const timer = setTimeout(() => {
        console.log("[e2e] 驱动超过 24 分钟没有退出：强制结束");
        stop(driver);
        resolve(1);
      }, 24 * 60 * 1000);
      driver.on("exit", (c) => {
        clearTimeout(timer);
        resolve(c === null ? 1 : c);
      });
    });
    if (code === 20) {
      // 驱动整段因环境跳过（如本机没有围栏）：不是成功，也不能输出 E2E-OK。
      marker = "E2E-SKIP";
      return 0;
    }
    if (code !== 0) {
      console.log("E2E-FAILED（驱动退出码 " + code + "）");
      return code;
    }
    marker = "E2E-OK";
    return 0;
  } finally {
    stop(mock);
    if (process.env.E2E_COVERAGE === "1") await stopGraceful(srv);
    else stop(srv);
    await sleep(300);
    // 夹具的 .vm 是软链（真机跑才建）：收尾只删链本身，仓库那份不动。
    dropFixtureVm();
    // 视图盘回收排在围栏回收前：两项都必定执行，失败各自改判，不互相跳过。
    const viewClean = reclaimFixtureViewDrive();
    // 收尾回收：这次真机跑（--fence-live）写过目录 ACL、建过容器 profile，必须按台账撤干净，
    // 再按名字前缀扫掉整族遗留 profile。CI 机器是一次性的，但本地跑同样不许留痕。
    // 回收失败要改判 e2e：留下没人管的痕迹和断言失败同样是失败——真机残留过一条只有
    // SYNCHRONIZE 的 (OI)(CI) ACE，整棵 tests/ 子树因此对受限进程不可读。
    const cleaned = require("child_process").spawnSync(BIN, ["--fence-clean", "--root", FIXTURE], {
      cwd: PRODUCT_ROOT,
      encoding: "utf8",
      timeout: 120000,
    });
    const say = ((cleaned.stdout || "") + (cleaned.stderr || "")).trim().replace(/\r?\n/g, " | ");
    console.log("[e2e] 围栏回收（退出码 " + cleaned.status + "）：" + say);
    if (cleaned.status !== 0) {
      console.error("E2E-FAILED（围栏回收未完成：本机留下了没人管的痕迹）");
      return 1;
    }
    if (!viewClean) {
      console.error("E2E-FAILED（视图盘回收未完成：本机留下了没人管的盘符映射）");
      return 1;
    }
    if (marker) console.log(marker);
  }
}

main().then((code) => process.exit(code));
