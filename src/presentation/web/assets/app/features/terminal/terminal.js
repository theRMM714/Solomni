/* 目的：底部终端面板——xterm.js 按需加载与渲染 + WS 终端 I/O（开/写/resize/关），从底部顶出。
 * 管：面板 DOM 与开合、xterm 资源按需加载、xterm 实例与 fit、WS 终端订阅与输入输出、主题取令牌色。
 * 不管：WS 传输（core/ws.js）、PTY 业务（后端 terminal 单元）、拖拽尺寸（ui/splitter）。
 * 联动：工具菜单入口（work.js）调 app.openTerminal；WS 经 app.eventStream；装配在 main.js。 */

import { terminalCopy } from './copy.js';
import { encodeInput, decodeOutput } from '../../core/ws.js';
import { attachSplitter } from '../../ui/splitter.js';
import { getLayout, setLayout } from '../../core/layout.js';

let doc, state, ui, app, g;
/** @type {{el: any, container: any, id: string|null, term: any, fit: any, cursor: number, ro: any, loading: boolean}|null} */
let panel = null;

const XTERM_CSS = '/assets/vendor/xterm/xterm.css';
const XTERM_JS = '/assets/vendor/xterm/xterm.js';
const XTERM_ADDON = '/assets/vendor/xterm/addon-fit.js';
let xtermLoad = null;

function assetNode(d, tag, attrs) {
  return new Promise((resolve, reject) => {
    const node = d.createElement(tag);
    for (const k of Object.keys(attrs)) node.setAttribute(k, attrs[k]);
    node.onload = () => resolve(undefined);
    node.onerror = () => reject(new Error('资源加载失败：' + (attrs.href || attrs.src)));
    const head = d.head || d.body || d.documentElement;
    if (!head) { reject(new Error('缺少资源挂载点')); return; }
    head.appendChild(node);
  });
}

/// 按需加载 xterm：首次打开终端才注入样式与脚本，之后复用同一个加载结果。
export function loadXterm(d, win) {
  if (typeof win.Terminal === 'function' && fitCtor(win)) return Promise.resolve();
  if (xtermLoad) return xtermLoad;
  xtermLoad = Promise.resolve().then(() => {
    const tasks = [];
    if (!d.querySelector('link[data-xterm-css]')) {
      tasks.push(assetNode(d, 'link', { rel: 'stylesheet', href: XTERM_CSS, 'data-xterm-css': '' }));
    }
    tasks.push(assetNode(d, 'script', { src: XTERM_JS }).then(() => assetNode(d, 'script', { src: XTERM_ADDON })));
    return Promise.all(tasks);
  }).then(() => {
    if (typeof win.Terminal !== 'function' || !fitCtor(win)) throw new Error('xterm.js 未加载');
  }).catch((e) => { xtermLoad = null; throw e; });
  return xtermLoad;
}

/* addon-fit 的 UMD 导出模块命名空间 {FitAddon: class}，xterm.js 直接铺 Terminal 类；两种形态都解析出构造器。 */
export function fitCtor(g) {
  return typeof g.FitAddon === 'function' ? g.FitAddon : (g.FitAddon && g.FitAddon.FitAddon);
}

function token(name, fallback) {
  try { return (getComputedStyle(doc.documentElement).getPropertyValue(name) || '').trim() || fallback; }
  catch (e) { return fallback; }
}

function ensurePanel() {
  let el = doc.getElementById('terminal-panel');
  if (!el) {
    el = doc.createElement('div');
    el.id = 'terminal-panel';
    el.className = 'terminal-panel hidden';
    const main = doc.querySelector('.main');
    if (main) main.appendChild(el);
  }
  return el;
}

function buildHead(el, cwd) {
  el.innerHTML = '';
  const handle = doc.createElement('div');
  handle.className = 'splitter splitter-h terminal-splitter';
  handle.setAttribute('aria-label', '调整终端高度');
  el.appendChild(handle);
  const head = doc.createElement('div');
  head.className = 'terminal-head';
  const title = doc.createElement('span');
  title.className = 'terminal-title';
  title.textContent = terminalCopy.title + ' · ' + cwd;
  const close = doc.createElement('button');
  close.type = 'button';
  close.className = 'icon-btn terminal-close';
  close.setAttribute('aria-label', terminalCopy.close);
  close.appendChild(ui.icon('close'));
  close.onclick = () => app.closeTerminal();
  head.appendChild(title); head.appendChild(close);
  el.appendChild(head);
  const container = doc.createElement('div');
  container.className = 'terminal-container';
  el.appendChild(container);
  return container;
}

async function openTerminal() {
  if (panel) { panel.el.classList.remove('hidden'); if (panel.term) panel.term.focus(); return; }
  const s = app.activeSession();
  const workspace = s ? s.workspace_id : '';
  const owner = s ? s.sid : '';
  const el = ensurePanel();
  const container = buildHead(el, (s && s.workspace_name) || terminalCopy.title);
  el.classList.remove('hidden');
  container.textContent = terminalCopy.starting;
  panel = { el, container, id: null, term: null, fit: null, cursor: 0, ro: null, loading: true };
  try { await loadXterm(doc, g); }
  catch (e) { container.textContent = terminalCopy.failed + '：xterm.js 未加载'; if (panel) panel.loading = false; return; }
  if (!panel || panel.el !== el) return;
  panel.loading = false;
  container.textContent = '';
  const FitCtor = fitCtor(g);
  if (typeof g.Terminal !== 'function' || typeof FitCtor !== 'function') {
    container.textContent = terminalCopy.failed + '：xterm.js 未加载';
    return;
  }
  const term = new g.Terminal({
    cursorBlink: true,
    fontFamily: token('--font-mono', 'monospace'),
    fontSize: 14,
    theme: {
      background: token('--color-surface-shell', '#121110'),
      foreground: token('--color-text', '#ece8e1'),
      cursor: token('--color-accent', '#8fc7d1'),
      selectionBackground: token('--color-accent-weak', '#223234'),
    },
  });
  const fit = new FitCtor();
  term.loadAddon(fit);
  term.open(container);
  fit.fit();
  panel.term = term; panel.fit = fit;
  const h = el.querySelector('.terminal-splitter');
  if (h) {
    el.style.height = (getLayout(g, 'terminalH') || 300) + 'px';
    const refit = () => { if (panel && panel.fit) { try { panel.fit.fit(); } catch (e) { /* 尚未布局 */ } } };
    attachSplitter({
      handle: h, orientation: 'horizontal',
      get: () => getLayout(g, 'terminalH') || 300,
      set: (px) => { el.style.height = px + 'px'; setLayout(g, 'terminalH', px); refit(); },
      min: 120, max: 800,
      reset: () => { el.style.height = '300px'; setLayout(g, 'terminalH', 300); refit(); },
    });
  }
  try {
    const opened = await app.eventStream.termOpen(workspace, term.cols, term.rows, owner);
    if (!panel) { return; }
    const id = opened.id;
    panel.id = id;
    const title = el.querySelector('.terminal-title');
    if (title && opened.cwd) title.textContent = terminalCopy.title + ' · ' + opened.cwd;
    app.eventStream.termSubscribe(id, 0, (m) => {
      if (!panel || panel.id !== id) return;
      if (m.oldest > panel.cursor) panel.term.reset();
      if (m.data) panel.term.write(decodeOutput(m.data));
      panel.cursor = m.head;
    });
    term.onData((data) => { if (panel && panel.id) app.eventStream.termInput(panel.id, encodeInput(data)); });
    term.onResize(() => { if (panel && panel.id) app.eventStream.termResize(panel.id, term.cols, term.rows); });
    if (typeof g.ResizeObserver === 'function') {
      panel.ro = new g.ResizeObserver(() => { try { fit.fit(); } catch (e) { /* 容器尚未布局 */ } });
      panel.ro.observe(container);
    }
    term.focus();
  } catch (e) {
    ui.notice(terminalCopy.failed, String((e && e.message) || e), 'err');
  }
}

function closeTerminal() {
  if (!panel) return;
  if (panel.id) app.eventStream.termClose(panel.id);
  if (panel.ro) panel.ro.disconnect();
  if (panel.term) panel.term.dispose();
  panel.el.classList.add('hidden');
  panel = null;
}

export function mount(root, deps) {
  ({ doc, state, ui, app, g } = deps);
  Object.assign(root, { openTerminal, closeTerminal });
}
