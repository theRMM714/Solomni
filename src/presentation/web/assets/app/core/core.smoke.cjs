/* 冒烟：app/core 的 HTTP 封装与 WS 连接监督器（桩 fetch / 桩 WebSocket / 可控时钟，不起浏览器）。
 * 用法：node src/presentation/web/assets/app/core/core.smoke.cjs   （输出 CORE-SMOKE-OK / FAIL）
 * 盯的契约：错误形状 {status,data}；/api/ws 发现、退避与抖动、hello 后订阅、同代次续传、长时间断连后新代次重同步、离线/恢复、手动重试、终端 I/O 分发。 */
const { createApi } = require("./http.js");
const { createWsStream, encodeInput, decodeOutput } = require("./ws.js");

const fails = [];
const check = (ok, name, extra) => { if (!ok) fails.push(name + (extra === undefined ? "" : " :: " + JSON.stringify(extra))); };

async function flush() {
  for (let i = 0; i < 12; i += 1) await Promise.resolve();
  await new Promise((r) => setImmediate(r));
  for (let i = 0; i < 12; i += 1) await Promise.resolve();
}

async function apiCases() {
  const calls = [];
  const api = createApi(async (url, init) => {
    calls.push({ url, init });
    if (url === "/bad") return { ok: false, status: 400, json: async () => ({ error: "坏请求", extra: 1 }) };
    if (url === "/nojson") return { ok: false, status: 502, json: async () => { throw new Error("x"); } };
    return { ok: true, json: async () => ({ ok: true }) };
  });
  check((await api("GET", "/a")).ok === true, "成功回包原样返回");
  check(calls[0].init.headers === undefined && calls[0].init.body === undefined, "无 body 不带头与体");
  await api("POST", "/b", { x: 1 });
  check(calls[1].init.headers["Content-Type"] === "application/json" && calls[1].init.body === '{"x":1}', "有 body 发 JSON");
  try { await api("GET", "/bad"); check(false, "非 2xx 必须抛"); } catch (e) {
    check(e.message === "坏请求" && e.status === 400 && e.data.extra === 1, "错误带后端文案 / status / data");
  }
  try { await api("GET", "/nojson"); check(false, "非 JSON 错误也要抛"); } catch (e) {
    check(e.message === "HTTP 502" && e.status === 502, "无 JSON 时文案退回 HTTP 码");
  }
  const timers = { set: 0, cleared: 0 };
  const bounded = createApi(async (url) => {
    if (url === "/slow") return new Promise(() => {});
    return { ok: true, json: async () => ({ ok: true }) };
  }, {
    setTimeout: (fn) => { timers.set += 1; fn(); return 1; },
    clearTimeout: () => { timers.cleared += 1; },
  });
  await bounded("GET", "/a");
  check(timers.set === 0, "没给 timeoutMs 时不设上限（长动作照样等）");
  try { await bounded("GET", "/slow", null, { timeoutMs: 50 }); check(false, "超时必须抛"); } catch (e) {
    check(e.timeout === true && e.status === 0 && e.message.includes("GET /slow"), "超时抛 timeout / status 0 / 带方法与地址");
  }
  check(timers.set === 1 && timers.cleared === 1, "到点用完就撤定时器");
}

/* 可控时钟 + 桩 socket：每个场景独立的发现入口、代次与离线状态。 */
function makeHarness(opts) {
  const o = opts || {};
  const h = {
    clock: 0, nextTimer: 1, timers: new Map(), sockets: [], statuses: [], lines: [], trims: [], errors: [], resets: [],
    online: o.online !== false,
    endpoint: { ws_url: o.wsUrl || "ws://a/ws", boot_id: o.bootId || "boot-a" },
    discoverError: null, onlineBeforeDiscover: null,
  };
  h.setTimeout = (fn, ms) => { const id = h.nextTimer++; h.timers.set(id, { at: h.clock + ms, fn }); return id; };
  h.clearTimeout = (id) => { h.timers.delete(id); };
  h.stream = createWsStream({
    discover: async () => {
      if (h.onlineBeforeDiscover !== null) h.online = h.onlineBeforeDiscover;
      if (h.discoverError) throw h.discoverError;
      return Object.assign({}, h.endpoint);
    },
    WebSocket: (url) => {
      const sock = {
        url, readyState: 0, sent: [], onopen: null, onmessage: null, onclose: null, onerror: null,
        send(data) { sock.sent.push(JSON.parse(data)); },
        close() { if (sock.readyState === 3) return; sock.readyState = 3; if (sock.onclose) sock.onclose(); },
      };
      h.sockets.push(sock);
      return sock;
    },
    setTimeout: h.setTimeout, clearTimeout: h.clearTimeout,
    now: () => h.clock, random: () => 0.5, isOnline: () => h.online,
    onStatus: (phase, detail) => h.statuses.push(Object.assign({ phase }, detail)),
    onEpochReset: async (bootId) => { h.resets.push(bootId); if (h.resetError) throw h.resetError; },
    onTrim: (oldest) => h.trims.push(oldest),
    onLines: (lines) => h.lines.push(lines),
    onError: (err) => h.errors.push(String((err && err.message) || err)),
  });
  h.last = () => h.statuses[h.statuses.length - 1] || {};
  h.lastSocket = () => h.sockets[h.sockets.length - 1] || null;
  h.openHello = async (sock, bootId, head, oldest) => {
    sock.readyState = 1;
    if (sock.onopen) sock.onopen();
    sock.onmessage({ data: JSON.stringify({ type: "hello", boot_id: bootId, head: head || 0, oldest: oldest || 1 }) });
    await flush();
  };
  h.emitEvents = async (sock, lines, head, oldest) => {
    sock.onmessage({ data: JSON.stringify({ type: "events", lines: lines || [], head, oldest: oldest || 1 }) });
    await flush();
  };
  h.advance = async (ms) => {
    const target = h.clock + ms;
    for (let guard = 0; guard < 2000; guard += 1) {
      await flush();
      let nextId = null; let next = null;
      for (const [id, t] of h.timers) {
        if (t.at <= target && (!next || t.at < next.at)) { next = t; nextId = id; }
      }
      if (!next) break;
      h.timers.delete(nextId);
      h.clock = Math.max(h.clock, next.at);
      next.fn();
      await flush();
    }
    h.clock = target;
    await flush();
  };
  return h;
}

async function protocolCases() {
  /* 1. 首连握手 → 同代次续传 → 长时间断连红灯 → 后端换地址/代次自动恢复并重新同步 */
  const h = makeHarness({ wsUrl: "ws://a/ws", bootId: "boot-a" });
  h.stream.prime("boot-a");
  h.stream.run();
  await flush();
  check("首次发现后按当前地址建连", h.sockets.length === 1 && h.sockets[0].url === "ws://a/ws", h.sockets.map((s) => s.url));
  check("握手前保持连接中、不假报已连接", h.last().phase === "connecting", h.last());
  await h.openHello(h.sockets[0], "boot-a", 10, 1);
  check("收到 hello 并订阅后才显示已连接", h.last().phase === "connected", h.last());
  const sub0 = h.sockets[0].sent.find((m) => m.type === "subscribe");
  check("首次连接从 0 订阅", !!sub0 && sub0.since === 0, sub0);
  check("首次连接不触发重同步", h.resets.length === 0, h.resets);
  await h.emitEvents(h.sockets[0], [], 10, 1);
  h.sockets[0].close();
  await flush();
  check("掉线立即显示重连中（黄灯）", h.last().phase === "reconnecting", h.last());
  const beforeSame = h.sockets.length;
  await h.advance(1500);
  check("退避后重连同地址", h.sockets.length === beforeSame + 1 && h.lastSocket().url === "ws://a/ws", h.sockets.map((s) => s.url));
  await h.openHello(h.lastSocket(), "boot-a", 10, 1);
  const subSame = h.lastSocket().sent.find((m) => m.type === "subscribe");
  check("同代次按旧游标续传", h.last().phase === "connected" && !!subSame && subSame.since === 10 && h.resets.length === 0, { status: h.last(), sub: subSame, resets: h.resets });
  h.discoverError = new Error("后端未启动");
  h.lastSocket().close();
  await flush();
  check("第一次失败后仍是黄灯重连中", h.last().phase === "reconnecting", h.last());
  await h.advance(35000);
  check("超过宽限期转红灯已断连", h.last().phase === "disconnected", h.last());
  check("长断连期间持续自动重试", h.sockets.length >= beforeSame + 1, h.sockets.length);
  h.discoverError = null;
  h.endpoint = { ws_url: "ws://b/ws", boot_id: "boot-b" };
  const beforeNew = h.sockets.length;
  await h.advance(16000);
  check("后端重启后发现新地址并建连", h.sockets.length > beforeNew && h.lastSocket().url === "ws://b/ws", h.sockets.map((s) => s.url));
  check("发现新代次先触发全量重同步", h.resets.length === 1 && h.resets[0] === "boot-b", h.resets);
  await h.openHello(h.lastSocket(), "boot-b", 2, 1);
  const subNew = h.lastSocket().sent.find((m) => m.type === "subscribe");
  check("新代次重新从 0 订阅并恢复绿灯", h.last().phase === "connected" && !!subNew && subNew.since === 0, { status: h.last(), sub: subNew });
  h.stream.stop();
}

async function backoffCases() {
  /* 2. 退避序列（1s→2s→4s→8s→15s 上限）、宽限期内保持黄灯、手动重试立即唤醒 */
  const h = makeHarness();
  h.discoverError = new Error("后端未启动");
  h.stream.run();
  await flush();
  const waits = [h.last().waitMs];
  for (const step of [1000, 2000, 4000, 8000, 15000]) {
    await h.advance(step);
    waits.push(h.last().waitMs);
  }
  check("退避含抖动并封顶 15 秒", JSON.stringify(waits) === JSON.stringify([1000, 2000, 4000, 8000, 15000, 15000]), waits);
  check("退避期间仍为黄灯", h.last().phase === "reconnecting", h.last());
  h.discoverError = null;
  h.stream.retryNow("manual");
  await flush();
  check("手动重试不等满退避，立即发起发现", h.sockets.length === 1 && h.lastSocket().url === "ws://a/ws", h.sockets.map((s) => s.url));
  await h.openHello(h.lastSocket(), "boot-a", 3, 1);
  check("手动重试握手后恢复绿灯", h.last().phase === "connected", h.last());
  check("同代次手动重试不触发重同步", h.resets.length === 0, h.resets);
  h.stream.stop();
}

async function offlineCases() {
  /* 3. 浏览器离线立即红灯并停止无意义重试；恢复联网/可见时继续自动重连 */
  const h = makeHarness({ wsUrl: "ws://a/ws", bootId: "boot-a" });
  h.stream.prime("boot-a");
  h.stream.run();
  await flush();
  await h.openHello(h.sockets[0], "boot-a", 5, 1);
  h.online = false;
  h.stream.retryNow("offline");
  await flush();
  check("离线立刻红灯并标明浏览器离线", h.last().phase === "disconnected" && h.last().offline === true && h.last().reason === "浏览器离线", h.last());
  const offlineCount = h.sockets.length;
  await h.advance(60000);
  check("离线期间不空转建连", h.sockets.length === offlineCount && h.last().phase === "disconnected", h.sockets.length);
  h.online = true;
  h.stream.retryNow("online");
  await flush();
  check("恢复联网立即重连并回到黄灯", h.sockets.length === offlineCount + 1 && h.last().phase === "reconnecting", { sockets: h.sockets.length, status: h.last() });
  await h.openHello(h.lastSocket(), "boot-a", 6, 1);
  check("恢复后绿灯且同代次不重同步", h.last().phase === "connected" && h.resets.length === 0, { status: h.last(), resets: h.resets });
  h.stream.stop();
}

async function epochRaceCases() {
  /* 4. 重同步失败不报已连接；hello 代次与发现时不同（竞态）时再次重同步并重置游标 */
  const h = makeHarness({ wsUrl: "ws://a/ws", bootId: "boot-a" });
  h.stream.prime("boot-a");
  h.stream.run();
  await flush();
  await h.openHello(h.sockets[0], "boot-a", 9, 1);
  await h.emitEvents(h.sockets[0], [], 9, 1);
  h.endpoint = { ws_url: "ws://b/ws", boot_id: "boot-b" };
  h.resetError = new Error("状态重同步失败");
  h.lastSocket().close();
  await flush();
  await h.advance(1500);
  check("重同步失败时不建立新连接、不报已连接", h.sockets.length === 1 && h.last().phase === "reconnecting", { sockets: h.sockets.length, status: h.last() });
  h.resetError = null;
  await h.advance(2500);
  check("重同步恢复后连到新地址", h.sockets.length === 2 && h.lastSocket().url === "ws://b/ws" && h.resets.length === 2, { sockets: h.sockets.map((s) => s.url), resets: h.resets });
  h.endpoint = { ws_url: "ws://b/ws", boot_id: "boot-c" };
  await h.openHello(h.lastSocket(), "boot-c", 2, 1);
  const sub = h.lastSocket().sent.find((m) => m.type === "subscribe");
  check("hello 代次竞态再触发重同步并重置游标", h.resets[h.resets.length - 1] === "boot-c" && !!sub && sub.since === 0 && h.last().phase === "connected", { resets: h.resets, sub, status: h.last() });
  h.stream.stop();
}

async function terminalCases() {
  /* 5. 终端 I/O 仍复用同一条连接；事件先裁剪对齐再交批次，应用出错不误判断线 */
  const h = makeHarness();
  const term = [];
  let created = 0;
  const stream = createWsStream({
    discover: async () => ({ ws_url: "ws://t/ws", boot_id: "boot-t" }),
    WebSocket: (url) => {
      const sock = { url, readyState: 0, sent: [], onopen: null, onmessage: null, onclose: null, onerror: null,
        send(d) { sock.sent.push(JSON.parse(d)); }, close() {} };
      created += 1;
      h.lastTermSock = sock;
      return sock;
    },
    setTimeout: h.setTimeout, clearTimeout: h.clearTimeout, now: () => h.clock, random: () => 0.5,
    onStatus: (phase) => term.push("conn:" + phase),
    onTrim: (oldest) => term.push("trim:" + oldest),
    onLines: (lines) => { if (lines === "boom") throw new Error("应用出错"); term.push("lines:" + lines.length); },
    onError: (e) => term.push("err:" + e.message),
  });
  stream.run();
  stream.run();
  await flush();
  check("重复 run 只建一条连接", created === 1, created);
  const sock = h.lastTermSock;
  sock.readyState = 1; sock.onopen();
  sock.onmessage({ data: JSON.stringify({ type: "hello", boot_id: "boot-t", head: 1, oldest: 1 }) });
  await flush();
  const sub = sock.sent.find((m) => m.type === "subscribe");
  check("连上先 hello 后订阅从 0", !!sub && sub.since === 0, sock.sent);
  const emit = (m) => sock.onmessage({ data: JSON.stringify(m) });
  emit({ type: "events", lines: [{ seq: 1, sid: "a", events: [] }], head: 1, oldest: 1 });
  emit({ type: "events", lines: "boom", head: 5, oldest: 4 });
  emit({ type: "events", lines: [], head: 5, oldest: 4 });
  await flush();
  check("事件顺序：先对齐再交批次；应用出错不误判断线", JSON.stringify(term) === JSON.stringify(["conn:connecting", "conn:connected", "trim:1", "trim:4", "trim:4", "lines:1", "err:应用出错", "lines:0"]), term);
  check("应用出错后连接仍为已连接", term.indexOf("conn:reconnecting") < 0 && term.lastIndexOf("conn:connected") >= 0, term);
  check("游标推进到 head", stream.cursor() === 5, stream.cursor());
  stream.termSubscribe("t1", 0, (m) => term.push("term:" + m.head));
  check("term_subscribe 发出", sock.sent.some((m) => m.type === "term_subscribe" && m.id === "t1"));
  emit({ type: "term_output", id: "t1", data: "", head: 9, oldest: 0, eof: false });
  check("终端输出分发到订阅回调", term.includes("term:9"));
  stream.termInput("t1", encodeInput("hi"));
  check("term_input 发 base64", sock.sent.some((m) => m.type === "term_input" && m.data === encodeInput("hi")));
  check("base64 UTF-8 往返", new TextDecoder().decode(decodeOutput(encodeInput("中文"))) === "中文");
}

(async () => {
  try { await apiCases(); } catch (e) { fails.push("api 用例异常：" + e.message); }
  try { await protocolCases(); } catch (e) { fails.push("协议用例异常：" + ((e && e.stack) || e)); }
  try { await backoffCases(); } catch (e) { fails.push("退避用例异常：" + ((e && e.stack) || e)); }
  try { await offlineCases(); } catch (e) { fails.push("离线用例异常：" + ((e && e.stack) || e)); }
  try { await epochRaceCases(); } catch (e) { fails.push("代次竞态用例异常：" + ((e && e.stack) || e)); }
  try { await terminalCases(); } catch (e) { fails.push("终端用例异常：" + ((e && e.stack) || e)); }
  if (fails.length) {
    for (const f of fails) console.log("FAIL " + f);
    console.log("CORE-SMOKE-FAIL");
    process.exit(1);
  }
  console.log("CORE-SMOKE-OK");
})();