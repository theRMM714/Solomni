/* 目的：外壳会话域通信冒烟——同读合并、乱序丢弃、切会话/关闭保护、可见时低频兜底只走 /api/session-state。
 * 用法：node src/presentation/web/assets/app/features/shell/shell.smoke.cjs
 * 输出 SHELL-SMOKE-OK / FAIL。 */
const stateStore = require("../../stores/state.js");
const shell = require("./shell.js");

const fails = [];
function check(name, cond, extra) {
  if (!cond) fails.push(name + (extra === undefined ? "" : " :: " + JSON.stringify(extra)));
}

function makeEl(tag) {
  const el = {
    tag: tag || "div", className: "", textContent: "", title: "", value: "",
    children: [], attrs: {}, dataset: {}, style: {}, innerHTML: "",
    classList: {
      add(c) { if (!this.contains(c)) el.className = (el.className + " " + c).trim(); },
      remove(c) { el.className = el.className.split(/\s+/).filter((x) => x && x !== c).join(" "); },
      contains(c) { return el.className.split(/\s+/).includes(c); },
    },
    addEventListener() {}, appendChild(c) { el.children.push(c); return c; },
    setAttribute(k, v) { el.attrs[k] = String(v); },
    getAttribute(k) { return Object.prototype.hasOwnProperty.call(el.attrs, k) ? el.attrs[k] : null; },
  };
  return el;
}
const els = new Map();
const docHandlers = {};
const doc = {
  hidden: false,
  querySelector(sel) { if (!els.has(sel)) els.set(sel, makeEl(sel)); return els.get(sel); },
  createElement(tag) { return makeEl(tag); },
  addEventListener(t, f) { (docHandlers[t] = docHandlers[t] || []).push(f); },
};
const timers = [];
let timerSeq = 0;
const g = {
  navigator: { onLine: true },
  addEventListener() {},
  setTimeout(fn, ms) { const id = ++timerSeq; timers.push({ id, fn, ms }); return id; },
  clearTimeout(id) { const i = timers.findIndex((t) => t.id === id); if (i >= 0) timers.splice(i, 1); },
};

const state = stateStore.createState();
const pending = [];
const urls = [];
function api(fetchMethod, url) {
  urls.push(fetchMethod + " " + url);
  return new Promise((resolve, reject) => { pending.push({ method: fetchMethod, url, resolve, reject }); });
}
function take(part) {
  const i = pending.findIndex((p) => p.url.indexOf(part) === 0);
  return i >= 0 ? pending.splice(i, 1)[0] : null;
}
function settle(entry, data) {
  const i = pending.indexOf(entry);
  if (i >= 0) pending.splice(i, 1);
  entry.resolve(data);
}
const ui = {
  notice() {}, closePopover() {}, callout() { return makeEl("div"); },
  icon() { return makeEl("span"); }, popover() {},
};
const rendered = { history: 0, tabs: 0, main: 0, status: 0, gate: 0 };
const app = {
  setupSidebar() {},
  renderSidebar() {},
  renderHistory() { rendered.history += 1; },
  renderTabs() { rendered.tabs += 1; },
  renderStream() {},
  renderMain() { rendered.main += 1; },
  renderGate() { rendered.gate += 1; },
  syncStatusbar() { rendered.status += 1; },
  syncTyping() {},
  syncSendButton() {},
  syncComposer() {},
  hydrateHistory() {},
  activeSession() { return state.sessions.get(state.activeSid); },
  trimAlign() {},
  applyLines() {},
  resetForReconnect() {},
  invalidateSessionReads() { root.invalidateSessionReads(); },
};
const retries = [];
const eventStream = { run: async () => {}, prime() {}, retryNow(reason) { retries.push(reason); } };
const root = {};
process.on("unhandledRejection", (e) => { console.error("UNHANDLED", e); process.exit(1); });
shell.mount(root, {
  g, doc, state, stores: stateStore, api, ui, app,
  createWsStream: () => eventStream,
});

const ticks = async (n = 4) => { for (let i = 0; i < n; i += 1) await Promise.resolve(); };

// 初始画面：两条会话，a 在跑，b 不在。
(async () => {
state.historyVersion = 10;
state.history = [{ name: "a" }, { name: "b" }];
state.historyDamaged = [];
state.views = new Map([
  ["a", { sid: "a", running: true, run: "active", usage_totals: { calls: 1 }, pending: null }],
  ["b", { sid: "b", running: false, run: "active", usage_totals: { calls: 1 }, pending: null }],
]);
state.running = new Set(["a"]);
state.sessions = new Map();

// 1) 同一 sid/since 的并发读取合并成一个请求与同一个 Promise。
const p1 = root.refreshSessionState("a");
const p2 = root.refreshSessionState("a");
check("同 sid 同版本并发读取合并", p1 === p2);
await ticks();
const same = pending.filter((p) => p.url.indexOf("/api/session-state") === 0);
check("同读只发一个请求", same.length === 1 && same[0].url === "/api/session-state?since=10&sid=a", urls);
settle(same[0], {
  history_version: 10, sid: "a", found: true, known: true,
  sessions: [{ sid: "a", running: true, run: "active", usage_totals: { calls: 2 }, pending: null }],
});
await Promise.all([p1, p2]);
check("合并响应只应用一次且更新该会话", state.views.get("a").usage_totals.calls === 2 && rendered.history === 0);

// 2) 乱序响应：后发的 scoped 读取先回，先发的无 sid 列表旧响应后回也必须丢弃。
const oldList = root.refreshSessionState(null);
const newer = root.refreshSessionState("a");
await ticks();
const scopedReq = pending.find((p) => p.url.indexOf("sid=a") > 0);
settle(scopedReq, {
  history_version: 10, sid: "a", found: true, known: true,
  sessions: [{ sid: "a", running: true, run: "active", usage_totals: { calls: 3 }, pending: null }],
});
await newer;
const listReq = pending.find((p) => p.url === "/api/session-state?since=10");
settle(listReq, {
  history_version: 10,
  sessions: ["a", "b"].map((sid) => ({ sid, running: sid === "a", run: "active", usage_totals: { calls: 1 }, pending: null })),
});
await oldList;
check("乱序旧列表响应只保护较新 scoped 实体，不整体丢弃列表", state.views.get("a").usage_totals.calls === 3 && state.views.get("b").usage_totals.calls === 1, state.views);

// 2b) 旧 scoped 响应不能覆盖较新的无 sid 列表实体（按作用域 / 实体合并）。
const oldScoped = root.refreshSessionState("b");
await ticks();
const oldScopedReq = pending.find((p) => p.url.indexOf("sid=b") > 0);
const freshList = root.refreshSessionState(null);
await ticks();
const freshListReq = pending.find((p) => p.url === "/api/session-state?since=10");
settle(freshListReq, {
  history_version: 10,
  sessions: [
    { sid: "a", running: true, run: "active", usage_totals: { calls: 4 }, pending: null },
    { sid: "b", running: false, run: "active", usage_totals: { calls: 7 }, pending: null },
  ],
});
await freshList;
settle(oldScopedReq, { history_version: 10, sid: "b", found: true, known: true, sessions: [{ sid: "b", running: false, run: "active", usage_totals: { calls: 1 }, pending: null }] });
await oldScoped;
check("旧 scoped 响应不能覆盖较新的列表实体", state.views.get("b").usage_totals.calls === 7, state.views.get("b"));

// 3) 切换到别的会话后，迟到的旧请求不改活动会话、不抢状态栏；关闭的会话不被 scoped 响应重开。
state.sessions.set("b", { sid: "b", running: false, running_known: true, lines: [] });
state.activeSid = "b";
const lateScoped = root.refreshSessionState("a");
await ticks();
const lateReq = pending.find((p) => p.url.indexOf("sid=a") > 0);
const statusBefore = rendered.status;
state.sessions.delete("a");
settle(lateReq, {
  history_version: 10, sid: "a", found: true, known: true,
  sessions: [{ sid: "a", running: true, run: "active", usage_totals: { calls: 9 }, pending: null }],
});
await lateScoped;
check("切会话后旧响应不改活动选择", state.activeSid === "b");
check("旧响应不重开已关闭会话", !state.sessions.has("a"));
check("非活动会话更新不碰状态栏", rendered.status === statusBefore);

// 4) 版本水位变化 / 主动作废旧响应：低版本响应不能落进状态。
const stale = root.refreshSessionState("b");
await ticks();
const staleReq = pending.find((p) => p.url.indexOf("sid=b") > 0);
state.historyVersion = 11;
settle(staleReq, { history_version: 10, sid: "b", found: false, known: true, sessions: [] });
await stale;
check("低于当前水位的响应被丢弃", state.views.get("b").usage_totals.calls === 7, state.views.get("b"));
state.historyVersion = 10; // 回到 10 供后续兜底 URL 断言
const invalidated = root.refreshSessionState("a");
await ticks();
const killedReq = pending.find((p) => p.url.indexOf("sid=a") > 0);
root.invalidateSessionReads();
settle(killedReq, { history_version: 10, sid: "a", found: true, known: true, sessions: [{ sid: "a", running: true, usage_totals: { calls: 42 } }] });
await invalidated;
check("作废后的旧响应不写状态", !state.views.has("a") || state.views.get("a").usage_totals.calls !== 42);

// 4b) 未知 sid：带 sid 查询回报“不在列表也不在历史”，触发一次无 sid 会话域读取发现新会话（仍不拉整份 state）。
state.activeSid = null;
const unknown = root.refreshSessionState("ghost");
await ticks();
const ghostReq = pending.find((p) => p.url.indexOf("sid=ghost") > 0);
check("未知 sid 先做 scoped 轻量查询", !!ghostReq, urls);
settle(ghostReq, { history_version: 10, sid: "ghost", found: false, known: false, sessions: [] });
await unknown;
await ticks(6);
const discover = pending.find((p) => p.url === "/api/session-state?since=10");
check("未知 sid 触发无 sid 的会话域列表读取", !!discover, urls);
settle(discover, {
  history_version: 11,
  history: [{ name: "new", parent: null, done: false, run: "active" }],
  history_damaged: [],
  sessions: [{ sid: "new", running: true, run: "active", usage_totals: { calls: 0 }, pending: null }],
});
await ticks(8);
check("会话域列表发现新会话并推进历史水位", state.historyVersion === 11 && state.sessions.has("new"));
check("未知 sid 的读取没有回退到整份 /api/state", !urls.includes("GET /api/state"));

// 5) 页面可见时的低频兜底只拉 /api/session-state；隐藏时跳过；恢复可见立即轻量对账。
state.loaded = true;
state.activeSid = null;
shell.start();
await ticks();
const stateReq = take("/api/state");
check("启动仍走整份 /api/state", !!stateReq);
settle(stateReq, {
  modules: [], providers: [], models: [], agents: [], agent_tools: [], workspaces: [],
  history_version: 11, history: [], history_damaged: [], sessions: [],
  settings: { check_updates: false },
});
await ticks(8);
const fallback = timers.filter((t) => t.ms >= 10000);
check("启动后安排低频会话域兜底定时器", fallback.length >= 1, timers.map((t) => t.ms));
const beforeStateCalls = urls.filter((u) => u === "GET /api/state").length;
const historyRendersBefore = rendered.history;
fallback[fallback.length - 1].fn();
await ticks();
const timerRead = pending.find((p) => p.url.indexOf("/api/session-state") === 0);
check("兜底定时器只调用 /api/session-state", !!timerRead, urls);
check("兜底不重新拉整份 /api/state", urls.filter((u) => u === "GET /api/state").length === beforeStateCalls);
if (timerRead) settle(timerRead, {
  history_version: 12,
  history: [{ name: "external", parent: null, done: true, run: "active" }],
  history_damaged: [{ name: "broken", path: "broken/meta.yaml", error: "坏了" }],
  sessions: [],
});
await ticks(8);
const domainRead = pending.find((p) => p.url.indexOf("/api/domain-state") === 0);
check("兜底定时器也调用 /api/domain-state", !!domainRead, urls);
if (domainRead) settle(domainRead, { workspace_version: 2, registry_version: 2, registry_error: "登记处坏了", modules_version: 2, modules_error: "模块坏了", workspaces: [{ id: "ext-ws" }], providers: [{ id: "ext-p" }], modules: [], services: [], mcp_connections: [], vault: "unlocked" });
await ticks(8);
check("域读取合并工作区 / 登记处 / 模块版本与错误态且不拉整份 state", state.workspaceVersion === 2 && state.registryVersion === 2 && state.registryError === "登记处坏了" && state.modulesVersion === 2 && state.modulesError === "模块坏了" && state.workspaces[0].id === "ext-ws" && urls.filter((u) => u === "GET /api/state").length === beforeStateCalls, { state: { w: state.workspaceVersion, r: state.registryVersion, m: state.modulesVersion, re: state.registryError }, urls });
check("兜底读取能把外部新增/损坏会话带进侧栏历史并推进水位",
  state.historyVersion === 12 && state.history[0].name === "external"
  && state.historyDamaged[0].name === "broken" && rendered.history > historyRendersBefore);
const beforeHidden = urls.length;
const hiddenTimer = timers.filter((t) => t.ms >= 10000).slice(-1)[0];
doc.hidden = true;
if (hiddenTimer) hiddenTimer.fn();
await ticks();
check("页面隐藏时兜底不发请求", urls.length === beforeHidden, urls.slice(beforeHidden));
const beforeVisible = urls.length;
doc.hidden = false;
(docHandlers.visibilitychange || []).forEach((fn) => fn());
await ticks();
const visibleReq = pending.find((p) => p.url.indexOf("/api/session-state") === 0);
check("恢复可见立即做一次轻量会话域对账", !!visibleReq && urls.length > beforeVisible, urls.slice(beforeVisible));
check("恢复可见仍不拉整份 /api/state", urls.filter((u) => u === "GET /api/state").length === beforeStateCalls);
if (visibleReq) settle(visibleReq, { history_version: 11, sessions: [] });
await ticks(8);
check("恢复可见也会重试事件流", retries.includes("visible"));

if (fails.length) {
  for (const f of fails) console.log("FAIL " + f);
  console.log("SHELL-SMOKE-FAIL");
  process.exit(1);
}
console.log("SHELL-SMOKE-OK");
})();
