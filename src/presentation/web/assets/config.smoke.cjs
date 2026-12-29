/* 前端配置视图冒烟测试（桩 DOM + 桩 fetch）：跑会话列表的「打开 / 编辑」与配置面板。
 * 用法：node src/presentation/web/assets/config.smoke.cjs   （输出 CONFIG-SMOKE-OK / CONFIG-SMOKE-FAIL）
 * 与 app.smoke.cjs 同一套写法的独立文件；同目录的 smoke.cjs 跑手会自动带上本文件。
 * 覆盖：条目三按钮（打开 / 编辑 / 删除）与「点条目不进会话」、正在生成中的编辑禁用与理由、
 *      冻结（started=true）与未冻结两种配置、档位 radio 切换与虚拟根选择器显隐、运行能力六项事实的中文呈现、
 *      只有多版本能力才出现定版选择、保存成功与失败（失败显示后端 error 原文）、提交体形状、
 *      「重新扫描」重新 GET 并重绘、点「打开」真的进入会话视图。
 * 为什么需要：前端是 no-build 原生 JS，这些交互只有跑起来才发现引用错误与文案缺失。
 */
const fs = require("fs");
const path = require("path");
const vm = require("vm");
const checks = [];
const loadErrors = [];
const alerts = [];

/* ---------- 桩 DOM：只用前端真正用到的 API ---------- */
class N {
  constructor(tag) {
    this.tag = tag; this.children = []; this.textContent = ""; this.className = "";
    this.dataset = {}; this._h = {}; this.value = ""; this.checked = false; this._html = "";
    this.style = {};
  }
  appendChild(c) { if (c) c.parentNode = this; this.children.push(c); return c; }
  removeChild(c) { const i = this.children.indexOf(c); if (i >= 0) this.children.splice(i, 1); if (c) c.parentNode = null; return c; }
  contains(n) { return this.children.indexOf(n) >= 0; }
  getBoundingClientRect() { return { left: 0, top: 0, right: 0, bottom: 0 }; }
  addEventListener(t, f) { (this._h[t] = this._h[t] || []).push(f); }
  querySelector() { return new N("div"); }
  querySelectorAll() { return []; }
  get classList() {
    const self = this;
    return {
      add(c) { if (!self.className.split(" ").includes(c)) self.className = (self.className + " " + c).trim(); },
      remove(c) { self.className = self.className.split(" ").filter((x) => x !== c).join(" "); },
      contains(c) { return self.className.split(" ").includes(c); },
      toggle(c, force) {
        const has = self.className.split(" ").includes(c);
        const want = force === undefined ? !has : !!force;
        if (want) this.add(c); else this.remove(c);
        return want;
      },
    };
  }
  set innerHTML(v) { this.children = []; this._html = v; }
  get innerHTML() { return this._html; }
  focus() {} setAttribute() {} getAttribute() { return null; }
}
const reg = new Map(); // 选择器 -> 同一个节点（前端靠 $ 复用容器）
const document = {
  querySelector(s) { if (!reg.has(s)) reg.set(s, new N("div")); return reg.get(s); },
  createElement(t) { return new N(t); },
  addEventListener() {},
};

/* ---------- 节点查找小工具 ---------- */
function walk(n, out) { out.push(n); for (const c of n.children) walk(c, out); return out; }
function allText(n) { return walk(n, []).map((x) => (x.textContent == null ? "" : String(x.textContent))).join("\n"); }
function findByClass(n, cls) { return walk(n, []).filter((x) => String(x.className).split(" ").indexOf(cls) >= 0); }
function findButton(n, label) { return walk(n, []).find((x) => x.tag === "button" && x.textContent === label); }
/** 字段是否可见：先找到它的 wf-label，再上溯到 wf-field；任一祖先带 hidden 就不算可见。 */
function fieldShown(root, label) {
  const lab = walk(root, []).find((n) => String(n.className).split(" ").indexOf("wf-label") >= 0 && allText(n).indexOf(label) >= 0);
  let p = lab, field = null;
  while (p) {
    const cs = String(p.className).split(" ");
    if (cs.indexOf("hidden") >= 0) return false;
    if (cs.indexOf("wf-field") >= 0) field = p;
    p = p.parentNode;
  }
  return !!field;
}
/** 向导里新建一个带指定模块（默认第一个）的临时 agent：+ 新建 → + 添加模块 → 勾选 → 确定 → 加入。 */
function addTempAgentWithModule(root) {
  const find = (pred) => walk(root, []).find(pred);
  const addAgent = find((n) => n.tag === "button" && n.textContent === "+ 新建临时 agent");
  if (!addAgent) return "没有「+ 新建临时 agent」";
  addAgent.onclick();
  const chara = find((n) => n.tag === "textarea" && String(n.placeholder).indexOf("人设") >= 0);
  if (chara) {
    chara.value = "测试人设";
    (chara._h.input || []).forEach((f) => f());
  }
  const addMod = find((n) => n.tag === "button" && n.textContent === "+ 添加模块");
  if (!addMod) return "没有「+ 添加模块」";
  addMod.onclick();
  const idNode = find((n) => String(n.className) === "mod-tile-id" && String(n.textContent) === "research");
  let tile = idNode;
  while (tile && String(tile.className).split(" ").indexOf("mod-tile") < 0) tile = tile.parentNode;
  if (!tile) return "模块选择器里没有 research 卡片";
  tile.onclick();
  const ok = find((n) => n.tag === "button" && n.textContent === "确定");
  if (!ok) return "模块选择器没有「确定」";
  ok.onclick();
  const addTool = find((n) => n.tag === "button" && n.textContent === "+ 添加系统工具");
  if (!addTool) return "没有「+ 添加系统工具」";
  addTool.onclick();
  const tIdNode = find((n) => String(n.className) === "mod-tile-id" && String(n.textContent) === "shell");
  let tTile = tIdNode;
  while (tTile && String(tTile.className).split(" ").indexOf("mod-tile") < 0) tTile = tTile.parentNode;
  if (!tTile) return "系统工具选择器里没有 shell 卡片";
  tTile.onclick();
  const toolOk = find((n) => n.tag === "button" && n.textContent === "确定");
  if (!toolOk) return "系统工具选择器没有「确定」";
  toolOk.onclick();
  const join = find((n) => n.tag === "button" && n.textContent === "加入本次（临时）");
  if (!join) return "agent 弹层没有「加入本次（临时）」";
  join.onclick();
  return "";
}
/** 执行环境的参数下拉（虚拟根）：候选值由后端把取值域解析出来，这里按值找，不按字段名碰运气。 */
function sandboxSelect(n) {
  return walk(n, []).find((x) => x.tag === "select" && (x.children || []).some((o) => String(o.value) === "debian-13"));
}
/** 补齐入口：文案带策略名（「补齐依赖…（客机）」），按前缀找。 */
function findSetupBtn(n) {
  return walk(n, []).find((x) => x.tag === "button" && String(x.textContent).indexOf("补齐依赖…") === 0);
}
function check(name, cond, extra) {
  checks.push((cond ? "PASS " : "FAIL ") + name + (cond ? "" : "  <<< " + (extra === undefined ? "" : extra)));
}

/* ---------- 固定夹具：与 /api/sessions/{sid}/config 的 JSON 形状同形 ---------- */
/* 路径用中性书写形式（斜杠 + 无盘符），只验呈现，不代表任何机器路径。 */
const GUESTS = [
  { guest: "debian-13", label: "debian-13-genericcloud-amd64", os: "linux", arch: "amd64", ready: true, missing: [], install: "data/.vm/guest/debian-13", runtimes: ["python"] },
  { guest: "debian-12", label: "debian-12-genericcloud-amd64", os: "linux", arch: "amd64", ready: false, missing: ["vm.guest.debian-13"], install: "data/.vm/guest/debian-12" },
];
/** 一组策略视图：本机恒可选；客机的可用性 / 逐项前置由参数给（呈现层只照抄）。 */
const POLICY_HOST = {
  decl: { id: "host", name: "本机", hint: "直接在本机跑（不套客机）", capabilities: ["fenced", "net_off", "net_public"], params: null },
  needs: [], available: true, refusal: "", fixable: false,
};
function policyVm(available, needs, guestValues) {
  return {
    decl: {
      id: "vm", name: "客机", hint: "在虚拟机里跑（镜像与运行包按 guest 走）", capabilities: ["fenced", "net_off", "net_public", "vm_guest"],
      params: { guest: { type: "string", required: true, non_empty: true, desc: "虚拟根名", values: guestValues } },
      choices: { guest: "guests" },
    },
    needs: needs || [], available: !!available,
    refusal: available ? "" : "虚拟机档现在不可用（没有找到 qemu-system-x86_64（按PATH找过））",
    // 能不能补 = 这个策略有没有登记补齐器（与此刻可不可用无关）：客机有，所以恒 true。
    fixable: true,
  };
}
const POLICY_NONE = {
  decl: { id: "none", name: "无沙箱", hint: "直接在本机跑，不装文件、网络与进程围栏", capabilities: [], params: null,
    desc: "无沙箱会以本进程权限直接运行，能读写本机任意文件；不能用版本控制。" },
  needs: [], available: true, refusal: "", fixable: false,
};
const VM_NEEDS_STUCK = [
  { id: "hypervisor", label: "虚拟机监视器", met: false, detail: "本机虚拟机监视器不可用（要启用「虚拟机平台」组件）", fix: { kind: "host_setting", summary: "启用「虚拟机平台」组件，然后重启", deps: [], consent: false } },
  { id: "guest", label: "guest 后端验收", met: false, detail: "guest 本体尚未接入（工具进程仍在宿主上跑，没有真正的 guest）", fix: { kind: "none", summary: "等产品的 guest 接入", deps: [], consent: false } },
  { id: "qemu", label: "QEMU", met: false, detail: "没有找到 qemu-system-x86_64.exe（按PATH找过）", fix: { kind: "download", summary: "在创建向导或配置界面点「补齐依赖…」把它下载进项目内；也可自行安装 QEMU 并放进 PATH", deps: ["vm.qemu.windows"], consent: true } },
  { id: "base", label: "虚拟根", met: false, detail: "没有选定虚拟根", fix: { kind: "download", summary: "在创建向导或配置界面点「补齐依赖…」把虚拟根装进项目内", deps: ["vm.guest.debian-13"], consent: true } },
];
const CFG = {
  sid: "w", agent: "standard", started: true,
  agents: [{ name: "调研员", modules: ["research"], model: "m1", chara: "会话快照人设" }],
  sandbox: { policy: "vm", params: { guest: "debian-13" }, pins: { python: "3.12", ruby: "3.2" } },
  choices: { default: "host", policies: [POLICY_HOST, policyVm(true, [], ["debian-13", "debian-12"])], guests: GUESTS, capabilities: {} },
  net: true,
  permission: {
    profile: "offline", label: "离线", summary: "",
    shared: { read: "all", write: ["docs"], deny: [] },
    narrowed: false, parent_profile: null,
    profiles: [
      { id: "offline", label: "离线", summary: "" },
      { id: "online", label: "联网", summary: "" },
    ],
  },
  context_docs: ["CLAUDE.md", "AGENTS.md"],
  thinking: { level: null, default_level: "high", label: "high", options: [{ id: "high", label: "high" }], note: "" },
  sandbox_ready: true, sandbox_missing: [],
  runtime: {
    side: "guest",
    declared: { research: ["python"] },
    available: { python: ["3.11", "3.12"], node: ["20.11.0"] },
    missing: { research: ["python"] },
    diagnoses: [
      { Ambiguous: { capability: "python", versions: ["3.11", "3.12"] } },
      { Missing: { module: "research", capability: "python" } },
      { UnknownPin: { capability: "ruby", version: "3.2" } },
      { Conflict: { path: "opt/rt/bin", a: "p1", b: "p2" } },
    ],
    rejected: ["broken-mod：缺 module.yaml"],
    rejected_packages: ["runtimes/bad：manifest 非法"],
  },
  runtimes_dir: "/runtimes",
};
const RAW = { // 还没开过的协作会话：名字可改、本机档
  sid: "raw", agent: "proxy", started: false,
  agents: [{ name: "x", modules: ["research"], model: "" }, { name: "y", modules: ["research"], model: "m2" }],
  sandbox: { policy: "host", params: {}, pins: {} },
  // 这台机器**不具备**客机策略的前置条件：界面必须禁用客机并给出后端原话（本机不受影响）。
  choices: { default: "host", policies: [POLICY_HOST, policyVm(false, VM_NEEDS_STUCK, [])], guests: [], capabilities: {} },
  permission: { profile: "offline", label: "离线", summary: "", shared: { read: "all", write: "all", deny: [] }, narrowed: false, parent_profile: null, profiles: [] },
  sandbox_ready: true, sandbox_missing: [],
  runtime: { side: "host", declared: {}, available: {}, missing: {}, diagnoses: [], rejected: [], rejected_packages: [] },
  runtimes_dir: "/runtimes",
};
const calls = [];
let setupPolls = 0;
let setupStarted = false;
let tiersVmAvailable = false; // 先在"虚拟机档不可用"的一侧验补齐入口，再切到可用侧验创建忙碌态
let tiersGuestReady = true; // 机器前置齐时，虚拟根是否装齐是另一条事实（决定虚拟根下方的补齐入口）
const jsonRes = (v, ok, status) => ({ ok: ok !== false, status: status || 200, json: async () => v });
const sandbox = {
  document,
  // 原生弹窗是红线：换自研弹窗之后，这里被调用一次就算失败。
  alert: (m) => alerts.push(m),
  confirm: (m) => { alerts.push(m); return true; },
  console, JSON, Promise, Map, Set, Error, Object, Array, String, Number, Boolean, Math, Date,
  setTimeout, clearTimeout,
  fetch: async (url, opts) => {
    calls.push({ url: String(url), method: (opts && opts.method) || "GET", body: opts && opts.body });
    if (url === "/api/state") {
      return jsonRes({
        modules: [{ id: "research", brief: "调研" }, { id: "db", brief: "数据库" }],
        providers: [], models: [{ id: "m1", name: "模型一" }, { id: "m2", name: "模型二" }],
        core: "m1", rejected: [],
        agent_tools: [
          { id: "shell", group: "shell", brief: "执行命令" },
          { id: "filetools_read", group: "filetools", brief: "读取文件" },
        ],
        settings: { streaming: true, show_reasoning: true },
        agents: [
          { name: "standard", note: "标准工作 agent（默认）。", builtin: true },
          { name: "proxy", note: "带会话工具的核心代理。", builtin: true },
        ],
        // 工作区是一等实体：共享区与版本库归它；是否独立工作树由会话自己选。
        workspaces: [
          { id: "ws-versioned", name: "ws-versioned", root: null, created_at: 1, trees: [] },
          { id: "ws-plain", name: "ws-plain", root: null, created_at: 2, trees: [] },
        ],
        sessions: [],
        history: [
          { name: "w", agent: "standard", ts: 1, done: true },
          { name: "busy-one", agent: "proxy", ts: 2, done: false },
        ],
      });
    }
    if (String(url).indexOf("/api/events") === 0) throw new Error("poll-not-stubbed"); // 轮询不参与本冒烟
    // 依赖补齐：起作业前 = 缺一条；起作业后前两次长轮询还在跑，之后就结束（pending 清空）。
    if (/^\/api\/setup\/status/.test(String(url))) {
      const wait = String(url).indexOf("wait=1") >= 0;
      if (wait) setupPolls++;
      const running = setupStarted && (!wait || setupPolls < 2);
      const pending = running ? ["vm.virtiofsd.windows"] : (setupStarted ? [] : ["vm.virtiofsd.windows"]);
      return jsonRes({
        deps: [{ id: "vm.virtiofsd.windows", guest: null, present: !pending.length, install: "data/.vm/virtiofsd",
          probe: "data/.vm/virtiofsd/virtiofsd.exe", source: "release:virtiofsd", url: "https://example.invalid/v.zip",
          size_mb: 3, note: "virtiofsd 便携包" }],
        job: { running, current: "", seq: setupPolls, lines: ["vm.virtiofsd.windows：下载 https://example.invalid/v.zip"], error: null },
        missing: pending.length,
        pending,
      });
    }
    // 先建工作区、再在工作区里开会话：新入口的提交体由本文件末尾的回归盯着。
    if (url === "/api/commands/create_workspace") {
      return jsonRes({ id: "ws-new", name: "ws-new", root: null, created_at: 3, trees: [] });
    }
    // 建会话（虚拟机会慢）：故意拖一会儿，好在请求在飞的时候验"按钮在转圈"。
    if (url === "/api/commands/session_create") {
      await new Promise((r) => setTimeout(r, 60));
      return jsonRes({ sid: "new-1", agents: ["research"] });
    }
    // 补齐器自己列清单：界面上不挑条目（挑错了会把已装的重下一遍）。
    if (/^\/api\/setup\/plan/.test(String(url))) {
      return jsonRes({ steps: [{ id: "vm.virtiofsd.windows", label: "virtiofsd 便携包",
        url: "https://example.invalid/v.zip", size_mb: 3, note: "装到 data/.vm/virtiofsd（来源 release:virtiofsd）" }] });
    }
    if (url === "/api/setup/ensure") {
      setupStarted = true;
      return jsonRes({ ok: true, deps: ["vm.virtiofsd.windows"] });
    }
    // 创建向导与配置面板都要读这张表：每个登记的策略自带可用性 / 逐项前置 / 参数取值域。
    // 可用性由后端判：机器就绪 × 外部根 × 工作树围栏需求匹配（?worktree 给定时按会话的工作树判）。
    if (url.split("?")[0] === "/api/tiers") {
      const wsId = decodeURIComponent((String(url).split("workspace=")[1] || "").split("&")[0]);
      const worktree = (String(url).split("worktree=")[1] || "").split("&")[0] === "1";
      const required = worktree; // 独立工作树要围栏
      const satisfied = (fenced) => !required || fenced; // 需求×能力匹配
      const noneRefusal = "无沙箱只能用不需要文件围栏的共享工作树：独立工作树需要带文件围栏的执行环境，请换一档或取消独立工作树";
      const hostOk = satisfied(true);
      const vmOk = tiersVmAvailable && satisfied(true);
      const noneOk = satisfied(false);
      const host = Object.assign({}, POLICY_HOST, { available: hostOk, refusal: "" });
      const vm = policyVm(vmOk, tiersVmAvailable ? [] : VM_NEEDS_STUCK, ["debian-13"]);
      const none = Object.assign({}, POLICY_NONE, { available: noneOk, refusal: noneOk ? "" : noneRefusal });
      return jsonRes({ tiers: {
        policies: [host, vm, none],
        guests: [{ guest: "debian-13", label: "debian-13", os: "linux", arch: "amd64", ready: tiersGuestReady,
          missing: tiersGuestReady ? [] : ["vm.guest.debian-13"], install: "data/.vm/guest/debian-13", runtimes: ["python"] }],
        capabilities: {},
      } });
    }
    if (/\/api\/history\/[^/]+$/.test(url)) return jsonRes({ meta: { agent: "standard", agents: [{ name: "standard" }] }, events: [] });
    if (/\/files$/.test(url)) return jsonRes({ work: [], agents: [], roots: { work: "/session/w/work", agents: [] } });
    if (/\/api\/sessions\/w\/config$/.test(url)) return jsonRes({ config: CFG });
    if (/\/api\/sessions\/raw\/config$/.test(url)) return jsonRes({ config: RAW });
    if (url === "/api/commands/set_context_docs") return jsonRes({ ok: true });
    if (url === "/api/commands/edit_session") {
      let sid = "";
      try { sid = String((JSON.parse(opts.body || "{}") || {}).session_id || ""); } catch (e) { sid = ""; }
      if (sid === "raw") return jsonRes({ ok: true });
      // 后端在生成中拒绝编辑：原文必须原样显示出来（前端不许兜底改写）
      return jsonRes({ error: "该会话正在生成中：先「停止」或等它结束，再改配置" }, false, 400);
    }
    throw new Error("not-stubbed: " + url);
  },
};
sandbox.window = sandbox; sandbox.globalThis = sandbox;

/* 顶层 const 进的是上下文的词法环境：要拿 state 与内部函数，必须在同一个 context 里再求值。 */
const ctx = vm.createContext(sandbox);
try {
  vm.runInContext(fs.readFileSync(path.join(__dirname, "md.js"), "utf8"), ctx, { filename: "md.js" });
} catch (e) { loadErrors.push("md load error: " + e.message); }
// 与浏览器同一段装配；再把入口铺到沙箱上，让 vm 片段按原名调用（测试内作用，生产没有全局业务函数）。
const main = require("./app/main.js");
try {
  const booted = main.boot(sandbox);
  // 入口按原名挂到沙箱（getter 转发，读到的永远是模块里的当前值）；state / api / ui 与 $ 由装配提供。
  for (const k of Object.keys(booted)) Object.defineProperty(sandbox, k, { get: () => booted[k], configurable: true });
  // ui 层入口（notice / confirmBox / promptBox / 叠层弹窗）也按原名铺进沙箱：装配把它们装在 ui 上。
  for (const k of Object.keys(main.context.ui)) Object.defineProperty(sandbox, k, { get: () => main.context.ui[k], configurable: true });
  sandbox.state = main.context.state;
  sandbox.api = main.context.api;
  sandbox.ui = main.context.ui;
  sandbox.$ = (sel) => sandbox.document.querySelector(sel);
} catch (e) { loadErrors.push("boot error: " + e.message); }
let state = null, renderHistory = null, openConfig = null, closeModalIfAny = null;
if (!loadErrors.length) {
  state = vm.runInContext("state", ctx);
  renderHistory = vm.runInContext("renderHistory", ctx);
  openConfig = vm.runInContext("openConfig", ctx);
  closeModalIfAny = () => vm.runInContext("closeModal()", ctx);
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  if (loadErrors.length) return finish();

  await sleep(80); // 让启动路径的 refreshState 落地（renderHistory 用的是桩历史）
  state.sessions.set("busy-one", { sid: "busy-one", sending: false, running: true, running_known: true, agent: "proxy" }); // 本标签页收到了它的运行态事件
  renderHistory();

  /* ---- 会话列表：铅笔菜单 + 点条目不进会话 + 生成中禁用「编辑配置」 ---- */
  const list = reg.get("#workspace-list");
  const items = findByClass(list, "history-item");
  check("history: 两项都渲染", items.length === 2, "items=" + items.length);
  check("history: 条目本身可点击打开", items.every((it) => typeof it.onclick === "function"));
  const pencils = findByClass(list, "hpen");
  check("history: 每行一个铅笔", pencils.length === items.length, "pencils=" + pencils.length);
  const menuOf = (pencil) => {
    pencil.onclick({ stopPropagation() {} });
    const root = reg.get("#menu-root");
    return root.children[root.children.length - 1];
  };
  const m0 = menuOf(pencils[0]);
  const labels0 = walk(m0, []).filter((x) => x.tag === "button").map((x) => allText(x).trim());
  check("history: 菜单有打开/编辑/删除",
    labels0.indexOf("打开") >= 0 && labels0.indexOf("编辑配置") >= 0 && labels0.indexOf("删除") >= 0,
    labels0.join("|"));
  const openBtn = walk(m0, []).find((x) => x.tag === "button" && allText(x).trim() === "打开");
  const editBtn = walk(m0, []).find((x) => x.tag === "button" && allText(x).trim() === "编辑配置");
  check("history: 打开接线到 openHistory", openBtn && typeof openBtn.onclick === "function");
  check("history: 非生成中会话的编辑可用", editBtn && editBtn.disabled !== true && typeof editBtn.onclick === "function");
  const busyItem = items.find((it) => allText(it).indexOf("busy-one") >= 0);
  const busyPencil = findByClass(busyItem, "hpen")[0];
  const mb = menuOf(busyPencil);
  const busyEdit = walk(mb, []).find((x) => x.tag === "button" && allText(x).trim() === "编辑配置");
  check("history: 生成中会话的编辑被禁用", busyEdit && busyEdit.disabled === true, "disabled=" + (busyEdit && busyEdit.disabled));
  check("history: 生成中的禁用理由写在 title 上", busyEdit && String(busyEdit.title).indexOf("正在生成中") >= 0, busyEdit && busyEdit.title);
  check("history: 生成中会话的编辑没有接线", busyEdit && typeof busyEdit.onclick !== "function");
  const lampClass = (it) => {
    const dot = findByClass(it, "hdot")[0];
    return dot ? dot.className : "";
  };
  check("history: 状态灯表运行态",
    lampClass(items[0]) === "hdot idle" && lampClass(busyItem) === "hdot run",
    lampClass(items[0]) + " / " + lampClass(busyItem));

  /* ---- 工作区段：一行一个工作区，空工作区也留着入口（新建完没有会话时点 + 开一个） ---- */
  const wsBox = reg.get("#workspace-list");
  const wsRows = findByClass(wsBox, "ws-item");
  check("workspace: 每个工作区一行", wsRows.length === 2, "rows=" + wsRows.length);
  // 行里只给工作区名字：策略与"几棵树"这类统计不进这一行（详情靠悬停提示）。
  check("workspace: 行里只给工作区名字", allText(wsRows[0]).trim() === "ws-versioned", allText(wsRows[0]));
  // 整行就是折叠开关：点一下收起它下面的树，再点一下展开（没有单独的箭头要找）。
  // 重画会换掉整棵 DOM，所以每次点之前重新取那一行（跟真实点击一样）。
  const rowNow = () => findByClass(wsBox, "ws-item")[0];
  check("workspace: 整行可点（接线在行上）", typeof rowNow().onclick === "function");
  const kidsBefore = findByClass(wsBox, "ws-kids").length;
  rowNow().onclick();
  const kidsFolded = findByClass(wsBox, "ws-kids").length;
  rowNow().onclick();
  const kidsBack = findByClass(wsBox, "ws-kids").length;
  check("workspace: 点整行收起 / 再点展开", kidsBefore === 2 && kidsFolded === 1 && kidsBack === 2,
    kidsBefore + " / " + kidsFolded + " / " + kidsBack);
  const wsAdds = findByClass(wsBox, "ws-add");
  check("workspace: 空工作区也有「+ 开会话」入口",
    wsAdds.length === 2 && wsAdds.every((b) => typeof b.onclick === "function"));
  check("workspace: 空工作区给出说明", findByClass(wsBox, "ws-empty").length === 2);
  check("workspace: 段头的新建入口在", !!reg.get("#btn-new-workspace"));
  // 没归入任何工作区的会话（工作区被删 / 旧记录）单列，不让记录无声消失。
  check("workspace: 孤儿会话仍有组头与条目",
    allText(list).indexOf("未归入工作区") >= 0 && items.length === 2, allText(list).slice(0, 80));

  /* ---- 配置面板（started=true、虚拟机档）：冻结、模块、模型、档位、运行能力、定版、网络 ---- */
  openConfig("w");
  await sleep(80);
  const modal = reg.get("#modal-root");
  const t = allText(modal);
  check("config: 标题带会话名", t.indexOf("配置：w") >= 0);
  check("config: 冻结说明（名单与形态）", t.indexOf("名单与形态已冻结") >= 0, t.slice(0, 200));
  check("config: agent 说明", t.indexOf("根 agent：standard") >= 0, t.slice(0, 400));
  check("config: agent 名字只读", t.indexOf("名字（只读）") >= 0);
  check("config: 模块选项来自 /api/state", t.indexOf("research") >= 0 && t.indexOf("+ 添加模块") >= 0);
  const selects = walk(modal, []).filter((x) => x.tag === "select");
  const modelSel = selects.find((s) => (s.children || []).some((o) => String(o.textContent).indexOf("核心默认") >= 0));
  check("config: 模型下拉含核心默认空选项", !!modelSel);
  // 有哪些策略、各自叫什么、说明什么，全由后端那张表给：界面不认识具体策略名。
  check("config: 执行环境按后端给的表列（名字 + 各自说明）",
    t.indexOf("本机") >= 0 && t.indexOf("客机") >= 0 &&
    t.indexOf("在虚拟机里跑（镜像与运行包按 guest 走）") >= 0);
  check("config: 执行环境的作用域由会话配置文案说清", t.indexOf("执行环境决定会话在哪里跑") >= 0);
  const radios = walk(modal, []).filter((x) => x.type === "radio");
  check("config: 每个策略一个 radio、同名互斥、选中当前策略",
    radios.length === 2 && radios[0].name === radios[1].name && radios[1].checked === true,
    JSON.stringify(radios.map((r) => [r.name, r.checked])));
  // 可用性判定归后端：它说可用就可点，说不可用就禁用（界面不自己猜）。
  check("config: 后端说可用时策略可选", radios[1].disabled !== true);
  check("config: 可用时不渲染前置清单（那是不可用态的事）", t.indexOf("前置（") < 0);
  check("config: 参数按策略自己的声明渲染", t.indexOf("虚拟根名") >= 0);
  const guestSelOk = selects.find((s) => (s.children || []).some((o) => String(o.value) === "debian-13"));
  check("config: 参数取值域由后端解析成选项", !!guestSelOk && guestSelOk.value === "debian-13", guestSelOk && guestSelOk.value);
  check("config: 虚拟根状态说清装齐与自带能力（不写「已就绪」这种会被读成「能用」的词）",
    t.indexOf("已装齐") >= 0 && t.indexOf("自带运行能力：python") >= 0 && t.indexOf("已就绪") < 0);
  check("config: 依赖文件夹真实路径（照它去放包）", t.indexOf("/runtimes") >= 0);
  check("config: declared 呈现", t.indexOf("模块 research 需要：python") >= 0);
  check("config: missing 呈现 + 放进 runtimes_dir 后重新扫描",
    t.indexOf("模块 research 缺：python") >= 0 && t.indexOf("把适用于本档位的运行包放进 /runtimes") >= 0 && t.indexOf("重新扫描") >= 0);
  check("config: available 呈现", t.indexOf("· python：3.11、3.12") >= 0 && t.indexOf("· node：20.11.0") >= 0);
  check("config: 四类 diagnosis 都译成中文",
    ["有多个版本", "在本档位没有", "不在本档位可用的包里", "都要写进 opt/rt/bin"].every((k) => t.indexOf(k) >= 0), t);
  check("config: 模块/运行包拒收原因原文",
    t.indexOf("模块：broken-mod：缺 module.yaml") >= 0 && t.indexOf("运行包：runtimes/bad：manifest 非法") >= 0);
  const pinSelects = selects.filter((s) => (s.children || []).some((o) => ["3.11", "3.12"].indexOf(String(o.textContent)) >= 0));
  check("config: 多版本能力给出版本选择", pinSelects.length === 1, "pinSelects=" + pinSelects.length);
  check("config: 版本选项齐全 + 含不定版选项",
    pinSelects[0] && pinSelects[0].children.map((o) => o.textContent).join("|") === "（不定版：用包库里第一个 3.11）|3.11|3.12",
    pinSelects[0] && pinSelects[0].children.map((o) => o.textContent).join("|"));
  check("config: 单版本能力不显示选择", !selects.some((s) => (s.children || []).some((o) => String(o.textContent) === "20.11.0")));
  check("config: 单版本已有定版如实说明", t.indexOf("包库里现在看不到这个能力") >= 0);
  check("config: 网络与共享段", t.indexOf("网络与共享区") >= 0 && t.indexOf("网络档位按会话选") >= 0);
  const thinkSel = selects.find((s) => (s.children || []).some((o) => String(o.textContent) === "high"));
  check("config: 思考强度选择器（工作根共享）",
    t.indexOf("思考强度（工作根共享）") >= 0 && !!thinkSel && thinkSel.value === "high" &&
    thinkSel.children.map((o) => o.textContent).join("|") === "high");
  check("config: 保存/取消按钮", !!findButton(modal, "保存") && !!findButton(modal, "取消"));

  /* ---- 保存失败：后端 error 原文 ---- */
  const charaIn = walk(modal, []).find((n) => n.tag === "textarea" && String(n.placeholder).indexOf("人设") >= 0);
  if (charaIn) {
    charaIn.value = "临时改的人设";
    (charaIn._h.input || []).forEach((f) => f());
  }
  const save = findButton(modal, "保存");
  save.onclick();
  await sleep(60);
  const msg = findByClass(modal, "modal-msg")[0];
  check("config: 保存失败显示后端 error 原文",
    msg && String(msg.textContent).indexOf("保存失败：该会话正在生成中：先「停止」或等它结束，再改配置") >= 0, msg && msg.textContent);
  check("config: 失败后保存按钮可再点", save.disabled === false);
  const editCall = calls.find((c) => /\/api\/commands\/edit_session$/.test(c.url));
  const sent = JSON.parse(editCall.body);
  check("config: 提交体形状 {session_id,agents,sandbox,permission,shared}",
    JSON.stringify(Object.keys(sent).sort()) === JSON.stringify(["agents", "permission", "sandbox", "session_id", "shared"])
      && sent.session_id === "w", editCall.body);
  // 执行环境整份提交（策略 + 参数 + 定版），不再有顶层 guest / pins：形状对齐 SandboxDecl。
  check("config: 提交体内容（名单/模块/模型/执行环境/pins/会话权限）",
    sent.sandbox && sent.sandbox.policy === "vm" && sent.sandbox.params.guest === "debian-13"
    && sent.agents[0].name === "调研员" && JSON.stringify(sent.agents[0].modules) === JSON.stringify(["research"])
    && sent.agents[0].model === "m1" && sent.agents[0].chara === "临时改的人设"
    && JSON.stringify(sent.sandbox.pins) === JSON.stringify({ python: "3.12", ruby: "3.2" })
    && JSON.stringify(sent.shared.write) === JSON.stringify(["docs"])
    && sent.permission.profile === "offline",
    editCall.body);

  /* ---- 取消定版 = 空串不提交 ---- */
  pinSelects[0].value = "";
  pinSelects[0]._h.change[0]();
  findButton(modal, "保存").onclick();
  await sleep(60);
  const sent2 = JSON.parse(calls.filter((c) => /\/api\/commands\/edit_session$/.test(c.url)).pop().body);
  check("config: 取消定版后不从 pins 提交空串",
    !("python" in sent2.sandbox.pins) && sent2.sandbox.pins.ruby === "3.2", JSON.stringify(sent2.sandbox.pins));

  /* ---- 约定文档名单：chips 显示现名单，加一份 / 去一份都**整份**提交 set_context_docs ---- */
  const chipBox = findByClass(modal, "chip-list")[0];
  check("config: 上下文区渲染约定文档名单", !!chipBox
    && allText(chipBox).indexOf("CLAUDE.md") >= 0 && allText(chipBox).indexOf("+ 加一份") >= 0,
    allText(modal).slice(0, 200));
  const docsCall = () => calls.filter((c) => /\/api\/commands\/set_context_docs$/.test(c.url)).pop();
  findByClass(modal, "chip-add-input")[0].value = "docs/STYLE.md";
  findByClass(modal, "chip-add")[0].onclick();
  await sleep(60);
  let sentDocs = docsCall() ? JSON.parse(docsCall().body) : null;
  check("config: 加一份整份提交名单（顺序即注入顺序）", !!sentDocs
    && sentDocs.session_id === "w"
    && JSON.stringify(sentDocs.docs) === JSON.stringify(["CLAUDE.md", "AGENTS.md", "docs/STYLE.md"]),
    sentDocs && JSON.stringify(sentDocs.docs));
  // 提交后表单按后端快照重绘（桩里的 CFG 恒是两条），所以重新取节点再验移除那条路。
  const firstX = findByClass(modal, "chip-x")[0];
  check("config: 重绘后仍按后端名单渲染", !!firstX, allText(modal).slice(0, 160));
  firstX.onclick();
  await sleep(60);
  sentDocs = JSON.parse(docsCall().body);
  check("config: 去一份提交剩下的那一份",
    JSON.stringify(sentDocs.docs) === JSON.stringify(["AGENTS.md"]), JSON.stringify(sentDocs.docs));

  /* ---- 重新扫描 = 重新 GET config 并重绘 ---- */
  const before = calls.filter((c) => /\/config$/.test(c.url)).length;
  findButton(modal, "重新扫描").onclick();
  await sleep(60);
  check("config: 重新扫描再来一次 GET config", calls.filter((c) => /\/config$/.test(c.url)).length === before + 1);
  check("config: 重新扫描后仍渲染出内容", allText(reg.get("#modal-root")).indexOf("模块 research 缺：python") >= 0);

  /* ---- 策略切换：客机有参数格，切到本机后参数格清空（不再画别人的参数）；提交跟着换策略 ---- */
  // 「重新扫描」会整块重建表单：radio 节点要重新取（旧节点上的处理器属于旧表单）
  check("config: 客机策略的参数格可见", !!sandboxSelect(reg.get("#modal-root")));
  const radios2 = walk(reg.get("#modal-root"), []).filter((x) => x.type === "radio");
  radios2[1].checked = false;
  radios2[0].checked = true;
  radios2[0]._h.change[0]();
  check("config: 切到本机后不再渲染别人的参数", !sandboxSelect(reg.get("#modal-root")));
  findButton(reg.get("#modal-root"), "保存").onclick();
  await sleep(60);
  const sent3 = JSON.parse(calls.filter((c) => /\/api\/commands\/edit_session$/.test(c.url)).pop().body);
  check("config: 本机档提交策略 host（参数空）",
    sent3.sandbox && sent3.sandbox.policy === "host" && !Object.keys(sent3.sandbox.params || {}).length,
    JSON.stringify(sent3.sandbox));

  /* ---- 未开过的会话（started=false）：名字可改、无冻结、跨 agent 共用模块可保存 ---- */
  openConfig("raw");
  await sleep(60);
  const m2 = reg.get("#modal-root");
  const t2 = allText(m2);
  check("config(raw): 没有冻结提示", t2.indexOf("名单与形态冻结") < 0);
  const nameInputs = walk(m2, []).filter((n) => n.tag === "input" && String(n.placeholder).indexOf("agent 名字") >= 0);
  check("config(raw): 名字可编辑（会话还没开过）", nameInputs.length === 2 && nameInputs.every((n) => n.disabled !== true));
  check("config(raw): agent 说明", t2.indexOf("根 agent：proxy") >= 0, t2.slice(0, 400));
  check("config(raw): 本机档不渲染别人的参数", !sandboxSelect(m2));
  // 前置条件不具备 = 虚拟机档禁用（不让选），并把后端给的原因原样呈现；本机档照旧可选。
  const radiosRaw = walk(m2, []).filter((x) => x.type === "radio");
  check("config(raw): 虚拟机档不可用时禁用且本机档仍可选",
    radiosRaw.length === 2 && radiosRaw[1].disabled === true && radiosRaw[0].disabled !== true,
    JSON.stringify(radiosRaw.map((r) => [r.name, r.checked, r.disabled])));
  check("config(raw): 不可用的原因如实呈现（带策略名）",
    t2.indexOf("「客机」现在不能选") >= 0 && t2.indexOf("本机虚拟机监视器不可用") >= 0);
  // 逐项前置照抄后端：缺哪几项、每项怎么补（不笼统说"前置条件不具备"）。
  check("config(raw): 前置逐项列出并给怎么补",
    t2.indexOf("前置（4 项未满足）") >= 0 && t2.indexOf("guest 本体尚未接入") >= 0 &&
    t2.indexOf("怎么补：") >= 0 && t2.indexOf("自行安装 QEMU") >= 0 && t2.indexOf("没有选定虚拟根") >= 0);
  const dupHints = findByClass(m2, "cfg-hint").map((x) => x.textContent)
    .filter((x) => String(x).indexOf("同一模块") >= 0);
  check("config(raw): 跨 agent 共用模块不再提示拒绝",
    dupHints.length === 0, JSON.stringify(dupHints));
  findButton(m2, "保存").onclick();
  await sleep(80);
  const msg2 = findByClass(reg.get("#modal-root"), "modal-msg")[0];
  check("config(raw): 保存成功后如实提示", msg2 && String(msg2.textContent).indexOf("已保存") >= 0, msg2 && msg2.textContent);
  const sentRaw = JSON.parse(calls.filter((c) => /\/api\/commands\/edit_session$/.test(c.url)).pop().body);
  check("config(raw): 名字改动随提交送出", sentRaw.agents.map((a) => a.name).join(",") === "x,y", JSON.stringify(sentRaw.agents));
  check("config(raw): 无模型以空串送出", sentRaw.agents[0].model === "" && sentRaw.agents[1].model === "m2", JSON.stringify(sentRaw.agents));

  /* ---- 依赖补齐：不可用时给**一个动作**，而不是一句命令行（"用户没有办法装上默认环境"的回归锚） ---- */
  const setupBtn = findSetupBtn(m2);
  check("config(raw): 虚拟机档不可用时给出补齐动作", !!setupBtn && typeof setupBtn.onclick === "function");
  setupBtn.onclick();
  await sleep(100);
  const t3 = allText(reg.get("#modal-root"));
  check("setup: 列出要装的条目（含体积与来源说明）",
    t3.indexOf("virtiofsd 便携包") >= 0 && t3.indexOf("约 3 MB") >= 0 && t3.indexOf("data/.vm/virtiofsd") >= 0, t3.slice(0, 400));
  check("setup: 说明只写项目内", t3.indexOf("只写项目内") >= 0);
  const goBtn = findButton(reg.get("#modal-root"), "开始下载安装");
  check("setup: 先看清单、再确认下载（两步）", !!goBtn);
  goBtn.onclick();
  await sleep(150);
  const sentEnsure = calls.filter((c) => /\/api\/setup\/ensure$/.test(c.url)).pop();
  check("setup: 确认后 POST ensure（带策略、confirm 与补齐器给的 id）",
    !!sentEnsure && String(sentEnsure.body).indexOf('"confirm":true') >= 0 &&
    String(sentEnsure.body).indexOf('"policy":"vm"') >= 0 &&
    String(sentEnsure.body).indexOf("vm.virtiofsd.windows") >= 0, sentEnsure && sentEnsure.body);
  check("setup: 进度走长轮询（since + wait=1）",
    calls.some((c) => /\/api\/setup\/status\?since=\d+&wait=1/.test(c.url)));
  const t4 = allText(reg.get("#modal-root"));
  check("setup: 装完说清「立刻生效、不用重启」",
    t4.indexOf("已经生效") >= 0 && t4.indexOf("不需要重启") >= 0, t4.slice(-300));
  check("setup: 下载过程有据可查（进度行留在弹层里）",
    t4.indexOf("下载 https://example.invalid/v.zip") >= 0, t4.slice(-300));
  check("setup: 没有用原生 alert/confirm", alerts.length === 0, JSON.stringify(alerts));
  closeModalIfAny();

  /* ---- 创建向导里的补齐动作：点了必须**有反应**（作用域写错就会静默什么都不发生） ---- */
  closeModalIfAny();
  setupStarted = false; setupPolls = 0;
  let wizardErrored = null;
  try { await vm.runInContext('openWizard(state.workspaces[0])', ctx); await sleep(80); } catch (e) { wizardErrored = e && e.message; }
  check('wizard: 打得开且说明客机策略不可用', !wizardErrored && allText(reg.get('#modal-root')).indexOf('现在不能选') >= 0, String(wizardErrored));
  check('wizard: 声明了网络能力的策略显示网络档位', fieldShown(reg.get('#modal-root'), '网络档位'));
  const wizSetup = findSetupBtn(reg.get('#modal-root'));
  check('wizard: 不可用时给出补齐按钮', !!wizSetup && typeof wizSetup.onclick === 'function');
  let clickErrored = null;
  try { wizSetup.onclick(); await sleep(120); } catch (e) { clickErrored = e && e.message; }
  const wizText = allText(reg.get('#modal-root'));
  check('wizard: 点补齐真的打开补齐弹层（列出要装的条目）',
    !clickErrored && wizText.indexOf('virtiofsd 便携包') >= 0 && wizText.indexOf('只写项目内') >= 0,
    'clickErrored=' + String(clickErrored) + ' text=' + wizText.slice(0, 200));
  closeModalIfAny();

  /* ---- 机器前置齐、虚拟根未装齐：向导也要给出补齐动作，创建前直接拦住 ---- */
  closeModalIfAny();
  setupStarted = false; setupPolls = 0;
  tiersVmAvailable = true; tiersGuestReady = false;
  let guestErrored = null;
  try { await vm.runInContext('openWizard(state.workspaces[0])', ctx); await sleep(80); } catch (e) { guestErrored = e && e.message; }
  const wizGuestRoot = reg.get('#modal-root');
  check('wizard: 虚拟根未装齐时可打开向导', !guestErrored, String(guestErrored));
  const wizGuestRadios = walk(wizGuestRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-sandbox');
  wizGuestRadios[1].checked = true;
  (wizGuestRadios[1]._h.change || []).forEach((f) => f());
  const wizGuestSetup = findSetupBtn(wizGuestRoot);
  check('wizard: 虚拟根未装齐时给出补齐按钮', !!wizGuestSetup && typeof wizGuestSetup.onclick === 'function');
  // 填个名字、在 agent 弹层里选个模块，点创建：未装齐应当在本地被拦住，不发 create_session。
  const guestNameInp = walk(wizGuestRoot, []).find((n) => n.tag === 'input' && String(n.placeholder).indexOf('会话名') >= 0);
  guestNameInp.value = 'guest-not-ready';
  const addErr = addTempAgentWithModule(wizGuestRoot);
  check('wizard: 能通过加号新建临时 agent 并选模块', !addErr, addErr);
  const guestCardText = allText(wizGuestRoot);
  check('wizard: 临时 agent 的卡片用 chip 组显示系统工具', guestCardText.indexOf('系统工具') >= 0 && guestCardText.indexOf('shell') >= 0, guestCardText.slice(0, 300));
  const createsBefore = calls.filter((c) => /\/api\/commands\/session_create$/.test(c.url)).length;
  findButton(wizGuestRoot, '创建并开始').onclick();
  await sleep(30);
  check('wizard: 未装齐时创建被本地拦住（不发请求）',
    calls.filter((c) => /\/api\/commands\/session_create$/.test(c.url)).length === createsBefore);
  const guestBlockMsg = findByClass(reg.get('#modal-root'), 'modal-msg')[0];
  check('wizard: 拦住时说明缺哪几条',
    !!guestBlockMsg && String(guestBlockMsg.textContent).indexOf('还没装齐') >= 0
    && String(guestBlockMsg.textContent).indexOf('vm.guest.debian-13') >= 0,
    guestBlockMsg && guestBlockMsg.textContent);
  let guestClickErrored = null;
  try { wizGuestSetup.onclick(); await sleep(120); } catch (e) { guestClickErrored = e && e.message; }
  const guestSetupText = allText(reg.get('#modal-root'));
  check('wizard: 点虚拟根旁的补齐真的打开补齐弹层',
    !guestClickErrored && guestSetupText.indexOf('virtiofsd 便携包') >= 0 && guestSetupText.indexOf('只写项目内') >= 0,
    'clickErrored=' + String(guestClickErrored) + ' text=' + guestSetupText.slice(0, 200));
  closeModalIfAny();
  tiersGuestReady = true;


  /* ---- 创建时的忙碌态：虚拟机档要在这一步起 guest（要等），按钮必须转圈并说清在等什么 ---- */
  closeModalIfAny();
  tiersVmAvailable = true; // 这一段要验虚拟机档的创建（它才要等 guest 起来）
  await vm.runInContext('openWizard(state.workspaces[0])', ctx);
  await sleep(80);
  const wizRoot = reg.get('#modal-root');
  const wizRadios = walk(wizRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-sandbox');
  const wizVm = wizRadios[1];
  check('busy: 虚拟机档可用时可选', !!wizVm && wizVm.disabled !== true);
  wizVm.checked = true; (wizVm._h.change || []).forEach((f) => f());
  const nameInp = walk(wizRoot, []).find((n) => n.tag === 'input' && String(n.placeholder).indexOf('会话名') >= 0);
  nameInp.value = 'busy-check';
  const busyAddErr = addTempAgentWithModule(wizRoot);
  check('busy: 向导里能用加号新建临时 agent', !busyAddErr, busyAddErr);
  const createBtn = findButton(wizRoot, '创建并开始');
  check('busy: 创建按钮在场', !!createBtn);
  const pending = createBtn.onclick();
  await sleep(10);
  check('busy: 点下去立刻置忙（禁用 + 文案改口）',
    createBtn.disabled === true && createBtn.textContent === '正在创建…',
    'disabled=' + createBtn.disabled + ' text=' + createBtn.textContent);
  check('busy: 忙碌时按钮带转圈类', String(createBtn.className).indexOf('busy') >= 0, createBtn.className);
  const busyMsg = findByClass(reg.get('#modal-root'), 'modal-msg')[0];
  check('busy: 说清在等什么（虚拟机要先起虚拟机）',
    !!busyMsg && String(busyMsg.textContent).indexOf('正在创建') >= 0
    && String(busyMsg.textContent).indexOf('虚拟机') >= 0, busyMsg && busyMsg.textContent);
  await pending;
  await sleep(120);
  const createCall = calls.filter((c) => /session_create$/.test(c.url)).pop();
  let sentCreate = {};
  try { sentCreate = JSON.parse(createCall.body); } catch (e) { sentCreate = {}; }
  check('busy: 建会话体带 agent 人设',
    sentCreate.agents && sentCreate.agents[0] && sentCreate.agents[0].chara === '测试人设',
    createCall && createCall.body);
  check('busy: 建会话体带内联临时 agent 的系统工具',
    sentCreate.agents && sentCreate.agents[0] && JSON.stringify(sentCreate.agents[0].tools) === JSON.stringify(['shell']),
    createCall && createCall.body);
  check('busy: 建会话体只带工作区 id、带工作树（不是工作区策略）',
    sentCreate.workspace === 'ws-versioned' && sentCreate.bench === undefined && sentCreate.worktree === true,
    createCall && createCall.body);
  check('busy: 建完之后进入会话、弹层关掉', state.activeSid === 'new-1', 'activeSid=' + state.activeSid);

  /* ---- 无沙箱：默认独立工作树下无沙箱置灰；把工作树改成共享后三档都可用 ---- */
  closeModalIfAny();
  await vm.runInContext('openWizard(state.workspaces[1])', ctx);
  await sleep(80);
  let noneRoot = reg.get('#modal-root');
  let noneRadios = walk(noneRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-sandbox');
  check('none: 独立工作树下无沙箱置灰', noneRadios[2] && noneRadios[2].disabled === true,
    JSON.stringify(noneRadios.map((r) => r.disabled)));
  const wtLabel = findByClass(noneRoot, 'chk-label').find((n) => n.textContent === '独立工作树');
  let wtWrap = wtLabel;
  while (wtWrap && wtWrap.tag !== 'label') wtWrap = wtWrap.parentNode;
  const wtBox = wtWrap && wtWrap.children.find((c) => c.tag === 'input');
  check('none: 工作树开关在场且默认独立', !!wtBox && wtBox.checked === true,
    'labels=' + findByClass(noneRoot, 'chk-label').map((n) => n.textContent).join('|'));
  // 工作树说明不再铺在开关下：同名说明只在标签前的帮助弹层里。
  const wtHelpLabel = findByClass(noneRoot, 'wf-label').find((n) => walk(n, []).some((c) => String(c.className) === 'wf-label-text' && String(c.textContent) === '工作树'));
  const wtHelpBtn = wtHelpLabel && findByClass(wtHelpLabel, 'help-btn')[0];
  let wtHelpText = '';
  if (wtHelpBtn && wtHelpBtn._h && wtHelpBtn._h.click) {
    wtHelpBtn._h.click[0]({ preventDefault() {}, stopPropagation() {} });
    wtHelpText = allText(reg.get('#menu-root'));
    vm.runInContext('ui.closePopover()', ctx);
  }
  check('none: 说明共享工作树直接改共享区（只在工作树帮助里）',
    allText(noneRoot).indexOf('共享工作树直接改共享区') < 0 && wtHelpText.indexOf('共享工作树直接改共享区') >= 0);
  wtBox.checked = false; (wtBox._h.change || []).forEach((f) => f());
  await sleep(80);
  noneRoot = reg.get('#modal-root');
  noneRadios = walk(noneRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-sandbox');
  const noneRadio = noneRadios[2];
  check('none: 共享工作树下无沙箱可用', !!noneRadio && noneRadio.disabled !== true);
  check('none: 共享工作树下带围栏两档也可用',
    noneRadios[0].disabled !== true && noneRadios[1].disabled !== true,
    JSON.stringify(noneRadios.map((r) => r.disabled)));
  check('none: 向导里不再选工作台（由工作区定）',
    walk(noneRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-bench').length === 0);
  noneRadio.checked = true; (noneRadio._h.change || []).forEach((f) => f());
  check('none: 没声明网络能力就不显示网络档位', !fieldShown(noneRoot, '网络档位'));
  const noneName = walk(noneRoot, []).find((n) => n.tag === 'input' && String(n.placeholder).indexOf('会话名') >= 0);
  noneName.value = 'none-check';
  addTempAgentWithModule(noneRoot);
  const createsBeforeNone = calls.filter((c) => /\/api\/commands\/session_create$/.test(c.url)).length;
  findButton(noneRoot, '创建并开始').onclick();
  await sleep(30);
  check('none: 创建前要显式确认风险',
    calls.filter((c) => /\/api\/commands\/session_create$/.test(c.url)).length === createsBeforeNone
    && allText(reg.get('#modal-root')).indexOf('无沙箱确认') >= 0);
  const go = findButton(reg.get('#modal-root'), '我已了解风险，继续创建');
  check('none: 确认按钮在场', !!go && typeof go.onclick === 'function');
  go.onclick();
  await sleep(150);
  const noneCall = calls.filter((c) => /session_create$/.test(c.url)).pop();
  let noneSent = {};
  try { noneSent = JSON.parse(noneCall.body); } catch (e) { noneSent = {}; }
  check('none: 提交带 acknowledge、带工作区 id、共享工作树、不带工作台',
    noneSent.sandbox && noneSent.sandbox.policy === 'none' && noneSent.sandbox.acknowledge === true
    && noneSent.workspace === 'ws-plain' && noneSent.worktree === false && noneSent.bench === undefined, noneCall && noneCall.body);
  check('none: 完全信任的执行环境不提交网络档位', noneSent.permission === undefined, noneCall && noneCall.body);

  /* ---- 带围栏：工作区是 versioned → 只有带文件围栏的两档可用，无沙箱那一档置灰 ---- */
  closeModalIfAny();
  await vm.runInContext('openWizard(state.workspaces[0])', ctx);
  await sleep(80);
  const fencedRoot = reg.get('#modal-root');
  const fencedRadios = walk(fencedRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-sandbox');
  const fencedRadio = fencedRadios[0];
  check('fenced: 带围栏策略在场', !!fencedRadio && fencedRadio.disabled !== true);
  check('fenced: versioned 工作区下无沙箱那一档置灰', fencedRadios[2].disabled === true,
    JSON.stringify(fencedRadios.map((r) => r.disabled)));
  const fencedWt = findByClass(fencedRoot, 'chk-label').find((n) => n.textContent === '独立工作树');
  check('fenced: 默认独立工作树', !!fencedWt);
  fencedRadio.checked = true; (fencedRadio._h.change || []).forEach((f) => f());
  const fencedBenches = walk(fencedRoot, []).filter((n) => n.type === 'radio' && n.name === 'wf-bench');
  check('fenced: 向导里不再选工作台（由工作区定）', fencedBenches.length === 0);
  closeModalIfAny();

  /* ---- 「打开」接线：点了真的进入会话视图 ---- */
  closeModalIfAny();
  let openErrored = null;
  try {
    const firstItem = findByClass(reg.get("#workspace-list"), "history-item")[0];
    firstItem.onclick();
    await sleep(80);
  } catch (e) { openErrored = e && e.message; }
  check("open: 点「打开」进入会话视图不报错", !openErrored, String(openErrored));
  check("open: 会话被激活、按历史只读回放", state.activeSid === "w" && !!state.sessions.get("w"), "activeSid=" + state.activeSid);
  check("open: 条目本身仍是入口", typeof findByClass(reg.get("#workspace-list"), "history-item")[0].onclick === "function");


  /* ---- 机器前置齐、虚拟根未装齐：配置面板也要给出补齐动作 ---- */
  closeModalIfAny();
  openConfig("w");
  await sleep(80);
  const cfgUnreadyRoot = reg.get("#modal-root");
  const cfgUnreadySel = sandboxSelect(cfgUnreadyRoot);
  check("config: 未装齐用例能拿到虚拟根选择器", !!cfgUnreadySel);
  cfgUnreadySel.value = "debian-12";
  (cfgUnreadySel._h.change || []).forEach((f) => f());
  const cfgGuestSetup = findSetupBtn(cfgUnreadyRoot);
  check("config: 虚拟根未装齐时给出补齐按钮",
    !!cfgGuestSetup && typeof cfgGuestSetup.onclick === "function");
  cfgGuestSetup.onclick();
  await sleep(120);
  check("config: 点虚拟根旁的补齐打开同一个弹层",
    allText(reg.get("#modal-root")).indexOf("virtiofsd 便携包") >= 0);
  closeModalIfAny();

  /* ---- 新建工作区向导：屏幕上填的名字必须原样发出去 ---- */
  // 回归锚：提交体曾经读另存的一份镜像，镜像没跟上时就发出空名字，后端如实回「工作区名不能为空」。
  closeModalIfAny();
  let wsErrored = null;
  try { await vm.runInContext('openWorkspaceWizard()', ctx); await sleep(60); } catch (e) { wsErrored = e && e.message; }
  const wsRoot = reg.get('#modal-root');
  check('workspace-wizard: 打得开', !wsErrored, String(wsErrored));
  const wsNameIn = walk(wsRoot, []).find((n) => n.tag === 'input' && String(n.placeholder).indexOf('工作区名') >= 0);
  check('workspace-wizard: 工作区名输入在场', !!wsNameIn);
  wsNameIn.value = 'ws-new';
  // 复现用户那一步：名字填好后再点「默认（产品内）」（共享区根本来就空，点它等于什么都没变）。
  const wsResetBtn = findButton(wsRoot, '默认（产品内）');
  check('workspace-wizard: 有回到默认的按钮', !!wsResetBtn);
  wsResetBtn.onclick();
  const wsCreateBtn = findButton(wsRoot, '创建');
  check('workspace-wizard: 有名字时创建可点', !!wsCreateBtn && wsCreateBtn.disabled !== true, wsCreateBtn && wsCreateBtn.title);
  wsCreateBtn.onclick();
  await sleep(120);
  const wsCall = calls.filter((c) => /\/api\/commands\/create_workspace$/.test(c.url)).pop();
  let wsSent = {};
  try { wsSent = JSON.parse(wsCall.body); } catch (e) { wsSent = {}; }
  check('workspace-wizard: 提交体带屏幕上的名字，不再带工作区策略',
    wsSent.name === 'ws-new' && wsSent.policy === undefined && wsSent.root === undefined,
    wsCall && wsCall.body);
  check('workspace-wizard: 建完直接进这个工作区的会话向导',
    allText(reg.get('#modal-root')).indexOf('新建会话') >= 0, allText(reg.get('#modal-root')).slice(0, 120));
  /* ---- 无网络能力的执行环境（无沙箱）：配置里也不渲染网络档位，保存不提交 permission ---- */
  closeModalIfAny();
  CFG.choices.policies.push(POLICY_NONE);
  openConfig('w'); await sleep(80);
  const cfgNetRoot = reg.get('#modal-root');
  check('config: 有网络能力时网络档位在场', fieldShown(cfgNetRoot, '网络档位'));
  const cfgRadios = walk(cfgNetRoot, []).filter((x) => x.type === 'radio' && x.name === 'cfg-sandbox');
  const cfgNoneRadio = cfgRadios.find((x) => x.checked !== true && x.disabled !== true && x === cfgRadios[cfgRadios.length - 1]);
  if (cfgNoneRadio) { cfgNoneRadio.checked = true; (cfgNoneRadio._h.change || []).forEach((f) => f()); }
  check('config: 切到无网络能力的策略后隐藏网络档位', !!cfgNoneRadio && !fieldShown(cfgNetRoot, '网络档位'));
  findButton(cfgNetRoot, '保存').onclick(); await sleep(60);
  const cfgNetSave = JSON.parse(calls.filter((c) => /\/api\/commands\/edit_session$/.test(c.url)).pop().body);
  check('config: 无网络能力时不提交 permission 字段', cfgNetSave.permission === undefined && !!cfgNetSave.shared, JSON.stringify(cfgNetSave));
  closeModalIfAny();
  CFG.choices.policies.pop();

  finish();
})().catch((e) => { loadErrors.push("harness error: " + ((e && e.stack) || e)); finish(); });

function finish() {
  if (process.env.SMOKE_VERBOSE) console.log(checks.join("\n"));
  const failedLines = checks.filter((c) => c.indexOf("FAIL ") === 0);
  if (failedLines.length) console.log(failedLines.join("\n"));
  if (loadErrors.length) console.log("loadErrors:", JSON.stringify(loadErrors));
  if (alerts.length) console.log("alerts:", JSON.stringify(alerts));
  const bad = failedLines.length + loadErrors.length + alerts.length;
  console.log("config.smoke: " + (checks.length - failedLines.length) + "/" + checks.length + " 断言通过");
  console.log(bad ? "CONFIG-SMOKE-FAIL" : "CONFIG-SMOKE-OK");
  process.exit(bad ? 1 : 0);
}