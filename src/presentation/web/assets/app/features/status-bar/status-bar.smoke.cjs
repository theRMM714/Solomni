/* 状态栏冒烟：真实 ui / status-bar / work 模块 + 最小 DOM 桩，按浏览器事件顺序钉住交互契约。
 * 用法：node src/presentation/web/assets/app/features/status-bar/status-bar.smoke.cjs
 *   输出 STATUS-BAR-SMOKE-OK / FAIL。
 * 盯的契约：悬停 tip 与点击打开的 pinned 卡片分层（pinned 期间不弹/不被顶掉）；空 data-tip 忽略；
 *   菜单先收 tip 且不并存；状态栏同会话原地更新、切会话重建、scrollLeft 保留；
 *   上下文卡打开期间随 context / usage_totals 重绘；#stream 滚动不关卡片、锚点会跑的滚动仍关；
 *   共享区首次加载完成后仍锚定当前 work chip；卡片内的 data-tip / popover-link 不再被悬停关卡。 */
const { createUi } = require("../../ui/index.js");
const printMod = require("./print.js");
const statusMod = require("./status-bar.js");
const workMod = require("../work/work.js");
const formatMod = require("../../core/format.js");

const fails = [];
function check(name, cond, extra) {
  if (!cond) fails.push(name + (extra === undefined ? "" : " :: " + JSON.stringify(extra)));
}
function textOf(n) { let s = String(n.textContent || ""); for (const c of n.children || []) s += textOf(c); return s; }
function walk(n, fn) { fn(n); for (const c of n.children || []) walk(c, fn); }
function findAll(root, cls) { const out = []; walk(root, (n) => { if (String(n.className).split(" ").includes(cls)) out.push(n); }); return out; }

/* ---------- 最小 DOM 桩：父子链、事件冒泡 / capture、closest、rect、innerHTML 清空 ---------- */
const body = makeEl("body");
const menuRoot = makeEl("div");
const toastRoot = makeEl("div");
const statusBox = makeEl("div");
const streamEl = makeEl("div"); streamEl.id = "stream";
const streamChild = makeEl("div"); streamEl.appendChild(streamChild);
const sendBtn = makeEl("button"); sendBtn.dataset.tip = ""; // composer.js:55 的 data-tip=""
for (const n of [menuRoot, toastRoot, statusBox, streamEl, sendBtn]) body.appendChild(n);

const docHandlers = {};
const gHandlers = {};
const qsMap = new Map([["#menu-root", menuRoot], ["#toast-root", toastRoot], ["#session-status", statusBox], ["#stream", streamEl]]);
const doc = {
  body, defaultView: null,
  createElement(tag) { return makeEl(tag); },
  querySelector(sel) { return qsMap.get(sel) || null; },
  addEventListener(t, f, opts) { const cap = !!(opts === true || (opts && opts.capture)); (docHandlers[t] = docHandlers[t] || []).push({ fn: f, capture: cap }); },
  removeEventListener(t, f, opts) { const cap = !!(opts === true || (opts && opts.capture)); const a = docHandlers[t] || []; const i = a.findIndex((h) => h.fn === f && h.capture === cap); if (i >= 0) a.splice(i, 1); },
};
const sandbox = {
  document: doc, innerWidth: 1280, innerHeight: 800,
  addEventListener(t, f, opts) { const cap = !!(opts === true || (opts && opts.capture)); (gHandlers[t] = gHandlers[t] || []).push({ fn: f, capture: cap }); },
  removeEventListener(t, f, opts) { const cap = !!(opts === true || (opts && opts.capture)); const a = gHandlers[t] || []; const i = a.findIndex((h) => h.fn === f && h.capture === cap); if (i >= 0) a.splice(i, 1); },
  setTimeout, clearTimeout, matchMedia() { return { matches: false }; },
  console, JSON, Object, Array, String, Number, Boolean, Math, Date, Promise, Map, Set, Error, RegExp, parseFloat, parseInt,
};
sandbox.window = sandbox; sandbox.globalThis = sandbox;
doc.defaultView = sandbox;

function isConnected(node) { let cur = node; while (cur) { if (cur === body) return true; cur = cur.parentNode; } return false; }
function rectOf(node) {
  if (!isConnected(node)) return { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 };
  if (String(node.className).split(" ").includes("popover")) {
    const left = parseFloat(node.style.left) || 0; const top = parseFloat(node.style.top) || 0;
    return { left, top, right: left + 360, bottom: top + 220, width: 360, height: 220 };
  }
  return { left: 620, top: 500, right: 780, bottom: 526, width: 160, height: 26 };
}
function makeEl(tag) {
  const node = {
    tagName: String(tag || "div").toUpperCase(), id: "", type: "", className: "", textContent: "", value: "", title: "",
    hidden: false, tabIndex: -1, dataset: {}, style: {}, attrs: {}, children: [], parentNode: null,
    _h: {}, _htmlSets: 0, scrollLeft: 0, scrollWidth: 0, clientWidth: 0, scrollHeight: 0, scrollTop: 0, onclick: null,
    appendChild(c) { if (!c) return c; if (c.parentNode) c.parentNode.removeChild(c); c.parentNode = node; node.children.push(c); return c; },
    removeChild(c) { const i = node.children.indexOf(c); if (i >= 0) { node.children.splice(i, 1); c.parentNode = null; } return c; },
    remove() { if (node.parentNode) node.parentNode.removeChild(node); },
    addEventListener(t, f, opts) { const cap = !!(opts === true || (opts && opts.capture)); (node._h[t] = node._h[t] || []).push({ fn: f, capture: cap }); },
    removeEventListener(t, f, opts) { const cap = !!(opts === true || (opts && opts.capture)); const a = node._h[t] || []; const i = a.findIndex((h) => h.fn === f && h.capture === cap); if (i >= 0) a.splice(i, 1); },
    setAttribute(k, v) { node.attrs[k] = String(v); },
    getAttribute(k) { return Object.prototype.hasOwnProperty.call(node.attrs, k) ? node.attrs[k] : null; },
    contains(n) { let cur = n; while (cur) { if (cur === node) return true; cur = cur.parentNode; } return false; },
    closest(sel) {
      if (sel !== "[data-tip]") throw new Error("smoke closest 只支持 [data-tip]: " + sel);
      let cur = node;
      while (cur) { if (cur.dataset && Object.prototype.hasOwnProperty.call(cur.dataset, "tip")) return cur; cur = cur.parentNode; }
      return null;
    },
    getBoundingClientRect() { return rectOf(node); },
    focus() {}, scrollBy() {}, setPointerCapture() {}, releasePointerCapture() {},
  };
  node.classList = {
    add(...cs) { const s = new Set(String(node.className).split(/\s+/).filter(Boolean)); cs.forEach((c) => s.add(c)); node.className = [...s].join(" "); },
    remove(...cs) { const s = new Set(String(node.className).split(/\s+/).filter(Boolean)); cs.forEach((c) => s.delete(c)); node.className = [...s].join(" "); },
    contains(c) { return String(node.className).split(/\s+/).includes(c); },
  };
  let html = "";
  Object.defineProperty(node, "innerHTML", {
    get() { return html; },
    set(v) {
      node._htmlSets += 1; html = String(v);
      for (const c of node.children) c.parentNode = null;
      node.children = [];
      if (html.indexOf("<svg") >= 0) { const svg = makeEl("svg"); const shape = makeEl("path"); svg.appendChild(shape); node.appendChild(svg); }
    },
  });
  Object.defineProperty(node, "firstChild", { get() { return node.children[0] || null; } });
  return node;
}

/* 浏览器事件顺序：doc capture → 根→target capture → target→根 bubble(+onclick) → doc bubble。 */
function fire(target, type, extra) {
  const ev = Object.assign({ type, target, currentTarget: null, defaultPrevented: false, _stopped: false,
    preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this._stopped = true; } }, extra || {});
  const dl = (docHandlers[type] || []).slice();
  for (const h of dl) { if (!h.capture) continue; h.fn(ev); if (ev._stopped) return ev; }
  const chain = []; for (let c = target; c; c = c.parentNode) chain.push(c);
  for (let i = chain.length - 1; i >= 0; i -= 1) {
    for (const h of ((chain[i]._h || {})[type] || []).slice()) { if (!h.capture) continue; h.fn(ev); if (ev._stopped) return ev; }
  }
  for (let i = 0; i < chain.length; i += 1) {
    const n = chain[i];
    for (const h of ((n._h || {})[type] || []).slice()) { if (h.capture) continue; h.fn(ev); if (ev._stopped) return ev; }
    if (type === "click" && typeof n.onclick === "function") { n.onclick(ev); if (ev._stopped) return ev; }
  }
  for (const h of dl) { if (h.capture) continue; h.fn(ev); if (ev._stopped) return ev; }
  return ev;
}
function fireWindow(type, ev) { for (const h of (gHandlers[type] || []).slice()) h.fn(ev); }
function menuSnap() { return menuRoot.children.map((n) => ({ cls: n.className, label: n.attrs["aria-label"] || "", text: textOf(n).slice(0, 70), connected: isConnected(n) })); }
function findAllByClass(root, cls) { return findAll(root, cls); }

/* ---------- 装配真实模块 ---------- */
let ui;
const state = { settings: { compact_at_percent: 70, compact_keep_percent: 15, compact_model: "" }, sessions: new Map(), activeSid: null };
let workLogResponse = { log: { head: null, commits: [], total: 0 } };
const calls = { workLog: 0, hub: 0 };
const api = async (method, url) => {
  if (String(url).indexOf("work_log") >= 0) { calls.workLog += 1; return workLogResponse; }
  return {};
};
const app = Object.assign({}, formatMod, {
  refreshState: async () => {}, act: () => {}, commandUrl: (name) => "/api/command/" + name,
  openSettingsHub: () => { calls.hub += 1; }, openPromptHistory: () => {}, openTerminal: () => {},
  openWorkHistory: () => {}, isBusy: () => false, openConfig: () => {},
});
ui = createUi(sandbox);
const printRoot = {}; printMod.mount(printRoot, { state });
Object.assign(app, printRoot);
const workRoot = {}; workMod.mount(workRoot, { doc, state, api, ui, app });
Object.assign(app, workRoot);
const statusRoot = {}; statusMod.mount(statusRoot, { g: sandbox, doc, state, api, ui, app });
Object.assign(app, statusRoot);

function makeSession(overrides) {
  const now = Math.floor(Date.now() / 1000);
  return Object.assign({
    sid: "s1", kind: "single", flows: false, auto: false, readonly: false, running: false, sending: false,
    thinking: { level: null, default_level: "high", label: "high", options: [{ id: "high", label: "high" }], note: "" },
    permission_label: "联网", permission_profile: "online", permission_narrowed: false, permission_parent: null,
    sandbox_capabilities: ["net_off", "net_public"],
    shell: { command: "echo hi", cwd: "/w", started_at: now - 5, finished_at: now - 2, elapsed_secs: 3, exit_code: 0, ok: true, status: "exit", output: "hi" },
    context: { prompt_tokens: 18000, completion_tokens: 432, total_tokens: 18432, window: 128000, exact: true },
    usage_totals: { calls: 3, prompt: 20000, completion: 1200, cache_read: 18000, cache_creation: 0 },
    context_freshness: false, freshness_keep_percent: 80, context_docs: ["AGENTS.md"],
    work: { head: { id: 7, author: "tester", time: now - 60, message: "初始提交" }, commits: [], total: 1 },
    workAt: 1, workError: "", workDirty: false, workLoading: false,
  }, overrides || {});
}
function showStatus(s) { state.sessions.set(s.sid, s); state.activeSid = s.sid; app.syncStatusbar(s); }
function resetOverlays() { ui.closePopover(); ui.closeMenu(); while (menuRoot.children.length) menuRoot.removeChild(menuRoot.children[0]); }
function chips() { return findAll(statusBox, "status-chip"); }
function chipByText(sub) { return chips().find((c) => textOf(c).includes(sub)) || null; }
function chipParts(chip) {
  const icons = chip.children.filter((c) => String(c.className).split(" ").includes("ui-icon"));
  const icon = icons[0] || null; const svg = icon && icon.children[0];
  const shape = (svg && svg.children[0]) || svg || icon || chip;
  const text = chip.children.find((c) => String(c.className).split(" ").includes("status-chip-text")) || chip;
  return { icon, svg, shape, text };
}
function pointerClick(chip, target, opts) {
  const o = opts || {};
  if (o.hover !== false) fire(target, "pointerover", { pointerType: "mouse" });
  fire(target, "pointerdown", { pointerType: "mouse", button: 0, clientX: 100, pointerId: 1 });
  fire(chip, "focusin");
  fire(target, "pointerup", { pointerType: "mouse", button: 0, clientX: 100, pointerId: 1 });
  fire(target, "click", { button: 0, clientX: 100 });
}

async function main() {
  /* ===== 1. 初始 6 个 chip：都有非空 data-tip 与 onclick，结构/文案保持 ===== */
  let s1 = makeSession(); showStatus(s1);
  let cs = chips();
  check("初始 6 个状态 chip", cs.length === 6, cs.map(textOf));
  check("每个 chip 带非空 data-tip 与 onclick", cs.every((c) => c.dataset.tip && typeof c.onclick === "function"), cs.map((c) => c.dataset.tip));
  check("chip 文案保持", /联网/.test(textOf(chipByText("联网"))) && /思考 high/.test(textOf(chipByText("思考"))) && /18\.4K tok · 14\.4%/.test(textOf(chipByText("tok"))), cs.map(textOf));
  check("带下箭头的仍是 context / tools（保持原调用形状）", chipByText("tok").children.length === 3 && chipByText("工具").children.length === 3 && chipByText("联网").children.length === 2, [chipByText("tok").children.length, chipByText("联网").children.length]);
  const bar1 = statusBox.children[0];
  const inner1 = bar1.children[1];
  const nodesBefore = inner1.children.slice();
  const ctxChip1 = chipByText("tok");
  const htmlSetsBefore = statusBox._htmlSets;
  inner1.scrollLeft = 77;

  /* ===== 2. 悬停 tip → 点击开详情 → 移到子元素 / 其它 data-tip / 空 data-tip：详情不掉 ===== */
  const cp1 = chipParts(ctxChip1);
  fire(cp1.shape, "pointerover", { pointerType: "mouse" });
  check("hover 图标先开 tip", menuRoot.children.length === 1 && String(menuRoot.children[0].className).includes("tip") && textOf(menuRoot.children[0]) === ctxChip1.dataset.tip, menuSnap());
  pointerClick(ctxChip1, cp1.shape);
  const detail = menuRoot.children[0];
  check("click 后开详情卡（tip 关掉、只剩 popover dialog）", menuRoot.children.length === 1 && String(detail.className).split(" ").includes("popover") && !String(detail.className).split(" ").includes("tip") && detail.attrs.role === "dialog" && detail.attrs["aria-label"] === "上下文用量", menuSnap());
  check("详情卡打开后 aria-expanded=true 且没有 tip", ctxChip1.getAttribute("aria-expanded") === "true" && !menuRoot.children.some((n) => String(n.className).includes("tip")), menuRoot.children.map((n) => n.className));
  // 鼠标从图标移到文字 span（真实浏览器会先 pointerout 再 pointerover；都在 chip 内）
  fire(cp1.shape, "pointerout", { relatedTarget: cp1.text, pointerType: "mouse" });
  fire(cp1.text, "pointerover", { pointerType: "mouse" });
  check("点后移到 chip 文字：详情不被顶掉、不弹 tip", detail.parentNode === menuRoot && menuRoot.children.length === 1 && menuRoot.children[0] === detail, menuSnap());
  // hover 其它 chip 的 data-tip
  const shellChip = chipByText("shell"); const sp = chipParts(shellChip);
  fire(sp.shape, "pointerover", { pointerType: "mouse" });
  check("详情打开时 hover 其它 chip：详情不动、不弹 tip", detail.parentNode === menuRoot && menuRoot.children.length === 1 && menuRoot.children[0] === detail, menuSnap());
  // hover 空 data-tip（composer 的 #btn-send）
  fire(sendBtn, "pointerover", { pointerType: "mouse" });
  check("空 data-tip 不弹 tip、也不关详情", detail.parentNode === menuRoot && menuRoot.children.length === 1 && menuRoot.children[0] === detail, menuSnap());
  // focusin 到别的 data-tip 元素
  fire(shellChip, "focusin");
  check("详情打开时 focusin 其它 data-tip：不顶掉详情", detail.parentNode === menuRoot && menuRoot.children.length === 1 && menuRoot.children[0] === detail, menuSnap());
  // 移出 chip / 失焦都不关（tip 才归 hideTip 管）
  fire(cp1.text, "pointerout", { relatedTarget: body, pointerType: "mouse" });
  fire(ctxChip1, "focusout");
  check("详情打开时 pointerout / focusout 不关闭详情", detail.parentNode === menuRoot && menuRoot.children.length === 1, menuSnap());

  /* ===== 3. 卡片内 data-tip 不关卡；popover-link 可点 ===== */
  const marks = findAllByClass(detail, "ctx-mark");
  const links = findAllByClass(detail, "popover-link");
  check("上下文卡内仍有 ctx-mark / popover-link 的 data-tip", marks.length === 1 && links.length === 1 && marks[0].dataset.tip.length > 0 && links[0].dataset.tip.length > 0, [marks.length, links.length]);
  fire(marks[0], "pointerover", { pointerType: "mouse" });
  fire(links[0], "pointerover", { pointerType: "mouse" });
  check("hover 卡片内 data-tip：详情不关、不弹 tip", detail.parentNode === menuRoot && menuRoot.children.length === 1 && menuRoot.children[0] === detail, menuSnap());
  fire(links[0], "click", { button: 0 });
  check("popover-link 可点：关闭详情并进设置中心「生成与上下文」", detail.parentNode === null && menuRoot.children.length === 0 && calls.hub === 1 && ctxChip1.getAttribute("aria-expanded") === "false", { hub: calls.hub, snap: menuSnap() });

  /* ===== 4. Esc / 点外面 / 点锚点语义不回归 ===== */
  pointerClick(ctxChip1, cp1.shape, { hover: false });
  let d2 = menuRoot.children[0];
  fire(body, "pointerdown", { button: 0, pointerType: "mouse" });
  check("点外面（body）关闭详情并 aria-expanded=false", d2.parentNode === null && menuRoot.children.length === 0 && ctxChip1.getAttribute("aria-expanded") === "false", menuSnap());
  fire(ctxChip1, "pointerdown", { button: 0, pointerType: "mouse" });
  pointerClick(ctxChip1, cp1.shape, { hover: false });
  d2 = menuRoot.children[0];
  fire(cp1.shape, "pointerdown", { button: 0, pointerType: "mouse" });
  check("按在锚点（chip 子节点）上不关详情", d2.parentNode === menuRoot && menuRoot.children.length === 1, menuSnap());
  fire(body, "keydown", { key: "Escape" });
  check("Esc 关闭详情并恢复 aria-expanded=false", d2.parentNode === null && menuRoot.children.length === 0 && ctxChip1.getAttribute("aria-expanded") === "false", menuSnap());

  /* ===== 5. 无先 hover（focusin 先于 click，键盘 / 触屏）：仍不因 pointerover 关掉 ===== */
  resetOverlays();
  {{ const chip = chipByText("tok"); const p = chipParts(chip);
    fire(chip, "focusin");
    check("focusin 单独开 tip", menuRoot.children.length === 1 && String(menuRoot.children[0].className).includes("tip"), menuSnap());
    fire(chip, "click", { button: 0 });
    const d = menuRoot.children[0];
    check("focusin→click：tip 关、详情开", menuRoot.children.length === 1 && String(d.className).includes("popover") && !String(d.className).includes("tip"), menuSnap());
    fire(p.text, "pointerover", { pointerType: "mouse" });
    check("focusin→click→pointerover 子元素：详情不被 tip 顶掉", d.parentNode === menuRoot && menuRoot.children.length === 1 && menuRoot.children[0] === d, menuSnap());
    ui.closePopover();
  }}

  /* ===== 6. 菜单：先收 tip、打开期间不弹 tip、不与 tip 并存、pointerover 不关菜单 ===== */
  resetOverlays(); showStatus(s1);
  {{ const perm = chipByText("联网"); const pp = chipParts(perm);
    pointerClick(perm, pp.shape);
    const snap = menuSnap();
    check("hover→click 权限 chip：只开 menu，不留 tip", menuRoot.children.length === 1 && String(menuRoot.children[0].className).includes("menu") && !menuRoot.children.some((n) => String(n.className).includes("tip")), snap);
    fire(pp.shape, "pointerover", { pointerType: "mouse" });
    fire(pp.text, "pointerover", { pointerType: "mouse" });
    check("菜单打开时 hover chip：不再弹 tip、菜单保留", menuRoot.children.length === 1 && String(menuRoot.children[0].className).includes("menu"), menuSnap());
    const other = chipByText("思考"); fire(chipParts(other).shape, "pointerover", { pointerType: "mouse" });
    check("菜单打开时 hover 其它 chip：不弹 tip、菜单保留", menuRoot.children.length === 1 && String(menuRoot.children[0].className).includes("menu"), menuSnap());
    fire(body, "pointerdown", { button: 0, pointerType: "mouse" });
    check("点外面关菜单", menuRoot.children.length === 0, menuSnap());
    fire(pp.shape, "pointerover", { pointerType: "mouse" });
    check("菜单关掉后 hover 恢复开 tip", menuRoot.children.length === 1 && String(menuRoot.children[0].className).includes("tip"), menuSnap());
    resetOverlays();
  }}

  /* ===== 7. 状态栏原地更新：同 sid 不换节点 / 不 innerHTML 清空 / scrollLeft 保留 / 文案 tip class 更新 ===== */
  resetOverlays();
  s1 = makeSession(); showStatus(s1);
  const nodes0 = chips();
  const barA = statusBox.children[0]; const innerA = barA.children[1];
  innerA.scrollLeft = 64;
  const htmlBefore = statusBox._htmlSets;
  // 先把上下文卡打开，接着刷新 context/usage_totals，验证同一张卡原地重绘
  {{ const chip = chipByText("tok"); pointerClick(chip, chipParts(chip).shape, { hover: false });
    const card = menuRoot.children[0];
    const bodyBefore = workRoot.contextCardOpen && workRoot.contextCardOpen.body;
    s1.context = { prompt_tokens: 30000, completion_tokens: 720, total_tokens: 30720, window: 128000, exact: true };
    s1.usage_totals = { calls: 5, prompt: 40000, completion: 2000, cache_read: 36000, cache_creation: 0 };
    s1.context_docs = ["AGENTS.md", "CLAUDE.md"];
    s1.shell = { command: "sleep 99", cwd: "/w", started_at: Math.floor(Date.now() / 1000) - 12, finished_at: null, elapsed_secs: 12, exit_code: null, status: null, ok: null, output: "", historical: false };
    app.syncStatusbar(s1);
    const chipAfter = chipByText("tok");
    check("同 sid 刷新复用同一批 chip 节点与 bar/inner", statusBox.children[0] === barA && statusBox.children[0].children[1] === innerA && chipAfter === chip && nodes0.every((n, i) => innerA.children[i] === n), { sameChip: chipAfter === chip });
    check("同 sid 刷新不 innerHTML 清空状态栏", statusBox._htmlSets === htmlBefore, [htmlBefore, statusBox._htmlSets]);
    check("原地更新保留横向 scrollLeft", innerA.scrollLeft === 64, innerA.scrollLeft);
    check("context 文案 / tip 原地更新", /30\.7K tok · 24\.0%/.test(textOf(chipAfter)) && /30\.7K \/ 128K tokens/.test(chipAfter.dataset.tip), { text: textOf(chipAfter), tip: chipAfter.dataset.tip });
    check("shell 文案原地更新为运行中", /shell 运行中 · 12 秒/.test(textOf(chipByText("shell"))), textOf(chipByText("shell")));
    check("上下文卡随刷新重绘（同一 popover / 同一 body，文案更新）", menuRoot.children[0] === card && card.parentNode === menuRoot && !!bodyBefore && workRoot.contextCardOpen.body === bodyBefore && /已用/.test(textOf(card)) && /30\.7K tokens/.test(textOf(card)) && /共 5 次模型调用/.test(textOf(card)) && /CLAUDE\.md/.test(textOf(card)), textOf(card).slice(0, 220));
    check("重绘后仍锚在同一 chip 且无 tip", chipAfter.getAttribute("aria-expanded") === "true" && !menuRoot.children.some((n) => String(n.className).includes("tip")), menuRoot.children.map((n) => n.className));
    fire(chipParts(chipAfter).text, "pointerover", { pointerType: "mouse" });
    check("重绘后 hover 子元素仍不关详情", menuRoot.children.length === 1 && menuRoot.children[0] === card, menuSnap());
    // usage_totals 再变一次（只有累计数变）→ 也重绘
    s1.usage_totals = { calls: 6, prompt: 52000, completion: 2400, cache_read: 46000, cache_creation: 0 };
    app.syncStatusbar(s1);
    check("usage_totals 变化也触发上下文卡重绘", /共 6 次模型调用/.test(textOf(card)) && /52K \/ 2\.4K/.test(textOf(card)), textOf(card).slice(0, 200));
  }}

  /* ===== 8. 槽位集合变化：就地增删（同一批 chip 节点尽量保留），不整栏重建；移除带卡片的 chip 会收卡 ===== */
  resetOverlays();
  {{ const before = chips(); const ctxBefore = chipByText("tok"); const shellBefore = chipByText("shell");
    s1.shell = null;
    app.syncStatusbar(s1);
    const after = chips();
    check("去掉 shell 槽位：只少 shell chip，其余节点保留", after.length === 5 && after.includes(ctxBefore) && !after.includes(shellBefore) && chipByText("tok") === ctxBefore, after.map(textOf));
    check("槽位增删也保留横向 scrollLeft", innerA.scrollLeft === 64, innerA.scrollLeft);
    s1.shell = { command: "echo back", cwd: "/w", started_at: Math.floor(Date.now() / 1000) - 1, finished_at: Math.floor(Date.now() / 1000), elapsed_secs: 1, exit_code: 0, ok: true, status: "exit", output: "back", historical: false };
    app.syncStatusbar(s1);
    check("加回 shell 槽位：原位新增，其余节点保留", chips().length === 6 && chips().includes(ctxBefore) && !!chipByText("shell") && innerA.scrollLeft === 64, chips().map(textOf));
  }}

  /* ===== 9. 切会话重建（A→B→A 不残留旧 chip / 旧数据），点击闭包指向当前 s ===== */
  resetOverlays();
  {{ const s2 = makeSession({ sid: "s2", context: { prompt_tokens: 900, completion_tokens: 100, total_tokens: 1024, window: 128000, exact: true }, work: { head: { id: 8, author: "B", time: Math.floor(Date.now() / 1000) - 30, message: "B 提交" }, commits: [], total: 1 } });
    const ctxChipA = chipByText("tok");
    state.sessions.set("s2", s2); state.activeSid = "s2"; app.syncStatusbar(s2);
    const innerB = statusBox.children[0].children[1];
    check("切到另一个会话：整栏重建（新 bar/inner、新 chip 节点）", innerB !== innerA && chipByText("tok") !== ctxChipA, { sameInner: innerB === innerA, sameChip: chipByText("tok") === ctxChipA });
    check("切到 B：chip 是 B 的文案", /1K tok · 0\.8%/.test(textOf(chipByText("tok"))) && /#8 work/.test(textOf(chipByText("work"))), chips().map(textOf));
    // 点击 B 的 context chip，弹的必须是 B 的数据
    {{ const bChip = chipByText("tok"); pointerClick(bChip, chipParts(bChip).shape, { hover: false });
      check("B 的 chip 点击弹 B 的上下文卡", /已用/.test(textOf(menuRoot.children[0])) && /1K tokens/.test(textOf(menuRoot.children[0])), textOf(menuRoot.children[0]).slice(0, 120));
      ui.closePopover();
    }}
    // 切回 A：必须重建回 A 的 chip（旧的 s.statusPrint 缓存不能让它早退）
    state.activeSid = "s1"; app.syncStatusbar(s1);
    const innerA2 = statusBox.children[0].children[1];
    check("切回 A：重建且显示 A 的文案（不残留 B）", innerA2 !== innerB && /30\.7K tok · 24\.0%/.test(textOf(chipByText("tok"))) && /#7 work/.test(textOf(chipByText("work"))) && !/1K tok/.test(textOf(statusBox)), chips().map(textOf));
    {{ const aChip = chipByText("tok"); pointerClick(aChip, chipParts(aChip).shape, { hover: false });
      check("切回 A 的 chip 点击弹 A 的上下文卡", /30\.7K tokens/.test(textOf(menuRoot.children[0])) && /共 6 次模型调用/.test(textOf(menuRoot.children[0])), textOf(menuRoot.children[0]).slice(0, 120));
      ui.closePopover();
    }}
  }}

  /* ===== 10. 滚动关闭策略：卡片内与 #stream（锚点在外）不关；锚点会跑的滚动仍关 ===== */
  resetOverlays(); state.activeSid = "s1"; app.syncStatusbar(s1);
  {{ const chip = chipByText("tok"); pointerClick(chip, chipParts(chip).shape, { hover: false });
    let d = menuRoot.children[0];
    fireWindow("scroll", { target: detailChild(d) });
    check("卡片自己的滚动不关闭", d.parentNode === menuRoot, menuSnap());
    fireWindow("scroll", { target: streamEl });
    check("#stream 滚动不关闭状态栏锚点的详情卡", d.parentNode === menuRoot && menuRoot.children.length === 1, menuSnap());
    fireWindow("scroll", { target: streamChild });
    check("#stream 子树的滚动也不关闭状态栏锚点的详情卡", d.parentNode === menuRoot && menuRoot.children.length === 1, menuSnap());
    fireWindow("resize", {});
    check("resize 只重定位不关闭", d.parentNode === menuRoot, menuSnap());
    // 状态栏自身横向滚动会让锚点跑：仍关
    fireWindow("scroll", { target: statusBox.children[0].children[1] });
    check("状态栏横向滚动（锚点会跑）仍关闭详情", d.parentNode === null && menuRoot.children.length === 0, menuSnap());
    // 锚点在 #stream 内：滚动会移动锚点 → 仍关
    const inStream = makeEl("button"); inStream.dataset.tip = "内部"; streamChild.appendChild(inStream);
    ui.popover(inStream, makeEl("div"), { label: "流内锚点" });
    check("锚点在 #stream 内的 popover 能打开", menuRoot.children.length === 1, menuSnap());
    fireWindow("scroll", { target: streamEl });
    check("锚点在 #stream 内时 #stream 滚动仍关闭（锚点会跑）", menuRoot.children.length === 0, menuSnap());
    streamChild.removeChild(inStream);
  }}

  /* ===== 11. 共享区首次打开：loadWork 完成后用当前 work chip 重开，不再掉到 (8,8) ===== */
  resetOverlays();
  {{ const now = Math.floor(Date.now() / 1000);
    const sw = makeSession({ sid: "sw", work: null, workAt: 0, shell: null });
    workLogResponse = { log: { head: { id: 9, author: "T", time: now - 20, message: "新提交" }, commits: [], total: 1 } };
    showStatus(sw);
    const wChip = chipByText("work");
    pointerClick(wChip, chipParts(wChip).shape, { hover: false });
    check("首次点共享区：先弹读取中占位卡", menuRoot.children.length === 1 && /正在读取/.test(textOf(menuRoot.children[0])), menuSnap());
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
    await new Promise((r) => setTimeout(r, 0));
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
    const finalCard = menuRoot.children[menuRoot.children.length - 1];
    check("共享区加载完只剩最终详情卡", menuRoot.children.length === 1 && !!finalCard && /新提交/.test(textOf(finalCard)), menuSnap());
    check("共享区首次开卡锚定当前 work chip（不落到 8,8）", finalCard.style.left === "620px" && finalCard.style.top === "272px" && isConnected(statusRoot.currentStatusChip("work")) && statusRoot.currentStatusChip("work") === wChip, { style: finalCard.style, chipConnected: isConnected(wChip), snap: menuSnap() });
    check("loadWork 后 work chip 原地更新文案（同一节点）", chipByText("work") === wChip && /#9 work/.test(textOf(wChip)), textOf(wChip));
    // 加载完成后的详情卡仍被 pinned 保护：hover chip 子元素不关
    fire(chipParts(wChip).text, "pointerover", { pointerType: "mouse" });
    check("共享区卡打开后 hover chip 不关", finalCard.parentNode === menuRoot && menuRoot.children.length === 1, menuSnap());
    ui.closePopover();
  }}

  /* ===== 12. 状态栏隐藏（无会话 / 非活跃）清空，旧卡片收掉 ===== */
  resetOverlays();
  {{ state.activeSid = "s1"; app.syncStatusbar(s1); const chip = chipByText("tok"); pointerClick(chip, chipParts(chip).shape, { hover: false });
    state.activeSid = null; app.syncStatusbar(null);
    check("无活跃会话：状态栏隐藏清空、详情卡收掉", statusBox.classList.contains("hidden") && statusBox.children.length === 0 && menuRoot.children.length === 0, { hidden: statusBox.classList.contains("hidden"), menu: menuSnap() });
  }}

  /* ===== 13. 策略没声明网络能力（无沙箱）＝完全信任：不显示网络档位 chip ===== */
  resetOverlays();
  {{ const sNoNet = makeSession({ sid: "s-nonet", sandbox_capabilities: [] });
    showStatus(sNoNet);
    check("无网络能力：不显示网络档位 chip", !chipByText("联网") && !chips().some((c) => textOf(c).includes("联网")), chips().map(textOf));
    check("无网络能力：其余 chip 不受影响（5 个）", chips().length === 5, chips().map(textOf));
    state.sessions.delete("s-nonet");
  }}

  if (fails.length) {
    for (const f of fails) console.log("FAIL " + f);
    console.log("STATUS-BAR-SMOKE-FAIL（" + fails.length + " 条）");
    process.exit(1);
  }
  console.log("STATUS-BAR-SMOKE-OK");
  process.exit(0);
}
function detailChild(d) { return (d.children && d.children[0]) || d; }
main().catch((e) => { console.log("FAIL 异常：" + ((e && e.stack) || e)); console.log("STATUS-BAR-SMOKE-FAIL"); process.exit(2); });