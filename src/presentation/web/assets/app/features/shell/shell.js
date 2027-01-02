/* 目的：应用外壳：拉 /api/state 全量快照与会话域轻量读取并选择性重画、登记处变化的广播、顶部统一提示状态带、WS 连接状态与重启后重同步。
 * 管：一次全量/会话域刷新要更新哪些地方、登记处指纹没变就不重画、事件流回调怎么接、连接三态 UI、网络/可见唤醒、进程代次切换后的状态与历史重建。
 * 不管：各功能怎么画（只调 app.* 上的入口）；事件吸收与渲染本身（见 features/transcript/）；重连退避与发现协议（见 core/ws.js）。
 * 联动：由 app/main.js 最后装配，并在所有功能挂好后调用 start()。 */

import { shellCopy } from './copy.js';

let g, doc, state, stores, api, ui, app;
let registry;
let modules;
let eventStream;
const loadWork = (...a) => app.loadWork(...a);
const $ = (sel) => doc.querySelector(sel);

const CONN_VIEW = {
  connecting: { dot: 'dot-warn', text: '连接中…', label: '连接中' },
  connected: { dot: 'dot-ok', text: '已连接', label: '已连接' },
  reconnecting: { dot: 'dot-warn', text: '重连中…', label: '重连中' },
  disconnected: { dot: 'dot-bad', text: '已断连', label: '已断连' },
};
let connPhase = 'connecting';
let connInfo = {};

/** 模型下拉的选项：needEmpty = 带「（核心默认）」空项（会话配置用）。 */
function modelOptions(current, needEmpty) {
  const opts = (needEmpty ? [{ value: "", label: "（核心默认）" }] : [])
    .concat(state.models.map((m) => ({ value: m.id, label: m.name + "（" + m.id + "）" })));
  if (current && !state.models.some((m) => m.id === current)) {
    opts.push({ value: current, label: current + "（登记处已无此模型）" });
  }
  return opts;
}

function onRegistryChange(fn) { return registry.on(fn); }
function onModulesChange(fn) { return modules.on(fn); }

/** 状态刷新等多久：超过就当这次失败，让调用方如实报错、下一次照常重来。 */
const STATE_TIMEOUT_MS = 10000;
/** 会话域轻量读取的超时；它只影响状态对账，不挡住事件吸收与动作回包。 */
const SESSION_STATE_TIMEOUT_MS = 10000;
/** 页面可见时的低频会话域兜底：外部改盘没有事件时也能收敛；绝不拉整份 /api/state。 */
const SESSION_FALLBACK_MS = 30000;
/** 刷新队列的尾巴：每次都接在上一次后面，慢一次压不出成片并发。 */
let stateQueue = Promise.resolve();
let sessionReqSeq = 0;
// 会话域按作用域/实体合并：scoped 与无 sid 列表各有自己的已应用序号，列表不会被某条会话的较新响应整体作废。
let sessionEpoch = 0;
const sessionScopeSeq = new Map();
const sessionEntitySeq = new Map();
const sessionInflight = new Map();
let domainEpoch = 0;
let domainReqSeq = 0;
// 域/会话轻量读取已应用到状态的次数：全量快照在途期间若已有更新，迟到的全量不得盖回。
let sessionApplied = 0;
let domainApplied = 0;
const domainInflight = new Map();
let sessionFallbackTimer = null;
let sessionFallbackStarted = false;
const setTimer = (fn, ms) => (g && typeof g.setTimeout === 'function' ? g.setTimeout(fn, ms) : setTimeout(fn, ms));
const clearTimer = (id) => {
  if (g && typeof g.clearTimeout === 'function') g.clearTimeout(id);
  else clearTimeout(id);
};

/** 串行化的状态刷新：排在队尾，谁调用谁拿到**自己这次**的结果或异常。 */
async function refreshState() {
  const run = stateQueue.then(refreshSnapshot, refreshSnapshot);
  // 队列本身不留异常（否则一次失败会拖住后面每一轮）；异常照常交给这次的调用方。
  stateQueue = run.catch(() => {});
  return run;
}

/** 拉一次 /api/state：快照投影进状态（app/stores/state.js），再补新会话的盘上转录并重画。 */
async function refreshSnapshot() {
  const sessionAtStart = sessionApplied;
  const domainAtStart = domainApplied;
  let s;
  try {
    s = await api('GET', '/api/state', null, { timeoutMs: STATE_TIMEOUT_MS });
  } catch (err) {
    // 首次快照失败：留在主区如实说明原因并给重试；已就绪后的失败不改主区四态。
    if (!state.loaded) {
      const msg = err && err.message ? String(err.message) : String(err || '');
      state.loadError = msg || shellCopy.loadErrorFallback;
    }
    renderMain();
    throw err;
  }
  const opened = stores.projectSnapshot(state, s, {
    skipSessions: sessionApplied > sessionAtStart,
    skipDomain: domainApplied > domainAtStart,
  });
  // 整份快照重新对齐后，在途的旧会话域 / 非会话域响应一律作废，避免把旧盘面/旧运行态盖回来。
  sessionEpoch += 1;
  sessionInflight.clear();
  sessionScopeSeq.clear();
  sessionEntitySeq.clear();
  domainEpoch += 1;
  domainInflight.clear();
  // 盘上转录是新会话的前缀：补上它，之后的实时事件按 seq 接上。
  for (const cur of opened) app.hydrateHistory(cur);
  // 登记处 / 模块域真变了才通知：每次重画会让用户填到一半的表单被冲掉。
  const registryChanged = registry.check();
  const modulesChanged = modules ? modules.check() : false;
  renderFenceBanner();
  renderToolchainBanner();
  renderDomainErrorBanner();
  app.renderSidebar();
  app.renderHistory();
  if (opened.length) app.renderTabs();
  renderMain();
  const cur = app.activeSession();
  if (cur) {
    // 提交信息不塞进每 3 秒的 /api/state：按需、低频刷新（后台 agent 提交也能跟上）。
    if (!cur.workAt || Date.now() - cur.workAt > 15000) loadWork(cur.sid);
  }
  if (registryChanged) registry.notify();
  if (modulesChanged && modules) modules.notify();
}

/// 让在途的会话域读取全部作废（断线重置 / 关闭页面视图时用）：旧响应回来也不再写状态。
function invalidateSessionReads() {
  sessionEpoch += 1;
  sessionInflight.clear();
}

/// 会话域响应只更新受影响的会话与列表：历史重建侧栏，活跃会话只同步状态栏/门/输入区，不整页重画。
function applySessionState(res) {
  if (!res || res.staleHistory) return;
  sessionApplied += 1;
  if (res.historyChanged || res.runningChanged || res.pendingChanged || res.sidebarViewChanged) app.renderHistory();
  if (res.opened.length) {
    for (const cur of res.opened) app.hydrateHistory(cur);
    app.renderTabs();
    renderMain();
  } else if (res.tabsChanged || res.historyChanged) {
    app.renderTabs();
  }
  const cur = app.activeSession();
  if (cur && res.changed.has(cur.sid)) {
    app.syncStatusbar(cur);
    if (res.gateChanged.has(cur.sid)) app.renderGate(cur);
    if (res.chromeChanged && res.chromeChanged.has(cur.sid)) {
      app.syncTyping(cur);
      app.syncSendButton(cur);
      app.syncComposer(cur);
    }
  }
}

/** 会话域轻量读取：同 sid/since/代次的并发合并；按请求序号丢弃乱序旧响应；结果只应用会话域。
 * @param {string|null} sid 指定时只取该会话；null = 无 sid 的会话域列表。 */
function refreshSessionState(sid) {
  const only = typeof sid === 'string' && sid ? sid : null;
  const epoch = sessionEpoch;
  const since = Number.isInteger(state.historyVersion) ? state.historyVersion : null;
  const key = (only ? 'sid:' + only : 'all') + '|' + (since == null ? '' : since) + '|' + epoch;
  if (sessionInflight.has(key)) return sessionInflight.get(key).promise;
  const seq = ++sessionReqSeq;
  const params = [];
  if (since != null) params.push('since=' + since);
  if (only) params.push('sid=' + encodeURIComponent(only));
  const url = '/api/session-state' + (params.length ? '?' + params.join('&') : '');
  const promise = (async () => {
    const data = await api('GET', url, null, { timeoutMs: SESSION_STATE_TIMEOUT_MS });
    if (epoch !== sessionEpoch) return null;
    const scopeKey = only ? 'sid:' + only : 'all';
    if (seq < (sessionScopeSeq.get(scopeKey) || 0)) return null;
    if (only && seq < (sessionEntitySeq.get(only) || 0)) return null;
    if (data && typeof data.history_version === 'number'
      && typeof state.historyVersion === 'number' && data.history_version < state.historyVersion) return null;
    let payload = data;
    if (!only && data && Array.isArray(data.sessions)) {
      // 较新的 scoped 实体优先：旧的无 sid 列表响应仍合并其它会话 / 历史，只保护较新的实体视图。
      const bySid = new Map(data.sessions.filter((v) => v && v.sid).map((v) => [v.sid, v]));
      const prevViews = state.views instanceof Map ? state.views : new Map();
      for (const [sid, old] of prevViews) {
        const scopedSeq = sessionScopeSeq.get('sid:' + sid) || 0;
        if (old && scopedSeq > seq) bySid.set(sid, old);
      }
      payload = { ...data, sessions: Array.from(bySid.values()) };
    }
    const res = stores.projectSessionState(state, payload, { scopedSid: only });
    if (!res || res.staleHistory) return null;
    sessionScopeSeq.set(scopeKey, seq);
    if (only) {
      sessionEntitySeq.set(only, Math.max(sessionEntitySeq.get(only) || 0, seq));
    } else {
      const sids = new Set(sessionEntitySeq.keys());
      for (const v of (payload.sessions || [])) if (v && v.sid) sids.add(v.sid);
      for (const sid of sids) sessionEntitySeq.set(sid, Math.max(sessionEntitySeq.get(sid) || 0, seq));
    }
    applySessionState(res);
    // 带 sid 的响应发现会话既不在画面里也不在历史里：该刷新无 sid 的会话域列表（仍不拉整份 state）。
    if (only && res.found === false && res.known === false && epoch === sessionEpoch) {
      Promise.resolve().then(() => refreshSessionState(null)).catch((e) => eventError(e));
    }
    return res;
  })();
  const entry = { seq, epoch, promise };
  sessionInflight.set(key, entry);
  const cleanup = () => { if (sessionInflight.get(key) === entry) sessionInflight.delete(key); };
  promise.then(cleanup, cleanup);
  return promise;
}

/** 非会话域轻量读取：按版本合并工作区 / 登记处 / 模块；响应按各域版本丢弃旧段，错误态同快照更新。 */
function refreshDomainState() {
  if (!state.loaded) return Promise.resolve(null);
  const epoch = domainEpoch;
  const sw = Number.isInteger(state.workspaceVersion) ? state.workspaceVersion : null;
  const sr = Number.isInteger(state.registryVersion) ? state.registryVersion : null;
  const sm = Number.isInteger(state.modulesVersion) ? state.modulesVersion : null;
  const sd = Number.isInteger(state.residentsVersion) ? state.residentsVersion : null;
  const key = 'domain|' + sw + '|' + sr + '|' + sm + '|' + sd + '|' + epoch;
  if (domainInflight.has(key)) return domainInflight.get(key).promise;
  const seq = ++domainReqSeq;
  const params = [];
  if (sw != null) params.push('since_workspace=' + sw);
  if (sr != null) params.push('since_registry=' + sr);
  if (sm != null) params.push('since_modules=' + sm);
  if (sd != null) params.push('since_residents=' + sd);
  const url = '/api/domain-state' + (params.length ? '?' + params.join('&') : '');
  const promise = (async () => {
    const data = await api('GET', url, null, { timeoutMs: SESSION_STATE_TIMEOUT_MS });
    if (epoch !== domainEpoch) return null;
    const res = stores.projectDomainState(state, data);
    applyDomainState(res);
    return res;
  })();
  const entry = { seq, epoch, promise };
  domainInflight.set(key, entry);
  const cleanup = () => { if (domainInflight.get(key) === entry) domainInflight.delete(key); };
  promise.then(cleanup, cleanup);
  return promise;
}

/// 非会话域更新只重画受影响区域；模块 / 登记处通知用于更新列表、错误横幅与表单基线。
function applyDomainState(res) {
  if (!res) return;
  domainApplied += 1;
  if (res.workspace) {
    app.renderSidebar();
    app.renderHistory();
  }
  if (res.registry || res.errors) {
    const registryChanged = registry.check();
    if (registryChanged) registry.notify();
  }
  const modulesChanged = modules ? modules.check() : false;
  if ((res.modules || res.errors || res.services || res.vault) && modules && modulesChanged) modules.notify();
  renderDomainErrorBanner();
}

function sessionFallbackDue() {
  if (!state.loaded) return false;
  if (doc && doc.hidden) return false;
  if (g && g.navigator && g.navigator.onLine === false) return false;
  return true;
}

function sessionFallbackTick() {
  sessionFallbackTimer = null;
  if (!sessionFallbackStarted) return;
  if (sessionFallbackDue()) {
    refreshSessionState(null).catch((e) => eventError(e));
    refreshDomainState().catch((e) => eventError(e));
  }
  sessionFallbackTimer = setTimer(sessionFallbackTick, SESSION_FALLBACK_MS);
}

function startSessionFallback() {
  if (sessionFallbackStarted) return;
  sessionFallbackStarted = true;
  if (sessionFallbackTimer == null) sessionFallbackTimer = setTimer(sessionFallbackTick, SESSION_FALLBACK_MS);
}

/// 主区四态的唯一收口：loading / error 关掉输入区与状态条并铺占位，empty / session 交回现有渲染规则。
function hideMainControls() {
  for (const sel of ['#composer', '#composer-splitter', '#readonly-bar', '#session-status']) {
    const node = $(sel);
    if (node) node.classList.add('hidden');
  }
}

/// 把主区占位节点换到 #stream（只用于还没有会话可画的 loading / error 两态）。
function paintMainPlaceholder(node) {
  const box = $('#stream');
  if (!box) return;
  box.innerHTML = '';
  if (node) box.appendChild(node);
}

function renderMain() {
  const cur = app.activeSession();
  if (!state.loaded && !state.loadError) {
    hideMainControls();
    const wrap = doc.createElement('div');
    wrap.className = 'empty';
    const tip = doc.createElement('div');
    tip.className = 'tip';
    tip.textContent = shellCopy.loadingTip;
    wrap.appendChild(tip);
    paintMainPlaceholder(wrap);
    return 'loading';
  }
  if (state.loadError) {
    hideMainControls();
    paintMainPlaceholder(ui.callout({
      tone: 'error',
      title: shellCopy.loadErrorTitle,
      text: state.loadError,
      actions: [{ label: shellCopy.retry, cls: 'btn btn-primary', onClick: () => { retryState(); } }],
    }));
    return 'error';
  }
  if (!cur) {
    // 没有会话也要画主区：空态与「新建工作」入口是首屏唯一的去处。
    app.renderStream(true);
    app.syncComposer(null);
    app.syncStatusbar(null);
    return 'empty';
  }
  app.renderStream();
  app.syncStatusbar(cur);
  app.syncTyping(cur);
  app.syncSendButton(cur);
  app.syncComposer(cur);
  return 'session';
}

/* 首次快照成功后启动事件流 / 更新检查 / 长轮询；失败后重试成功也从这里启动，失败期间不提前启动。 */
let flowsStarted = false;
function startFlows() {
  if (flowsStarted) return;
  flowsStarted = true;
  eventStream.prime(state.wsBootId);
  checkUpdatesOnStartup();
  pollLoop();
  startSessionFallback();
}

/// 主区错误态的「重试」：重新拉 /api/state；失败由 refreshSnapshot 落回错误态，成功才启动后续流程。
function retryState() {
  refreshState().then(startFlows, () => {});
}

/// 顶部提示状态带：把一份 callout 规格画进宿主；空规格就整条收起。
function paintCallout(selector, spec) {
  const host = $(selector);
  if (!host) return;
  host.innerHTML = '';
  if (!spec) { host.className = 'callout-host hidden'; return; }
  host.className = 'callout-host';
  host.appendChild(ui.callout({ density: 'banner', ...spec }));
}

/// 围栏横幅：本机机制缺项时提示——创建会话选用不了带围栏的执行环境，无沙箱不受影响。
/// 登记处 / 模块共享快照错误横幅：外部修好文件并刷新后自动收起。
function renderDomainErrorBanner() {
  const lines = [];
  if (state.workspaceError) lines.push('工作区：' + state.workspaceError);
  if (state.registryError) lines.push('登记处：' + state.registryError);
  if (state.modulesError) lines.push('模块：' + state.modulesError);
  if (state.residentsError) lines.push('常驻服务 / MCP 连接：' + state.residentsError);
  if (state.vaultError) lines.push('密钥库：' + state.vaultError);
  if (!lines.length) { paintCallout('#domain-error-banner', null); return; }
  paintCallout('#domain-error-banner', {
    tone: 'error', title: shellCopy.domainErrorTitle,
    text: lines.join('；') + '（已保留最后一次可用数据；对应写动作已停用。修复配置文件后重新读取。）',
    actions: [{ label: shellCopy.domainErrorAction, onClick: () => { if (state.loaded) refreshDomainState().catch((e) => eventError(e)); } }],
  });
}

function renderFenceBanner() {
  const f = state.fence || {};
  const off = [];
  if (f.fs === false) off.push('文件系统围栏');
  if (f.net === false) off.push('网络围栏');
  if (!off.length) { paintCallout('#fence-banner', null); return; }
  paintCallout('#fence-banner', {
    tone: 'warn', title: shellCopy.fenceTitle,
    text: '本机缺' + off.join('、') + '：带围栏的执行环境创建时会被拒绝'
      + (f.note ? '（' + f.note + '）' : '')
      + '；可以改用「无沙箱」或换一台机器。',
    actions: [{ label: shellCopy.fenceAction, onClick: () => app.openSettingsHub('sandbox') }],
  });
}

/// 目的：产品启动后的只读更新检查；有更新只亮横幅，不下载、不拦创建会话。
function checkUpdatesOnStartup() {
  if (state.settings && state.settings.check_updates === false) return;
  api('GET', '/api/guest-tools')
    .then((r) => {
      if (!r || r.check_updates === false) return;
      const names = [];
      if (r.available && r.candidate) names.push('guest-tools ' + r.candidate.version);
      if (r.guest && r.guest.available && r.guest.candidate) names.push('虚拟根 ' + r.guest.candidate.version);
      if (r.solomni_mini && r.solomni_mini.available && r.solomni_mini.candidate) names.push('solomni-mini ' + r.solomni_mini.candidate.version);
      if (!names.length) return;
      paintCallout('#update-banner', {
        tone: 'info', title: shellCopy.updateTitle,
        text: names.join('、') + '。运行 solomni system update 查看并升级，或到 设置 → 安装与更新。',
        actions: [{ label: shellCopy.updateAction, onClick: () => app.openSettingsHub('updates', true) }],
      });
    })
    .catch(() => {});
}

/// 基础工具链横幅：项目内缺失时列出缺失能力、宿主回退是否可授权、补全命令。
function renderToolchainBanner() {
  const t = state.toolchains || {};
  const missing = Array.isArray(t.missing) ? t.missing : [];
  if (!missing.length) { paintCallout('#toolchain-banner', null); return; }
  const fallback = t.fallback || {};
  const bad = missing.filter((id) => fallback[id] && fallback[id].fenced === false);
  const absent = missing.filter((id) => !fallback[id]);
  let msg = shellCopy.missingPrefix + missing.join('、') + '。' + shellCopy.provision;
  if (bad.length) msg += ' ' + shellCopy.fenced + bad.join('、') + shellCopy.fencedTail;
  if (absent.length) msg += ' ' + shellCopy.absent + absent.join('、') + '。';
  paintCallout('#toolchain-banner', { tone: 'warn', title: shellCopy.toolchainTitle, text: msg });
}

/* 传输（取批次、游标、断线重连）在 app/core/ws.js；这里只管裁剪对齐与批次的应用。
 * 取事件失败才算断线（setConn）；应用 / 渲染出错走 eventError，连接照常是好的。 */


function pollLoop() { return eventStream.run(); }

/// 连接三态：绿=已连接（握手完成），黄=连接中/重连中，红=已断连（宽限期后或浏览器离线）；颜色之外始终有文字。
function setConn(phase, info) {
  const prev = connPhase;
  connPhase = CONN_VIEW[phase] ? phase : 'disconnected';
  connInfo = info || {};
  const view = CONN_VIEW[connPhase];
  const btn = $('#conn-state');
  const dot = $('#conn-state .dot');
  const text = $('#conn-text');
  if (dot) dot.className = 'dot ' + view.dot;
  if (text) text.textContent = view.text;
  const wait = connInfo.waitMs > 0 ? '；约 ' + Math.ceil(connInfo.waitMs / 1000) + ' 秒后自动重试' : '';
  const reason = connInfo.reason || view.label;
  if (btn) {
    btn.className = 'conn-state conn-' + connPhase;
    btn.title = connPhase === 'connected' ? '事件流已连接' : reason + wait + '；点击查看详情';
    btn.setAttribute('aria-label', '连接状态：' + view.label + (connPhase === 'connected' ? '' : '。' + reason));
  }
  if (btn && typeof btn.getAttribute === 'function' && btn.getAttribute('aria-expanded') === 'true') ui.closePopover();
  if (prev !== connPhase && connPhase !== 'connected') console.warn('事件流连接状态：', reason);
}

/// 连接状态详情：原因、后端代次、重试安排与“立即重试”；已连接时也能点开确认链路。
function openConnPanel() {
  const btn = $('#conn-state');
  if (!btn) return;
  if (typeof btn.getAttribute === 'function' && btn.getAttribute('aria-expanded') === 'true') { ui.closePopover(); return; }
  const view = CONN_VIEW[connPhase];
  const box = doc.createElement('div'); box.className = 'conn-panel';
  const title = doc.createElement('div'); title.className = 'conn-panel-title'; title.textContent = '连接状态 · ' + view.label; box.appendChild(title);
  const row = (label, value) => {
    const r = doc.createElement('div'); r.className = 'conn-panel-row';
    const k = doc.createElement('span'); k.className = 'k'; k.textContent = label;
    const v = doc.createElement('span'); v.className = 'v'; v.textContent = value;
    r.appendChild(k); r.appendChild(v); box.appendChild(r);
  };
  if (connInfo.reason) row(connPhase === 'connected' ? '状态' : '原因', connInfo.reason);
  if (connInfo.bootId) row('后端代次', String(connInfo.bootId).slice(0, 12));
  if (connPhase !== 'connected') {
    row('重试', connInfo.offline ? '恢复联网后自动重连' : (connInfo.waitMs > 0 ? Math.ceil(connInfo.waitMs / 1000) + ' 秒后自动重试' : '立即重试'));
    if (connInfo.attempt) row('已尝试', connInfo.attempt + ' 次');
  }
  const note = doc.createElement('div'); note.className = 'popover-note';
  note.textContent = connPhase === 'connected' ? '事件流与终端共用这条连接。' : '断线期间会自动重试；点击下方按钮可立即再试。';
  box.appendChild(note);
  if (connPhase !== 'connected') {
    const retry = ui.btn('立即重试', 'btn btn-primary');
    retry.onclick = () => { ui.closePopover(); eventStream.retryNow('manual'); };
    box.appendChild(retry);
  }
  ui.popover(btn, box, { label: '连接状态', placement: 'bottom' });
}

/// 后端进程换了一代：清掉旧进程的实时视图，再用 /api/state 与 /api/history 全量重建打开中的会话。
async function resyncConnection() {
  app.resetForReconnect();
  // 新进程的版本可从 1 重新开始：显式清掉旧服务的版本守卫。
  state.historyVersion = null;
  state.workspaceVersion = null;
  state.registryVersion = null;
  state.modulesVersion = null;
  await refreshState();
  const opened = Array.from(state.sessions.values()).filter((s) => !s.hydrated && !s.hydrating);
  await Promise.all(opened.map((s) => app.hydrateHistory(s)));
  app.renderAll();
  const cur = app.activeSession();
  if (cur) { app.syncTyping(cur); app.syncSendButton(cur); app.syncComposer(cur); }
}

/// 事件应用/渲染出错：**不是断线**（连接好着，是界面自己没处理对）。
/// 同一个错只弹一次（否则每 3 秒一次会刷屏），但绝不静默吞掉——先落控制台，再如实告诉用户。
let lastEventError = '';

function eventError(err) {
  console.error('事件处理出错：', err);
  const msg = String((err && err.message) || err);
  if (msg === lastEventError) return;
  lastEventError = msg;
  try { ui.notice('界面处理事件出错', msg, 'err'); } catch { /* 弹窗本身出问题就只剩控制台 */ }
}

export function mount(root, deps) {
  ({ g, doc, state, stores, api, ui, app } = deps);
  // 登记处一变，所有已打开的分页都跟着同步列表与下拉选项（stores.createRegistryWatch）。
  registry = stores.createRegistryWatch(state, (e) => console.error("登记处视图刷新失败：", e));
  modules = stores.createModulesWatch(state, (e) => console.error("模块视图刷新失败：", e));
  // 传输（取批次、游标、发现、退避、代次握手）在 core/ws.js；这里只接状态、裁剪、批次与出错四条回调。
  eventStream = deps.createWsStream({
    onStatus: setConn,
    onTrim: (...a) => app.trimAlign(...a),
    onLines: (...a) => app.applyLines(...a),
    onError: eventError,
  });
  if (g && g.addEventListener) {
    g.addEventListener('online', () => eventStream.retryNow('online'));
    g.addEventListener('offline', () => eventStream.retryNow('offline'));
  }
  if (doc && doc.addEventListener) {
    doc.addEventListener('visibilitychange', () => {
      if (doc.hidden) {
        if (sessionFallbackTimer != null) { clearTimer(sessionFallbackTimer); sessionFallbackTimer = null; }
        return;
      }
      eventStream.retryNow('visible');
      if (state.loaded) {
        refreshSessionState(null).catch((e) => eventError(e));
        refreshDomainState().catch((e) => eventError(e));
      }
      if (sessionFallbackStarted && sessionFallbackTimer == null) {
        sessionFallbackTimer = setTimer(sessionFallbackTick, SESSION_FALLBACK_MS);
      }
    });
  }
  setConn('connecting', { reason: '正在连接事件流' });
  Object.assign(root, { modelOptions, registry, modules, onRegistryChange, onModulesChange, refreshState, refreshSessionState, refreshDomainState, invalidateSessionReads, renderMain, renderFenceBanner, renderToolchainBanner, eventStream, pollLoop, setConn, eventError, resyncConnection, openConnPanel });
}

/* 启动接线：输入区、抽屉遮罩、首次刷新；由 main.js 在所有功能挂好之后调用。 */
export function start() {
  $('#btn-send').onclick = (...a) => app.onSend(...a);
  $('#btn-continue').onclick = (...a) => app.continueContext(...a);
  $('#btn-update-task').onclick = (...a) => app.updateTaskFlow(...a);
  $('#input').addEventListener('keydown', (e) => {
    if (app.atKey(e)) return; // 菜单打开时 ↑/↓/Enter/Esc 归菜单
    if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); app.onSend(); }
  });
  $('#input').addEventListener('input', () => { app.autoGrow(); app.atOnInput(); });

  $('#drawer-mask').onclick = () => app.closeDrawer();
  $('#btn-new-workspace').onclick = () => app.openWorkspaceWizard();
  $('#btn-settings').onclick = () => app.openSettingsHub('generate');
  $('#btn-upload').onclick = () => app.pickUploadFile();
  $('#conn-state').onclick = openConnPanel;
  app.setupSidebar();
  // 快照回来前先铺主区的加载态：首屏输入区在 HTML 里默认隐藏，等待期也不会露出空壳。
  renderMain();
  refreshState().then(startFlows, () => {});
}
