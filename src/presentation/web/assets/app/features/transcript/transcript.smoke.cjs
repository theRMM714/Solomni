/* 冒烟：转录的纯逻辑——行映射、轮合成、事件吸收（重置快照 / 水位 / 裁剪重对齐）。
 * 用法：node src/presentation/web/assets/app/features/transcript/transcript.smoke.cjs
 *   输出 TRANSCRIPT-SMOKE-OK / FAIL。
 * 盯的契约：行身份全读结构化字段；流式块按到达顺序累积、绝不丢；
 *   重置快照按「重置快照后的活动视图」整体重建；水位以下的批次丢掉而不是重放；裁剪后按历史重新对齐并作废实时运行态；
 *   状态对账不挡事件队列（批次先吸收上屏，对账在后台）；权威行替换乐观回显走定点路径，定稿容器不整帧重建。 */
const fs = require("fs");
const path = require("path");
const model = require("./model.js");
const events = require("./events.js");
const scroll = require("./scroll.js");
const flow = require("../flow/flow.js");
const partsMod = require("./parts.js");
const turnMod = require("./turn.js");
const { boxes } = require("./dom.js");
const { createWsStream } = require("../../core/ws.js");

async function main() {

const fails = [];
const check = (ok, name) => { if (!ok) fails.push(name); };

/* ---------- 行映射：种类 → 样式，身份只从字段来 ---------- */
const tool = model.lineParts({ kind: "tool", speaker: "甲", tool: { speaker: "乙" }, reply: 3 })[0];
check(tool.cls === "tool" && tool.who === "乙" && tool.text === "" && tool.reply === 3, "工具行取视图里的说话人");

/* ---------- 工具卡配色：成败看 ok，注意事项看 severity（成功 warning 才是黄） ---------- */
check(partsMod.toolTone({ ok: true, severity: "info" }).cls === "ok", "成功且 info → 绿");
check(partsMod.toolTone({ ok: true, severity: "warning" }).cls === "warn", "成功但 warning → 黄");
check(partsMod.toolTone({ ok: false, severity: "warning" }).cls === "bad", "失败即使 warning → 红");
check(partsMod.toolTone({ ok: false, severity: "error" }).cls === "bad", "失败且 error → 红");
check(partsMod.toolTone({ ok: true, severity: "error" }).cls === "bad", "成功但 error → 红");

const compacted = model.lineParts({ kind: "compacted", line: "摘要", payload: { up_to: 12 } })[0];
check(compacted.cls === "sys compacted" && compacted.who === "压缩"
  && compacted.text.indexOf("第 12 行之前已压成摘要") === 0, "压缩行：身份与正文分开");

// 核心写下的记录行（计划 / 验收清单 / 交付）：同一个 notice 种类，有说话人 = 署名的记录。
const rec = model.lineParts({ kind: "notice", speaker: "核心整理", line: "- 做事" })[0];
check(rec.cls === "sys notice record" && rec.who === "核心整理" && rec.text === "- 做事", "记录行带署名");
check(model.lineParts({ kind: "notice", line: "提示" })[0].cls === "sys notice", "无署名的提示行");
check(model.lineParts({ kind: "system", line: "x" })[0].cls === "sys system", "system 行");
check(model.lineParts({ line: "x", system: true })[0].cls === "sys system", "system 标志行");
const round = model.lineParts({ kind: "round", speaker: "轮次", line: "2" })[0];
check(round.cls === "sys round" && round.text === "轮次 2" && round.who === "", "轮次分隔行：身份与正文分开");
check(model.lineParts({ kind: "user", line: "做吧" })[0].who === "用户", "用户行");
check(model.lineParts({ line: "同意", verb: "agree" })[0].cls === "ok", "同意行");
check(model.lineParts({ line: "先撤", verb: "leave" })[0].cls === "sys", "离席行");
check(model.lineParts({ line: "追问", verb: "ask" })[0].cls === "plan", "追问行");
const deg = model.lineParts({ line: "正文", speaker: "甲", verb: "agree", degraded: true })[0];
check(deg.cls === "sys" && deg.who.indexOf("信封缺失") > 0, "降级行标在身份上");

/* ---------- 轮合成：正文跳过工具行，思维链按首次出现去重 ---------- */
const parts = [
  { id: 1, cls: "line", text: "第一段" },
  { id: 2, cls: "tool", text: "", reasoning: "想一想" },
  { id: 3, cls: "line", text: "  " },
  { id: 4, cls: "ok", text: "第二段", reasoning: "想一想" },
];
check(model.turnWorthy(parts[0]) && !model.turnWorthy({ id: "x", cls: "line" }), "只有带数字 id 的发言进轮");
check(model.turnKey({ reply: 5 }) === "R5" && model.turnKey({ id: 9 }) === "K9", "轮键优先 reply");
check(model.turnText(parts) === "第一段\n\n第二段", "正文跳过工具与空行");
check(model.turnReasoning(parts) === "想一想", "思维链去重且不跳过工具行");

/* ---------- 回合切分：一次触发到收尾算一个回合，每回合的末条助手正文留在折叠外面 ---------- */
const seq = [
  { id: 0, cls: "sys system", text: "会话说明" },
  { id: 1, cls: "user", text: "做吧" },
  { id: 2, cls: "line", text: "好" },
  { id: 3, cls: "tool", text: "" },
  { id: 4, cls: "line", text: "做完了" },
  { id: 5, cls: "user", text: "再改一处" },
  { id: 6, cls: "line", text: "改好了" },
];
const loops = model.loopsOf(seq);
check(loops.length === 3, "回合数按触发算，不按回复算");
check(loops[0].key === "L0" && loops[0].parts.length === 1, "首个触发之前的行自成一回合");
check(loops[1].key === "L1" && loops[1].parts.length === 4, "用户发言到下一次发言算一个回合");
check(loops[1].tail && loops[1].tail.id === 4, "末条是助手正文就留在折叠外面");
check(loops[2].tail && loops[2].tail.text === "改好了", "每个回合各留自己的末条");
check(model.loopsOf([{ id: 7, cls: "user", text: "x" }, { id: 8, cls: "tool", text: "" }])[0].tail === null,
  "末条是工具卡就整回合折进去");
check(model.loopStarts({ cls: "sys system", task: true }), "核心派发的任务行开回合");
check(!model.loopStarts({ cls: "line", text: "继续" }), "「继续」不落行，并进当前回合");
check(model.loopsOf([{ id: 9, cls: "user", text: "x" }, { id: 10, cls: "sys round", text: "轮次 2" }, { id: 11, cls: "line", text: "y" }]).length === 2,
  "讨论的轮次分隔行也开回合");

/* ---------- 事件吸收：装配一个假 app，只验数据侧 ---------- */
const state = { sessions: new Map(), activeSid: null, nodeBySid: new Map() };
const calls = { renderStream: 0, renderAll: 0, tick: 0, refresh: 0, full: 0, sids: [], history: 0 };
const api = async (method, url) => {
  if (url.indexOf("/api/history/") === 0) {
    calls.history += 1;
    return { head: 7, events: [{ type: "transcript", lines: [{ id: 1, kind: "user", line: "活过来了" }] }], live: [] };
  }
  return {};
};
const app = {
  flowApply: flow.flowApply,
  renderStream: () => { calls.renderStream += 1; },
  renderAll: () => { calls.renderAll += 1; },
  scheduleLiveTick: () => { calls.tick += 1; },
  refreshState: async () => { calls.full += 1; },
  refreshSessionState: async (sid) => { calls.refresh += 1; calls.sids.push(sid); },
  activeSession: () => state.sessions.get(state.activeSid),
};
events.mount({}, { g: {}, doc: {}, state, stores: {}, api, ui: {}, app });

const mkSession = (sid) => {
  const s = {
    sid, lines: [], live: [], pending: null, fold: {}, scroll: {}, sending: false, done: false,
    running: false, working: null, running_known: false, workDirty: false, readonly: false,
  };
  state.sessions.set(sid, s);
  return s;
};
const s1 = mkSession("s1");
state.activeSid = "s1";

/* ---------- 流程视图：节点进度只进流程快照，不进转录 ---------- */
const sf = mkSession("sf");
events.absorb(sf, { type: "plan_review", chain: { nodes: [{ id: "n1-1", title: "做 X", assignee: "甲", status: "pending", sub_session: "sf--a" }] } });
check(sf.flow && sf.flow.nodes.length === 1 && sf.flow.nodes[0].status === "pending", "方案审查给出整条链");
events.absorb(sf, { type: "node_started", node: "n1-1", sid: "sf--a", assignee: "甲" });
check(sf.flow.nodes[0].status === "running" && sf.flow.nodes[0].sid === "sf--a", "开工把节点置为进行中");
events.absorb(sf, { type: "report", id: "n1-1", rework: 1, text: "做完了" });
check(sf.flow.nodes[0].status === "done" && sf.flow.nodes[0].rework === 1, "回报把节点置为完成并记返工");
events.absorb(sf, { type: "review", items: [{ item: "做 X", status: "pass" }, { item: "做 Y", status: "fail" }], raw: "" });
check(sf.flow.review.pass === 1 && sf.flow.review.total === 2, "验收清单汇总到流程结论");
events.absorb(sf, { type: "delivery", ok: false });
check(sf.flow.delivery && sf.flow.delivery.ok === false, "交付结论进流程快照");
check(sf.lines.length === 0, "节点进度不进转录");
events.applySnapshot(sf, []);
check(sf.flow === null, "重置快照清空旧的流程快照");

check(events.absorb(s1, { type: "notice", text: "提示" }) === false, "系统提示要整帧重建");
check(s1.lines.length === 1 && s1.lines[0].cls === "sys", "系统提示进转录");

events.absorb(s1, { type: "transcript", lines: [{ id: 1, kind: "user", line: "先这样" }] });
check(s1.lines.length === 2 && s1.lines[1].cls === "user" && s1.lines[1].text === "先这样", "权威行替换乐观回显、系统行保留");

events.absorb(s1, { type: "delta", kind: "start" });
events.absorb(s1, { type: "delta", kind: "text", text: "半句" });
events.absorb(s1, { type: "delta", kind: "text", text: "补上" });
events.absorb(s1, { type: "tool_call", name: "read" });
events.absorb(s1, { type: "delta", kind: "start" });
events.absorb(s1, { type: "delta", kind: "text", text: "第二轮" });
check(s1.live.length === 3, "多轮模型调用各占一块，不丢不并");
check(s1.live[0].segments.length === 1 && s1.live[0].segments[0].text === "半句补上", "同种流式分片累积");
check(s1.live[1].kind === "tool" && s1.live[2].kind === "msg", "工具卡插在轮与轮之间");
check(s1.live[0].key !== s1.live[2].key, "每轮流式块键唯一");

events.absorb(s1, { type: "working", agent: "甲" });
check(s1.running === true && s1.working === "甲" && s1.running_known === true, "运行态以事件为准");
events.absorb(s1, { type: "ended" });
check(s1.done === true && s1.running === false && s1.live.length === 0, "结束事件收掉流式块");

events.absorb(s1, { type: "usage", total_tokens: 5, window: 9 });
check(s1.context.total_tokens === 5 && s1.context.window === 9, "用量只更新状态栏，不进转录（窗口记在 window，不是 g）");
check(events.progress.needState === true && events.progress.needSids.has('s1'), "每条 usage 都置位该会话的对账，由会话域轻量端点带回最新 usage_totals");

/* ---------- 协作的裁决事实不自造行：计划 / 验收清单 / 交付由后端落成带 id 的行 ---------- */
const sx = mkSession("sx");
for (const ev of [
  { type: "discussion_done", round: 3, over_cap: true },
  { type: "plan", text: "方案" },
  { type: "review", items: [{ item: "甲", status: "pass" }], raw: "原文" },
  { type: "delivery", ok: true, over_rework: false },
]) events.absorb(sx, ev);
check(sx.lines.length === 0, "协作事件不造转录行（事实只来自后端落下的行）");

/* ---------- 重置快照：按重置快照后的活动视图整体重建 ---------- */
s1.lines = [{ cls: "line", text: "旧的" }];
s1.pending = { id: "p" };
events.absorb(s1, { type: "snapshot", events: [{ type: "transcript", lines: [{ id: 2, kind: "user", line: "重来" }] }] });
check(s1.lines.length === 1 && s1.lines[0].text === "重来", "重置快照清空旧视图并重建");
check(s1.pending === null && s1.forceFull === true && s1.readonly === false, "重置快照撤掉裁决卡并要求整帧重建");

/* ---------- 批次应用：水位以下丢掉、未知会话置对账、合流未定先攒着 ---------- */
let progress = events.progress;
check(events.applyBatch(3, "nope", []) === "none" && progress.needState === true && progress.needAll === true, "未知会话不动，只置无 sid 的会话域列表对账");

const s2 = mkSession("s2");
s2.floor = 5;
check(events.applyBatch(5, "s2", [{ type: "notice", text: "旧" }]) === "none" && s2.lines.length === 0, "水位以下的批次丢掉");
check(events.applyBatch(6, "s2", [{ type: "notice", text: "新" }]) === "full" && s2.lines.length === 1, "水位之上的批次照常应用");

const s3 = mkSession("s3");
s3.hydrating = true;
check(events.applyBatch(9, "s3", [{ type: "notice", text: "早到" }]) === "none", "合流未定先返回 none");
check(s3.buffer.length === 1 && s3.buffer[0].seq === 9, "合流未定的批次先攒着");

/* ---------- 裁剪重对齐：跳号 → 水位前移、作废实时运行态、按历史重放 ---------- */
progress.seq = 2;
s2.running_known = true;
await events.trimAlign(2);
check(progress.seq === 2, "没跳号的重对齐不动水位");

await events.trimAlign(9);
check(progress.seq === 8, "裁剪后水位跳到还留着的起点之前");
check(s2.running_known === false, "裁剪作废所有会话的实时运行态");
check(calls.history === 1 && calls.renderStream === 1, "裁剪后按历史重放并重画");
check(s1.floor === 7, "重放顺带刷新合流水位");
check(s1.lines.length === 1 && s1.lines[0].text === "活过来了", "重放重建转录");

/* ---------- 高频事件只走会话域轻量对账：usage / shell / 流式都不得触发整份 /api/state ---------- */
calls.refresh = 0; calls.full = 0; calls.sids.length = 0;
events.progress.needState = false; events.progress.needAll = false; events.progress.needSids.clear(); events.progress.at = Date.now();
await events.applyLines([{ seq: 8, sid: "s1", events: [{ type: "usage", total_tokens: 7 }] }]);
check(calls.refresh === 1 && calls.sids[0] === "s1" && calls.full === 0,
  "usage 只触发该会话的轻量读取，不拉整份 /api/state");
await events.applyLines([{ seq: 9, sid: "s2", events: [{ type: "tool_call", name: "shell", module: "", speaker: "a", ok: true, args: "{}", output: "" }] }]);
check(calls.refresh === 2 && calls.sids[1] === "s2" && calls.full === 0,
  "shell 工具事件只触发该会话的轻量读取");
await events.applyLines([{ seq: 10, sid: "s2", events: [{ type: "delta", kind: "start" }] }]);
events.progress.at = Date.now() - 3001; // 跨过 3 秒兜底：仍只允许会话域轻量读取
await events.applyLines([{ seq: 11, sid: "s2", events: [{ type: "delta", kind: "start" }] }]);
check(calls.full === 0 && calls.refresh === 3 && calls.sids[2] === null,
  "流式期间的 3 秒兜底只走无 sid 会话域轻量读取");
// 命令动作收尾只置对账位：下一批事件到达时仍只走会话域轻量端点，不拉整份 /api/state。
calls.refresh = 0; calls.full = 0; calls.sids.length = 0;
events.markNeedState();
await events.applyLines([{ seq: 12, sid: "s2", events: [{ type: "delta", kind: "start" }] }]);
check(calls.refresh === 1 && calls.sids[0] === null && calls.full === 0,
  "命令回合收尾的置位只触发会话域轻量对账");

/* ---------- 批次渲染粒度：纯流式只排合并渲染，定稿整帧重建 ---------- */
const before = { tick: calls.tick, full: calls.renderAll };
await events.applyLines([{ seq: 10, sid: "s2", events: [{ type: "delta", kind: "start" }] }]);
check(calls.tick === before.tick + 1 && calls.renderAll === before.full, "纯流式增量只排合并渲染");
await events.applyLines([{ seq: 11, sid: "s2", events: [{ type: "notice", text: "定稿" }] }]);
check(calls.renderAll === before.full + 1, "定稿事件整帧重建");

/* ---------- 事件队列：状态对账在途不挡后续批次的吸收与上屏（core/ws.js 的 lineQueue 只等 applyLines） ---------- */
// 对账悬挂在一个手动放行的闸门上；真实 shell.js 里它排成串行队列，这里只验「批次不等它」。
const gates = [];
app.refreshSessionState = (sid) => { calls.refresh += 1; calls.sids.push(sid); return new Promise((resolve) => gates.push(resolve)); };
app.eventError = (e) => fails.push("后台对账出错：" + e);
const sock = { readyState: 0, sent: [], onmessage: null, onclose: null,
  send: (raw) => sock.sent.push(JSON.parse(raw)), close: () => { sock.readyState = 3; if (sock.onclose) sock.onclose(); } };
const stream = createWsStream({
  discover: async () => ({ ws_url: "ws://stub", boot_id: "b1" }),
  WebSocket: () => { sock.readyState = 1; return sock; },
  onStatus: () => {}, onTrim: () => {},
  onLines: (lines) => events.applyLines(lines),
  onError: (e) => fails.push("事件流出错：" + e),
});
const running = stream.run();
for (let i = 0; i < 50 && typeof sock.onmessage !== "function"; i += 1) await new Promise((r) => setImmediate(r));
check(typeof sock.onmessage === "function", "事件流连上桩 WebSocket");
sock.onmessage({ data: JSON.stringify({ type: "hello", boot_id: "b1" }) });
await new Promise((r) => setImmediate(r));
const feed = (seq, evs) => sock.onmessage({ data: JSON.stringify({ type: "events", head: seq, lines: [{ seq, sid: "s2", events: evs }] }) });
const q0 = { tick: calls.tick, full: calls.renderAll, refresh: calls.refresh };
events.progress.needState = true;
// 第一批带 usage（置位对账）与定稿行，第二批是流式增量：两批都要在对账放行之前上屏。
feed(20, [{ type: "usage", total_tokens: 1 }, { type: "notice", text: "第一批" }]);
feed(21, [{ type: "delta", kind: "start" }]);
await new Promise((r) => setImmediate(r));
await new Promise((r) => setImmediate(r));
check(calls.renderAll === q0.full + 1 && calls.tick === q0.tick + 1, "对账未回来，两批事件都已吸收并上屏");
check(calls.refresh === q0.refresh + 1 && events.progress.needState === false, "置位的对账在渲染之后只排一次");
// 对账在途时又有事件置位：下一批到达再排一次，别的客户端改的状态不会被吞掉。
feed(22, [{ type: "usage", total_tokens: 2 }]);
await new Promise((r) => setImmediate(r));
await new Promise((r) => setImmediate(r));
check(calls.refresh === q0.refresh + 2 && events.progress.needState === false, "对账在途时的置位不丢，下一批再排一次");
check(calls.full === 0, "整段事件流对账期间没有调用 /api/state");
for (const g of gates) g();
stream.stop();
await running;
check(stream.cursor() === 22 && sock.sent.some((m) => m.type === "subscribe"), "事件流游标跟到最新批次");

/* ---------- 定稿容器：权威行替换占位行走定点路径，不整帧重建（桩 DOM + 真实 turn.js / parts.js） ---------- */
const world = { clears: 0 };
function makeEl(tag) {
  const el = { tag, children: [], parentNode: null, dataset: {}, className: "", textContent: "", attrs: {}, listeners: {} };
  el.classList = {
    add: (c) => { if (!el.classList.contains(c)) el.className = (el.className + " " + c).trim(); },
    remove: (c) => { el.className = el.className.split(/\s+/).filter((x) => x && x !== c).join(" "); },
    contains: (c) => el.className.split(/\s+/).indexOf(c) >= 0,
  };
  el.setAttribute = (k, v) => { el.attrs[k] = String(v); };
  el.getAttribute = (k) => (Object.prototype.hasOwnProperty.call(el.attrs, k) ? el.attrs[k] : null);
  el.addEventListener = (t, f) => { (el.listeners[t] = el.listeners[t] || []).push(f); };
  // 与真实 DOM 同语义：挂到一个新父节点前先从旧父节点摘下（adoptTail 搬流式块靠这个）。
  const detach = (c) => { if (c.parentNode) c.parentNode.removeChild(c); };
  el.appendChild = (c) => { detach(c); el.children.push(c); c.parentNode = el; return c; };
  el.insertBefore = (c, ref) => { detach(c); const i = ref ? el.children.indexOf(ref) : -1; if (i < 0) el.children.push(c); else el.children.splice(i, 0, c); c.parentNode = el; return c; };
  el.replaceChild = (n, old) => { const i = el.children.indexOf(old); el.children[i] = n; n.parentNode = el; old.parentNode = null; return old; };
  el.removeChild = (c) => { const i = el.children.indexOf(c); if (i >= 0) el.children.splice(i, 1); c.parentNode = null; return c; };
  let html = "";
  Object.defineProperty(el, "innerHTML", { get: () => html, set: (v) => { html = v; if (v === "") { el.children = []; if (el === boxes.done) world.clears += 1; } } });
  return el;
}
const sdoc = { createElement: makeEl };
const sstate = { sessions: new Map(), settings: { show_reasoning: false } };
const sui = { iconButton: (o) => { const b = makeEl("button"); b.setAttribute("aria-label", o.label); b.onclick = o.onClick || null; return b; } };
const sapp = { escHtml: (x) => String(x), forkAt() {} };
turnMod.mount({}, { g: {}, doc: sdoc, state: sstate, ui: sui, app: sapp });
partsMod.mount({}, { g: {}, doc: sdoc, state: sstate, ui: sui, app: sapp });
const openDone = (s) => {
  boxes.done = makeEl("div"); boxes.done.className = "stream-done"; boxes.live = makeEl("div"); boxes.typing = makeEl("div");
  boxes.owner = s.sid; boxes.loops = [];
  boxes.doneState = { owner: null, count: 0, show: null, note: "", last: null, loop: null };
};
const domOf = (row) => { for (const lp of boxes.loops) if (lp.parts.indexOf(row) >= 0) return lp; return null; };

const sd = mkSession("sd");
openDone(sd);
sd.lines = [{ id: 1, cls: "user", who: "用户", text: "第一问" }, { id: 2, cls: "line", who: "甲", speaker: "甲", reply: 1, text: "第一答" }];
check(turnMod.renderDone(sd, false) === true && boxes.doneState.count === 2 && boxes.loops.length === 1, "首次画定稿行整帧建立");
sd.lines.push({ cls: "user", who: "用户", text: "第二问", pending: true });
check(turnMod.renderDone(sd, false) === false && boxes.doneState.count === 3 && boxes.loops.length === 2, "乐观回显按追加路径落位，自成一回合");
const placeholderLoop = boxes.loops[1];
const clearsBefore = world.clears;
events.absorb(sd, { type: "transcript", lines: [{ id: 3, kind: "user", line: "第二问" }] });
check(sd.forceFull !== true, "权威行替换占位行不要求整帧");
check(turnMod.renderDone(sd, false) === false && world.clears === clearsBefore, "权威行替换占位行：定稿容器不清空、不整帧重建");
check(boxes.doneState.count === 3 && boxes.loops.length === 2 && boxes.loops[1].key === "L3" && boxes.loops[1].node !== placeholderLoop.node, "权威行开自己的回合（键取行 id），占位回合撤下");
check(placeholderLoop.node.parentNode === null && boxes.done.children.indexOf(placeholderLoop.node) < 0, "占位回合的节点已从定稿容器移除");
check(boxes.loops[1].parts.length === 1 && boxes.loops[1].parts[0].id === 3 && domOf(sd.lines[2]) === boxes.loops[1], "新回合里只有权威行");
check(boxes.done.children.map((c) => c.dataset.key).join(",") === "L1,L3", "定稿容器的回合顺序与行序一致");

// 权威行之前夹了一条系统行：占位回合撤下，系统行归上一回合，权威行照常开新回合（与 loopsOf 的切分一致）。
sd.lines.push({ cls: "user", who: "用户", text: "第三问", pending: true });
turnMod.renderDone(sd, false);
events.absorb(sd, { type: "transcript", lines: [{ id: 4, kind: "notice", line: "提示" }, { id: 5, kind: "user", line: "第三问" }] });
check(turnMod.renderDone(sd, false) === false && world.clears === clearsBefore && boxes.loops.length === 3 && boxes.loops[2].key === "L5", "权威行前的系统行归上一回合，权威行开新回合");
check(domOf(sd.lines[2]) === boxes.loops[1] && domOf(sd.lines[3]) === boxes.loops[1] && domOf(sd.lines[4]) === boxes.loops[2], "系统行落在权威行之前那个回合里");

// 占位行之后、权威行之前混进了系统行：从占位行所在回合起重画，前面的回合节点不动。
sd.lines.push({ cls: "user", who: "用户", text: "第四问", pending: true });
events.absorb(sd, { type: "notice", text: "插一句" });
turnMod.renderDone(sd, false);
const headNode = boxes.loops[0].node;
events.absorb(sd, { type: "transcript", lines: [{ id: 6, kind: "user", line: "第四问" }] });
check(turnMod.renderDone(sd, false) === false && world.clears === clearsBefore && boxes.loops[0].node === headNode, "从受影响的回合起重画：不整帧、前面的回合节点不动");
check(boxes.loops.length === 4 && boxes.loops[3].key === "L6" && domOf(sd.lines[5]) === boxes.loops[2] && domOf(sd.lines[6]) === boxes.loops[3], "重画后的回合归属与行序一致");
check(boxes.doneState.count === sd.lines.length, "渲染计数对齐会话行数");

// 新会话的第一条就是占位行（没有上一回合）：权威行到达后流式块与打字指示归到它开的回合。
const sn = mkSession("sn");
openDone(sn);
sn.lines = [{ cls: "user", who: "用户", text: "开张", pending: true }];
check(turnMod.renderDone(sn, false) === true && boxes.loops.length === 1 && boxes.loops[0].key === "LP0", "没有上一回合时占位行照常落位");
const clearsNew = world.clears;
events.absorb(sn, { type: "transcript", lines: [{ id: 1, kind: "user", line: "开张" }] });
check(turnMod.renderDone(sn, false) === false && world.clears === clearsNew && boxes.loops.length === 1 && boxes.loops[0].key === "L1", "新会话的权威行替换占位行不整帧重建");
check(boxes.live.parentNode === boxes.loops[0].body && boxes.typing.parentNode === boxes.loops[0].body, "流式容器与打字指示归到权威行开的回合");

/* ---------- 滚动跟随：锁存只在滚动事件推进，容差以内的上滚也算离开底部 ---------- */
check(scroll.bottomGap({ scrollHeight: 1000, scrollTop: 900, clientHeight: 100 }) === 0, "在底部时距底为 0");
check(scroll.bottomGap({ scrollHeight: 1000, scrollTop: 880, clientHeight: 100 }) === 20, "距底按内容算");
check(scroll.bottomGap({ scrollHeight: 500, scrollTop: 0, clientHeight: 500 }) === 0, "内容不满一屏算在底部");
check(scroll.bottomGap({ scrollHeight: 500, scrollTop: 30, clientHeight: 520 }) === 0, "回弹越界不产生负距底");
check(scroll.followAfterScroll({ scrollHeight: 1000, scrollTop: 900, clientHeight: 100 }) === true, "在底部就跟随");
check(scroll.followAfterScroll({ scrollHeight: 1000, scrollTop: 898, clientHeight: 100 }) === true, "分数坐标仍算在底部");
check(scroll.followAfterScroll({ scrollHeight: 1000, scrollTop: 880, clientHeight: 100 }) === false, "上滚 20px 立即解除跟随");
check(scroll.followAfterScroll({ scrollHeight: 1000, scrollTop: 888, clientHeight: 100 }) === true, "容差边界之内仍算底部");
check(scroll.followAfterScroll({ scrollHeight: 1000, scrollTop: 887, clientHeight: 100 }) === false, "越过容差即解除跟随");
check(scroll.followAfterScroll({ scrollHeight: 500, scrollTop: 0, clientHeight: 500 }) === true, "短内容始终跟随");

/* ---------- 双滚动：外层在底 && 最新回合内层在底才跟随；内容高度含内层；内层位置按回合 key 恢复 ---------- */
const outerBottom = { scrollHeight: 1000, scrollTop: 600, clientHeight: 400 };
const outerAway = { scrollHeight: 1000, scrollTop: 580, clientHeight: 400 };
const innerBottom = { scrollHeight: 1300, scrollTop: 1000, clientHeight: 300 };
const innerAway = { scrollHeight: 1300, scrollTop: 980, clientHeight: 300 };
check(scroll.followAfterScroll(outerBottom, innerBottom) === true, "外层与最新回合内层都在底才跟随");
check(scroll.followAfterScroll(outerBottom, innerAway) === false, "最新回合内层滚离底部即解除跟随");
check(scroll.followAfterScroll(outerAway, innerBottom) === false, "外层滚离底部即解除跟随");
check(scroll.followAfterScroll(outerBottom, null) === true, "没有内层（空会话 / 未展开）时只看外层");
check(scroll.followAfterScroll(outerBottom, { scrollHeight: 400, scrollTop: 0, clientHeight: 400 }) === true, "内层内容不满一屏算在底部");
const savedTops = new Map([["L1", 120], ["L2", 0], ["L9", "坏"]]);
check(scroll.scrollTopFrom(savedTops, "L1") === 120 && scroll.scrollTopFrom(savedTops, "L2") === 0,
  "整帧重建按回合 key 恢复内层滚动位置（0 也合法）");
check(scroll.scrollTopFrom(savedTops, "L8") === null && scroll.scrollTopFrom(null, "L1") === null,
  "没有记录不恢复（交回跟随贴底）");
check(scroll.scrollTopFrom(savedTops, "L9") === null, "非数值滚动位置不恢复");

/* ---------- 思维链高度上限：展开后自身滚动，不把正文推到很远 ---------- */
const css = fs.readFileSync(path.join(__dirname, "..", "..", "..", "style.css"), "utf8");
const cotRule = (css.match(/\.cot-body\s*\{[^}]*\}/) || [""])[0];
check(/max-height\s*:\s*min\(40dvh,\s*320px\)/.test(cotRule), "思维链正文有高度上限");
check(/overflow-y\s*:\s*auto/.test(cotRule), "思维链正文自身滚动");
check(/overscroll-behavior-y\s*:\s*auto/.test(cotRule), "思维链滚动到边界后链给外层");
check(/\.cot-body:focus-visible\s*\{/.test(css), "思维链滚动区有可见键盘焦点");

  if (fails.length) {
    for (const f of fails) console.log("FAIL " + f);
    console.log("TRANSCRIPT-SMOKE-FAIL");
    process.exit(1);
  }
  console.log("TRANSCRIPT-SMOKE-OK");
}

main().catch((e) => {
  console.log("FAIL 异常：" + (e && e.message));
  console.log("TRANSCRIPT-SMOKE-FAIL");
  process.exit(1);
});
