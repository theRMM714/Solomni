/* 目的：应用外壳：拉 /api/state 并重画、登记处变化的广播、围栏/工具链横幅、WS 传输的接线与连接状态。
 * 管：一次状态刷新要重画哪些地方、登记处指纹没变就不重画、事件流三条回调（裁剪对齐 / 批次应用 / 出错）怎么接、启动接线。
 * 不管：各功能怎么画（只调 app.* 上的入口）；事件吸收与渲染本身（见 features/transcript/）。
 * 联动：由 app/main.js 最后装配，并在所有功能挂好后调用 start()。 */

import { shellCopy } from './copy.js';

let doc, state, stores, api, ui, app;
let registry;
let eventStream;
const loadWork = (...a) => app.loadWork(...a);
const $ = (sel) => doc.querySelector(sel);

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

/** 状态刷新等多久：超过就当这次失败，让调用方如实报错、下一次照常重来。 */
const STATE_TIMEOUT_MS = 10000;
/** 刷新队列的尾巴：每次都接在上一次后面，慢一次压不出成片并发。 */
let stateQueue = Promise.resolve();

/** 串行化的状态刷新：排在队尾，谁调用谁拿到**自己这次**的结果或异常。 */
async function refreshState() {
  const run = stateQueue.then(refreshSnapshot, refreshSnapshot);
  // 队列本身不留异常（否则一次失败会拖住后面每一轮）；异常照常交给这次的调用方。
  stateQueue = run.catch(() => {});
  return run;
}

/** 拉一次 /api/state：快照投影进状态（app/stores/state.js），再补新会话的盘上转录并重画。 */
async function refreshSnapshot() {
  const s = await api('GET', '/api/state', null, { timeoutMs: STATE_TIMEOUT_MS });
  const opened = stores.projectSnapshot(state, s);
  // 盘上转录是新会话的前缀：补上它，之后的实时事件按 seq 接上。
  for (const cur of opened) app.hydrateHistory(cur);
  // 登记处真变了才通知：轮询每 3 秒都会进来，每次重画会让用户填到一半的表单被冲掉。
  const registryChanged = registry.check();
  renderFenceBanner();
  renderToolchainBanner();
  app.renderSidebar();
  app.renderHistory();
  if (opened.length) app.renderTabs();
  const cur = app.activeSession();
  // 没有会话也要画主区：空态与「新建工作」入口是首屏唯一的去处。
  if (!cur) { app.renderStream(true); app.syncComposer(null); }
  if (cur) {
    app.syncTyping(cur); app.syncSendButton(cur); app.syncComposer(cur);
    // 提交信息不塞进每 3 秒的 /api/state：按需、低频刷新（后台 agent 提交也能跟上）。
    if (!cur.workAt || Date.now() - cur.workAt > 15000) loadWork(cur.sid);
  }
  if (registryChanged) registry.notify();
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

function setConn(ok, err) {
  $('#conn-state .dot').className = 'dot ' + (ok ? 'dot-ok' : 'dot-bad');
  $('#conn-text').textContent = ok ? '已连接' : '重连中…';
  if (!ok) console.warn('事件流连接失败：', err || '');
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
  ({ doc, state, stores, api, ui, app } = deps);
  // 登记处一变，所有已打开的分页都跟着同步列表与下拉选项（stores.createRegistryWatch）。
  registry = stores.createRegistryWatch(state, (e) => console.error("登记处视图刷新失败：", e));
  // 传输（取批次、游标、断线重连）在 core/ws.js；这里只接三条回调。
  eventStream = deps.createWsStream({
    onConn: setConn,
    onTrim: (...a) => app.trimAlign(...a),
    onLines: (...a) => app.applyLines(...a),
    onError: eventError,
  });
  Object.assign(root, { modelOptions, registry, onRegistryChange, refreshState, renderFenceBanner, renderToolchainBanner, eventStream, pollLoop, setConn, eventError });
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
  app.setupSidebar();

  refreshState()
    .then(() => { checkUpdatesOnStartup(); pollLoop(); })
    .catch((err) => ui.notice('初始化失败', err.message, 'err'));
}
