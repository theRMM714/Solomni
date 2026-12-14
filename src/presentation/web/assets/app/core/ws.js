/* 目的：WebSocket 客户端传输——一条连接多路复用事件推送与托管终端 I/O（取代长轮询）。
 * 管：连接/重连、subscribe 游标、事件批次交钩子、终端开/写/resize/关/订阅与输出分发。
 * 不管：事件含义与应用（钩子另一侧）、终端渲染（features/terminal）。
 * 联动：ws_url 来自 /api/state；shell.js 用它取代 core/events.js 的长轮询；terminal 经 app.eventStream 取终端方法。 */

const RETRY_MS = 3000;

/**
 * @param {{ wsUrl: () => (string|null), onConn: (ok: boolean, err?: any) => void,
 *   onTrim: (oldest: number) => any, onLines: (lines: any[]) => any, onError: (err: any) => void,
 *   setTimeout: (fn: () => void, ms: number) => any, WebSocket: (url: string) => any }} deps
 */
export function createWsStream(deps) {
  let since = 0;
  let active = false;
  let ws = null;
  let lineQueue = Promise.resolve();
  const openWaiters = [];
  const outputCbs = new Map();
  const wait = (ms) => new Promise((res) => deps.setTimeout(() => res(undefined), ms));

  function send(obj) { if (ws && ws.readyState === 1) ws.send(JSON.stringify(obj)); }

  function handle(m) {
    if (m.type === 'events') {
      deps.onTrim(m.oldest);
      since = m.head;
      lineQueue = lineQueue.then(() => deps.onLines(m.lines)).catch((e) => deps.onError(e));
    } else if (m.type === 'term_opened') {
      const r = openWaiters.shift(); if (r) r(m.id);
    } else if (m.type === 'term_output') {
      const cb = outputCbs.get(m.id); if (cb) cb(m);
    } else if (m.type === 'error') {
      deps.onError(new Error(m.message));
    }
  }

  function connect() {
    const url = deps.wsUrl();
    if (!url) { deps.onConn(false, '尚无 ws_url'); return false; }
    ws = deps.WebSocket(url);
    ws.onopen = () => { deps.onConn(true); send({ type: 'subscribe', since }); };
    ws.onmessage = (ev) => { try { handle(JSON.parse(ev.data)); } catch (e) { deps.onError(e); } };
    ws.onclose = () => { deps.onConn(false); ws = null; };
    ws.onerror = () => { /* onclose 接手重连 */ };
    return true;
  }

  async function run() {
    if (active) return; active = true;
    while (true) {
      if (!ws || ws.readyState >= 2) {
        if (!connect()) { await wait(RETRY_MS); continue; }
      }
      // 连接活着就挂着；断了（onclose 置 ws=null）下一轮重连。
      while (ws && ws.readyState <= 1) { await wait(500); }
      deps.onConn(false);
      await wait(RETRY_MS);
    }
  }

  function termOpen(cwd, cols, rows, owner) {
    return new Promise((resolve) => { openWaiters.push(resolve); send({ type: 'term_open', cwd, cols, rows, owner }); });
  }
  function termSubscribe(id, since0, cb) { outputCbs.set(id, cb); send({ type: 'term_subscribe', id, since: since0 }); }
  function termInput(id, base64) { send({ type: 'term_input', id, data: base64 }); }
  function termResize(id, cols, rows) { send({ type: 'term_resize', id, cols, rows }); }
  function termClose(id) { outputCbs.delete(id); send({ type: 'term_close', id }); }

  return { run, cursor: () => since, termOpen, termSubscribe, termInput, termResize, termClose };
}

/* UTF-8 字符串 → base64（终端输入）；base64 → Uint8Array（终端输出）。 */
export function encodeInput(data) {
  const bytes = new TextEncoder().encode(data);
  let bin = ''; for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}
export function decodeOutput(base64) {
  const bin = atob(base64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return bytes;
}
