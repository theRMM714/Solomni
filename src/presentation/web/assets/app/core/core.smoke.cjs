/* 冒烟：app/core 的 HTTP 封装与 WS 传输层（桩 fetch / 桩 WebSocket / 桩定时器，不起浏览器）。
 * 用法：node src/presentation/web/assets/app/core/core.smoke.cjs   （输出 CORE-SMOKE-OK / FAIL）
 * 盯的契约：错误形状 {status,data}；WS 先对齐裁剪再交批次；应用出错走 onError 不算断线；终端 I/O 分发。 */
const { createApi } = require("./http.js");
const { createWsStream, encodeInput, decodeOutput } = require("./ws.js");

const fails = [];
const check = (ok, name) => { if (!ok) fails.push(name); };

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

async function streamCases() {
  const log = [];
  const sent = [];
  let ws = null;
  const stream = createWsStream({
    wsUrl: () => "ws://x/ws",
    setTimeout: (fn) => { fn(); return 0; },
    WebSocket: () => {
      ws = { readyState: 0, onopen: null, onmessage: null, onclose: null, onerror: null,
        send: (d) => sent.push(JSON.parse(d)), close() { this.readyState = 3; if (this.onclose) this.onclose(); } };
      return ws;
    },
    onConn: (ok) => log.push(ok ? "conn:ok" : "conn:bad"),
    onTrim: (o) => log.push("trim:" + o),
    onLines: (lines) => { if (lines === "boom") throw new Error("应用出错"); log.push("lines:" + lines.length); },
    onError: (e) => log.push("err:" + e.message),
  });
  stream.run();
  stream.run(); // 重复 run 不起第二条
  ws.readyState = 1;
  ws.onopen();
  check(sent[0].type === "subscribe" && sent[0].since === 0, "连上即 subscribe 从 0");
  const emit = (m) => ws.onmessage({ data: JSON.stringify(m) });
  emit({ type: "events", lines: [{ seq: 1, sid: "a", events: [] }], head: 1, oldest: 1 });
  emit({ type: "events", lines: "boom", head: 5, oldest: 4 });
  emit({ type: "events", lines: [], head: 5, oldest: 4 });
  await new Promise((r) => setTimeout(r, 10));
  check(JSON.stringify(log) === JSON.stringify(["conn:ok", "trim:1", "trim:4", "trim:4", "lines:1", "err:应用出错", "lines:0"]),
    "事件顺序：先对齐再交批次；应用出错走 onError 不算断线 · 实际 " + JSON.stringify(log));
  check(stream.cursor() === 5, "cursor 推进到 head");
  check(sent.filter((m) => m.type === "subscribe").length === 1, "重复 run 只一条连接");
  stream.termSubscribe("t1", 0, (m) => log.push("term:" + m.head));
  check(sent.some((m) => m.type === "term_subscribe" && m.id === "t1"), "term_subscribe 发出");
  emit({ type: "term_output", id: "t1", data: "", head: 9, oldest: 0, eof: false });
  check(log.includes("term:9"), "终端输出分发到订阅回调");
  stream.termInput("t1", encodeInput("hi"));
  check(sent.some((m) => m.type === "term_input" && m.data === encodeInput("hi")), "term_input 发 base64");
  check(new TextDecoder().decode(decodeOutput(encodeInput("中文"))) === "中文", "base64 UTF-8 往返");
}

(async () => {
  try { await apiCases(); } catch (e) { fails.push("api 用例异常：" + e.message); }
  try { await streamCases(); } catch (e) { fails.push("WS 用例异常：" + e.message); }
  if (fails.length) {
    for (const f of fails) console.log("FAIL " + f);
    console.log("CORE-SMOKE-FAIL");
    process.exit(1);
  }
  console.log("CORE-SMOKE-OK");
})();
