/* 目的：WebSocket 客户端传输与连接监督器——一条连接多路复用事件推送与托管终端 I/O。
 * 管：稳定发现 / 退避重连 / 在线与可见唤醒 / 服务端代次握手 / 游标重置与重新同步 / 订阅游标 / 事件批次与终端 I/O。
 * 不管：事件含义与应用（钩子另一侧）、终端渲染（features/terminal）、重同步业务（由装配点注入 onEpochReset）。
 * 联动：/api/ws 与 /api/state 下发 ws_url 与 boot_id；shell.js 接状态与重同步；main.js 注入发现与恢复回调。 */

const BASE_RETRY_MS = 1000;
const MAX_RETRY_MS = 15000;
const JITTER = 0.2;
const DISCONNECT_AFTER_MS = 30000;

/**
 * @param {{ discover: () => Promise<{ws_url: string, boot_id?: string}>, WebSocket: (url: string) => any,
 *   setTimeout: (fn: () => void, ms: number) => any, clearTimeout?: (id: any) => void,
 *   now?: () => number, random?: () => number, isOnline?: () => boolean,
 *   onStatus: (phase: string, detail: any) => void,
 *   onEpochReset?: (bootId: string) => Promise<any> | any,
 *   onTrim: (oldest: number) => any, onLines: (lines: any[]) => any, onError: (err: any) => void }} deps
 */
export function createWsStream(deps) {
  let since = 0;
  let active = false;
  let ws = null;
  let live = false;
  let epoch = null;
  let attempts = 0;
  let downSince = 0;
  let nextAttemptAt = 0;
  let lastError = '';
  let connectedOnce = false;
  let waitTimer = null;
  let waitResolve = null;
  let lineQueue = Promise.resolve();
  const openWaiters = [];
  const outputCbs = new Map();
  const now = typeof deps.now === 'function' ? deps.now : () => Date.now();
  const random = typeof deps.random === 'function' ? deps.random : Math.random;
  const onlineNow = typeof deps.isOnline === 'function' ? deps.isOnline : () => true;
  const setTimer = deps.setTimeout || ((fn, ms) => setTimeout(fn, ms));
  const clearTimer = deps.clearTimeout || ((id) => clearTimeout(id));
  const onStatus = typeof deps.onStatus === 'function' ? deps.onStatus : () => {};

  function wait(ms) {
    return new Promise((resolve) => {
      waitResolve = resolve;
      waitTimer = setTimer(() => {
        waitTimer = null;
        waitResolve = null;
        resolve('timer');
      }, Math.max(1, ms));
    });
  }

  function waitForWake() {
    waitTimer = null;
    return new Promise((resolve) => { waitResolve = resolve; });
  }

  function wake(reason) {
    if (!waitResolve) return false;
    if (waitTimer != null) {
      try { clearTimer(waitTimer); } catch (err) { /* 定时器已失效 */ }
      waitTimer = null;
    }
    const done = waitResolve;
    waitResolve = null;
    done(reason || 'wake');
    return true;
  }

  function errorText(err) {
    if (!err) return '连接已关闭';
    return String(err.message || err);
  }

  function backoff(attempt) {
    const base = Math.min(MAX_RETRY_MS, BASE_RETRY_MS * Math.pow(2, Math.max(0, attempt - 1)));
    const factor = 1 + (random() * 2 - 1) * JITTER;
    return Math.round(base * factor);
  }

  function phaseNow() {
    if (live) return 'connected';
    if (!onlineNow()) return 'disconnected';
    if (!downSince) return 'connecting';
    return now() - downSince >= DISCONNECT_AFTER_MS ? 'disconnected' : 'reconnecting';
  }

  function publish() {
    const phase = phaseNow();
    let reason = '';
    if (phase === 'reconnecting') reason = lastError || '连接已断开，正在重试';
    else if (phase === 'disconnected') reason = onlineNow() ? (lastError || '后端暂时不可达') : '浏览器离线';
    else if (phase === 'connecting') reason = '正在连接事件流';
    onStatus(phase, {
      reason: reason,
      lastError: lastError,
      attempt: attempts,
      bootId: epoch || '',
      offline: !onlineNow(),
      waitMs: live ? 0 : Math.max(0, nextAttemptAt - now()),
    });
  }

  function markConnected() {
    connectedOnce = true;
    live = true;
    attempts = 0;
    downSince = 0;
    nextAttemptAt = 0;
    lastError = '';
    publish();
  }

  function fail(err) {
    live = false;
    lastError = errorText(err);
    attempts += 1;
    if (!downSince) downSince = now();
    nextAttemptAt = now() + backoff(attempts);
    publish();
  }

  async function waitUntilAttempt() {
    while (active && nextAttemptAt > now()) {
      const left = nextAttemptAt - now();
      let step = left;
      if (downSince) {
        const graceLeft = DISCONNECT_AFTER_MS - (now() - downSince);
        if (graceLeft > 0 && graceLeft < step) step = graceLeft;
      }
      const reason = await wait(Math.max(1, step));
      if (!active) return false;
      if (reason === 'offline' || reason === 'stop') return false;
      if (reason === 'manual' || reason === 'online') {
        attempts = 0;
        downSince = now();
        nextAttemptAt = 0;
        return true;
      }
      publish();
      if (!onlineNow()) return false;
    }
    return active;
  }

  async function adoptBoot(bootId) {
    if (!bootId) return;
    if (epoch === null) { epoch = bootId; return; }
    if (epoch === bootId) return;
    since = 0;
    if (typeof deps.onEpochReset === 'function') await deps.onEpochReset(bootId);
    epoch = bootId;
  }

  async function resolveEndpoint() {
    const meta = await deps.discover();
    if (!meta || !meta.ws_url) throw new Error('后端没有返回 ws_url');
    return meta;
  }

  function send(obj) { if (ws && ws.readyState === 1) ws.send(JSON.stringify(obj)); }

  async function handleHello(m, sock, meta) {
    const helloBoot = typeof m.boot_id === 'string' ? m.boot_id : ((meta && meta.boot_id) || null);
    if (helloBoot) await adoptBoot(helloBoot);
    if (ws !== sock) throw new Error('连接已被替换');
    // 同代次但本地游标已越过服务端水位（异常重置兜底）：重新拉取权威状态与历史。
    if (typeof m.head === 'number' && m.head < since) {
      since = 0;
      if (typeof deps.onEpochReset === 'function') await deps.onEpochReset(helloBoot || epoch || '');
      if (ws !== sock) throw new Error('连接已被替换');
    }
    send({ type: 'subscribe', since });
    markConnected();
  }

  function connectOnce(meta) {
    return new Promise((resolve) => {
      let sock = null;
      let done = false;
      let helloStarted = false;
      let sockError = '';
      const finish = (err) => {
        if (done) return;
        done = true;
        if (ws === sock) { ws = null; live = false; }
        resolve(err || new Error('连接已关闭'));
      };
      try {
        sock = deps.WebSocket(meta.ws_url);
      } catch (e) {
        resolve(e);
        return;
      }
      ws = sock;
      sock.onopen = () => { /* 等 hello 握手，不在 TCP 打开时就报已连接 */ };
      sock.onmessage = (ev) => {
        let m;
        try { m = JSON.parse(ev.data); } catch (e) { deps.onError(e); return; }
        if (m.type === 'hello') {
          if (helloStarted) return;
          helloStarted = true;
          Promise.resolve(handleHello(m, sock, meta)).catch((e) => {
            sockError = errorText(e);
            try { sock.close(); } catch (err) { /* 连接已关 */ }
            finish(e);
          });
        } else if (m.type === 'events') {
          if (ws !== sock) return;
          deps.onTrim(m.oldest);
          since = m.head;
          lineQueue = lineQueue.then(() => deps.onLines(m.lines)).catch((e) => deps.onError(e));
        } else if (m.type === 'term_opened') {
          const r = openWaiters.shift(); if (r) r({ id: m.id, cwd: m.cwd });
        } else if (m.type === 'term_output') {
          const cb = outputCbs.get(m.id); if (cb) cb(m);
        } else if (m.type === 'error') {
          deps.onError(new Error(m.message));
        }
      };
      sock.onclose = () => finish(new Error(sockError || '连接已关闭'));
      sock.onerror = () => { sockError = 'WebSocket 连接错误'; };
    });
  }

  async function run() {
    if (active) return;
    active = true;
    while (active) {
      publish();
      if (!onlineNow()) {
        nextAttemptAt = 0;
        publish();
        const reason = await waitForWake();
        if (reason === 'stop' || !active) break;
        attempts = 0;
        downSince = connectedOnce ? now() : 0;
        continue;
      }
      if (nextAttemptAt > now()) {
        const ready = await waitUntilAttempt();
        if (!ready) continue;
      }
      if (!onlineNow()) continue;
      let meta = null;
      try {
        meta = await resolveEndpoint();
        if (meta.boot_id) await adoptBoot(meta.boot_id);
        if (!onlineNow()) continue;
        const err = await connectOnce(meta);
        await fail(err);
      } catch (e) {
        await fail(e);
      }
    }
  }

  function prime(bootId) { if (bootId && epoch === null) epoch = bootId; }
  function retryNow(reason) {
    const why = reason || 'manual';
    if (!active) { run(); return; }
    if (!onlineNow()) {
      if (ws && typeof ws.close === 'function') { try { ws.close(); } catch (err) { /* 连接已关 */ } }
      wake('offline');
      return;
    }
    if (live) return;
    if (waitResolve) {
      attempts = 0;
      nextAttemptAt = 0;
      wake(why === 'online' ? 'online' : 'manual');
    }
  }
  function stop() {
    active = false;
    if (waitTimer != null) { try { clearTimer(waitTimer); } catch (err) { /* 定时器已失效 */ } waitTimer = null; }
    wake('stop');
    if (ws && typeof ws.close === 'function') { try { ws.close(); } catch (err) { /* 连接已关 */ } }
  }

  function termOpen(workspace, cols, rows, owner) {
    return new Promise((resolve) => { openWaiters.push(resolve); send({ type: 'term_open', workspace, cols, rows, owner }); });
  }
  function termSubscribe(id, since0, cb) { outputCbs.set(id, cb); send({ type: 'term_subscribe', id, since: since0 }); }
  function termInput(id, base64) { send({ type: 'term_input', id, data: base64 }); }
  function termResize(id, cols, rows) { send({ type: 'term_resize', id, cols, rows }); }
  function termClose(id) { outputCbs.delete(id); send({ type: 'term_close', id }); }

  return { run, prime, retryNow, stop, cursor: () => since, termOpen, termSubscribe, termInput, termResize, termClose };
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