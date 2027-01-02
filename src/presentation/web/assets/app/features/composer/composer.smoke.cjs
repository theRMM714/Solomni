/* composer 冒烟（桩 DOM + 真实 composer.js / cards.js / splitter.js / layout.js）：
 * 手动固定高度优先 autoGrow、拖动起点取渲染高度、bounds/上限一致、复位持久化、旧字段清理、aria、只读隐藏。
 * 每个场景独立子进程：layout 缓存与模块状态是模块级单例，模拟刷新必须换进程。 */
const path = require('path');
const fs = require('fs');
const { spawnSync } = require('child_process');

const LAYOUT_KEY = 'solomni.ui.layout';
const CASES = ['empty', 'persisted', 'clamp', 'legacy48', 'legacy300', 'computed', 'responsive', 'markup'];

function makeEl(id) {
  const el = { id, attrs: {}, style: {}, dataset: {}, className: '', textContent: '', value: '', children: [], listeners: {}, selectionStart: 0 };
  el._h = el.listeners;
  el.setAttribute = (k, v) => { el.attrs[k] = String(v); };
  el.getAttribute = (k) => (Object.prototype.hasOwnProperty.call(el.attrs, k) ? el.attrs[k] : null);
  el.addEventListener = (t, f) => { (el.listeners[t] = el.listeners[t] || []).push(f); };
  el.setPointerCapture = () => { el.captured = (el.captured || 0) + 1; };
  el.releasePointerCapture = () => { el.released = (el.released || 0) + 1; };
  el.focus = () => {};
  el.setSelectionRange = () => {};
  el.appendChild = (c) => { el.children.push(c); if (c) c.parentNode = el; };
  el.removeChild = (c) => { const i = el.children.indexOf(c); if (i >= 0) el.children.splice(i, 1); return c; };
  el.classList = {
    add(c) { const p = el.className.split(/\s+/).filter(Boolean); if (p.indexOf(c) < 0) p.push(c); el.className = p.join(' '); },
    remove(c) { el.className = el.className.split(/\s+/).filter((x) => x && x !== c).join(' '); },
    contains(c) { return el.className.split(/\s+/).indexOf(c) >= 0; },
  };
  let html = '';
  Object.defineProperty(el, 'innerHTML', { get: () => html, set: (v) => { html = v; if (v === '') el.children = []; } });
  return el;
}

function makeWorld(opts) {
  opts = opts || {};
  const store = new Map(Object.entries(opts.store || {}));
  const css = { min: opts.cssMin || 96, max: opts.cssMax || 600 };
  const g = {
    localStorage: {
      getItem: (k) => (store.has(k) ? store.get(k) : null),
      setItem: (k, v) => store.set(k, String(v)),
    },
  };
  g.listeners = {};
  g.addEventListener = (t, f) => { (g.listeners[t] = g.listeners[t] || []).push(f); };
  if (opts.computed) g.getComputedStyle = () => ({ minHeight: css.min + 'px', maxHeight: css.max + 'px' });
  const els = new Map();
  const doc = {
    querySelector: (s) => { if (!els.has(s)) els.set(s, makeEl(s)); return els.get(s); },
    createElement: (tag) => makeEl(tag),
  };
  const input = makeEl('#input'); els.set('#input', input);
  const handle = makeEl('#composer-splitter'); els.set('#composer-splitter', handle);
  const composer = makeEl('#composer'); els.set('#composer', composer);
  const atMenu = makeEl('#at-menu'); els.set('#at-menu', atMenu);
  const w = { store, css, g, doc, els, input, handle, composer, scrollH: 46, app: {}, cap: 0, released: 0 };
  w.fireResize = () => { for (const f of g.listeners.resize || []) f({}); };
  Object.defineProperty(input, 'scrollHeight', { get: () => w.scrollH, configurable: true });
  input.getBoundingClientRect = () => {
    const raw = parseFloat(input.style.height);
    const h = Number.isFinite(raw) ? Math.max(css.min, Math.min(css.max, raw)) : css.min;
    return { height: h, width: 100, top: 0, bottom: h, left: 0, right: 100 };
  };
  const app = w.app;
  Object.assign(app, { renderReadonly() {}, syncStatusbar() {}, act() {}, commandUrl: () => '', compactNow() {}, loadPathRoots() {} });
  w.deps = { g, doc, state: {}, api: async () => ({}), ui: { h: () => '' }, app };
  return w;
}

function boot(w) {
  require('./composer.js').mount(w.app, w.deps);
  require('../transcript/cards.js').mount(w.app, w.deps);
  return w.app;
}

const fire = (el, type, ev) => { for (const f of (el.listeners[type] || [])) f(ev); };
const down = (w, y, pointerId) => fire(w.handle, 'pointerdown', { button: 0, pointerId: pointerId || 1, clientY: y, preventDefault() {} });
const move = (w, y, pointerId) => fire(w.handle, 'pointermove', { pointerId: pointerId || 1, clientY: y });
const up = (w, pointerId) => fire(w.handle, 'pointerup', { pointerId: pointerId || 1 });
const drag = (w, fromY, toY) => { down(w, fromY); move(w, toY); up(w); };
const key = (w, k, shift) => fire(w.handle, 'keydown', { key: k, shiftKey: !!shift, preventDefault() {} });
const layoutOf = (w) => { const raw = w.store.get(LAYOUT_KEY); return raw == null ? null : JSON.parse(raw); };
const stateOf = (w) => ({
  inline: w.input.style.height || '',
  rendered: w.input.getBoundingClientRect().height,
  aria: w.handle.attrs['aria-valuenow'],
  ariaMin: w.handle.attrs['aria-valuemin'],
  ariaMax: w.handle.attrs['aria-valuemax'],
  layout: layoutOf(w),
});

function runCase(name) {
  const fails = [];
  const ok = (cond, msg) => { if (!cond) fails.push(msg); };
  const show = (w) => JSON.stringify(stateOf(w));
  if (name === 'empty') {
    const w = makeWorld(); const app = boot(w);
    ok(w.store.size === 0, 'mount 不应写 localStorage，实际 ' + JSON.stringify([...w.store]));
    ok(w.input.style.height === '' || w.input.style.height === undefined, 'mount 不应替自动模式写 inline 高，得 ' + w.input.style.height);
    ok(w.handle.attrs['aria-valuenow'] === '96', '初始 aria-valuenow=96，得 ' + w.handle.attrs['aria-valuenow']);
    ok(w.handle.attrs['aria-valuemin'] === '96' && w.handle.attrs['aria-valuemax'] === '600', 'aria 上下限 96/600，得 ' + w.handle.attrs['aria-valuemin'] + '/' + w.handle.attrs['aria-valuemax']);
    w.scrollH = 120; app.autoGrow();
    ok(w.input.style.height === '120px' && w.handle.attrs['aria-valuenow'] === '120', 'autoGrow(120) 应写 120 并同步 aria，得 ' + show(w));
    w.scrollH = 900; app.autoGrow();
    ok(w.input.style.height === '600px' && w.handle.attrs['aria-valuenow'] === '600', 'autoGrow 上限 600，得 ' + show(w));
    w.scrollH = 160; app.autoGrow();
    ok(w.input.style.height === '160px', 'autoGrow(160)，得 ' + show(w));
    drag(w, 400, 396);
    ok(w.input.style.height === '164px' && w.handle.attrs['aria-valuenow'] === '164', '渲染 160 上拖 4px 应得 164（不得跳回 52），得 ' + show(w));
    const l1 = layoutOf(w);
    ok(l1 && l1.composerManualH === 164 && !('composerH' in l1), '拖后只写 composerManualH:164，得 ' + JSON.stringify(l1));
    w.scrollH = 60; app.autoGrow();
    ok(w.input.style.height === '164px' && w.handle.attrs['aria-valuenow'] === '164', '手动固定后 autoGrow(60) 不改高，得 ' + show(w));
    w.scrollH = 400; app.autoGrow();
    ok(w.input.style.height === '164px', '手动固定后 autoGrow(400) 也不改高，得 ' + show(w));
    w.input.value = 'hi @'; w.input.selectionStart = 4;
    app.atInsert({ insert: '@work:a.txt', path: 'a.txt' });
    ok(w.input.style.height === '164px' && w.handle.attrs['aria-valuenow'] === '164', 'atInsert 后手动高不变，得 ' + show(w));
    ok(w.input.value.indexOf('@work:a.txt') >= 0, 'atInsert 应写入文本，得 ' + w.input.value);
    w.input.value = 'hello';
    const v = app.takeInput();
    ok(v === 'hello' && w.input.value === '', 'takeInput 应取值并清空，得 ' + JSON.stringify({ v, val: w.input.value }));
    ok(w.input.style.height === '164px' && w.handle.attrs['aria-valuenow'] === '164', 'takeInput/清空后保持手动高，得 ' + show(w));
    key(w, 'ArrowUp');
    ok(w.input.style.height === '180px' && w.handle.attrs['aria-valuenow'] === '180', '横向 ArrowUp 应增大 +16，得 ' + show(w));
    key(w, 'ArrowDown');
    ok(w.input.style.height === '164px', '横向 ArrowDown 应减小 -16，得 ' + show(w));
    key(w, 'ArrowUp', true);
    ok(w.input.style.height === '228px', 'Shift+ArrowUp 增 64，得 ' + show(w));
    key(w, 'Home'); ok(w.input.style.height === '96px' && w.handle.attrs['aria-valuenow'] === '96', 'Home → 96，得 ' + show(w));
    key(w, 'End'); ok(w.input.style.height === '600px' && w.handle.attrs['aria-valuenow'] === '600', 'End → 600，得 ' + show(w));
    drag(w, 400, -400);
    ok(w.input.style.height === '600px' && w.handle.attrs['aria-valuenow'] === '600', '上拖超上限夹到 600，得 ' + show(w));
    w.scrollH = 100;
    fire(w.handle, 'dblclick', {});
    ok(w.input.style.height === '100px' && w.handle.attrs['aria-valuenow'] === '100', '双击复位回 autoGrow(100) 且 aria 同步，得 ' + show(w));
    ok(layoutOf(w).composerManualH === 0, '复位后 composerManualH=0，得 ' + JSON.stringify(layoutOf(w)));
    // 模拟刷新：storage 原样给新 world；layout 缓存已是 0，mount 不应再写 96。
    const w2 = makeWorld({ store: { [LAYOUT_KEY]: w.store.get(LAYOUT_KEY) } });
    const app2 = boot(w2);
    ok(w2.input.style.height === '' || w2.input.style.height === undefined, '复位后重载不应自己写 96，得 ' + w2.input.style.height);
    ok(w2.handle.attrs['aria-valuenow'] === '96', '复位后重载 aria=96，得 ' + w2.handle.attrs['aria-valuenow']);
    ok(layoutOf(w2).composerManualH === 0, '复位后重载仍 auto（composerManualH=0），得 ' + JSON.stringify(layoutOf(w2)));
    w2.scrollH = 120; app2.autoGrow();
    ok(w2.input.style.height === '120px', '复位后重载继续 autoGrow，得 ' + w2.input.style.height);
    ok(!('composerH' in layoutOf(w2)), '重载后没有 composerH 字段');
    // 只读 / 停止：输入区和拖条一起隐藏；活动态再显示。
    app2.syncComposer({ readonly: true });
    ok(w2.composer.classList.contains('hidden') && w2.handle.classList.contains('hidden'), '只读时应同时隐藏 #composer 与 #composer-splitter，得 ' + w2.composer.className + ' | ' + w2.handle.className);
    app2.syncComposer(null);
    ok(w2.composer.classList.contains('hidden') && w2.handle.classList.contains('hidden'), '无会话时两者都隐藏');
    app2.syncComposer({ readonly: false, run: 'active', sending: true, continue_action: null });
    ok(!w2.composer.classList.contains('hidden') && !w2.handle.classList.contains('hidden'), '活动会话应显示两者，得 ' + w2.composer.className + ' | ' + w2.handle.className);
    app2.syncComposer({ readonly: false, run: 'stopped', sending: true });
    ok(w2.composer.classList.contains('hidden') && w2.handle.classList.contains('hidden'), '停止会话应隐藏两者');
  } else if (name === 'persisted') {
    const w = makeWorld({ store: { [LAYOUT_KEY]: JSON.stringify({ sidebarW: 264, terminalH: 300, composerManualH: 300 }) } });
    const app = boot(w);
    ok(w.input.style.height === '300px' && w.handle.attrs['aria-valuenow'] === '300', 'composerManualH=300 重载应还原 300 与 aria 300，得 ' + show(w));
    ok(layoutOf(w).composerManualH === 300, '重载不应改写已有手动高');
    w.scrollH = 60; app.autoGrow();
    ok(w.input.style.height === '300px' && w.handle.attrs['aria-valuenow'] === '300', '手动 300 输入 60 不回弹，得 ' + show(w));
    drag(w, 400, 440);
    ok(w.input.style.height === '260px' && w.handle.attrs['aria-valuenow'] === '260' && layoutOf(w).composerManualH === 260, '从 300 下拖 40 应到 260（无死区），得 ' + show(w));
    w.scrollH = 60;
    fire(w.handle, 'dblclick', {});
    ok(w.input.style.height === '96px' && w.handle.attrs['aria-valuenow'] === '96' && layoutOf(w).composerManualH === 0, '双击复位回 autoGrow 的新默认高度 96，得 ' + show(w));
  } else if (name === 'clamp') {
    const w = makeWorld({ store: { [LAYOUT_KEY]: JSON.stringify({ sidebarW: 264, terminalH: 300, composerManualH: 900 }) } });
    const app = boot(w);
    ok(w.input.style.height === '600px' && w.handle.attrs['aria-valuenow'] === '600', '持久化 900 应夹到 600，得 ' + show(w));
    ok(layoutOf(w).composerManualH === 600, '夹取后的值应回写 600，得 ' + JSON.stringify(layoutOf(w)));
    w.scrollH = 60; app.autoGrow(); ok(w.input.style.height === '600px', '夹取后的手动高固定');
  } else if (name === 'legacy48' || name === 'legacy300') {
    const oldVal = name === 'legacy48' ? 48 : 300;
    const w = makeWorld({ store: { [LAYOUT_KEY]: JSON.stringify({ sidebarW: 264, terminalH: 300, composerH: oldVal }) } });
    const app = boot(w);
    const l0 = layoutOf(w);
    ok(l0 && !('composerH' in l0), '旧 composerH 应从 localStorage 清掉，得 ' + JSON.stringify(l0));
    ok(l0 && l0.sidebarW === 264 && l0.terminalH === 300, '清理旧字段不得丢其它布局，得 ' + JSON.stringify(l0));
    ok(l0 && l0.composerManualH === 0, '清理后 composerManualH=0，得 ' + JSON.stringify(l0));
    ok(w.input.style.height === '' || w.input.style.height === undefined, '旧 composerH=' + oldVal + ' 不得被当成手动高，得 ' + show(w));
    ok(w.handle.attrs['aria-valuenow'] === '96', '旧值不生效 → aria 96，得 ' + show(w));
    w.scrollH = 120; app.autoGrow();
    ok(w.input.style.height === '120px' && w.handle.attrs['aria-valuenow'] === '120', '清理后仍按自动增高，得 ' + show(w));
    drag(w, 400, 350);
    ok(w.input.style.height === '170px' && layoutOf(w).composerManualH === 170, '清理后拖动正常 + 只写新字段，得 ' + show(w));
  } else if (name === 'computed') {
    const w = makeWorld({ computed: true, cssMin: 58, cssMax: 300 });
    const app = boot(w);
    ok(w.handle.attrs['aria-valuemin'] === '58' && w.handle.attrs['aria-valuemax'] === '300', 'bounds 取自 computed style（58/300），得 ' + w.handle.attrs['aria-valuemin'] + '/' + w.handle.attrs['aria-valuemax']);
    ok(w.handle.attrs['aria-valuenow'] === '58', '初始渲染高 58 → aria 58，得 ' + w.handle.attrs['aria-valuenow']);
    w.scrollH = 500; app.autoGrow();
    ok(w.input.style.height === '300px' && w.handle.attrs['aria-valuenow'] === '300', 'autoGrow 上限取 computed max 300，得 ' + show(w));
    drag(w, 400, 500);
    ok(w.input.style.height === '200px' && w.handle.attrs['aria-valuenow'] === '200', '拖动夹取也跟随 computed bounds，得 ' + show(w));
  } else if (name === 'responsive') {
    const w = makeWorld({ computed: true, cssMin: 96, cssMax: 600 });
    const app = boot(w);
    w.css.min = 80; w.css.max = 580; w.fireResize();
    ok(w.input.style.height === '80px' && w.handle.attrs['aria-valuemin'] === '80' && w.handle.attrs['aria-valuemax'] === '580' && w.handle.attrs['aria-valuenow'] === '80', '视口跨档后默认最小高与 aria 上下限随 computed style 更新，得 ' + show(w));
    w.scrollH = 500; app.autoGrow();
    ok(w.input.style.height === '500px' && w.handle.attrs['aria-valuenow'] === '500', '视口跨档后的自动增高继续跟随新 max，得 ' + show(w));
    drag(w, 400, 500);
    ok(w.input.style.height === '400px' && w.handle.attrs['aria-valuenow'] === '400', '跨档后拖动仍从当前渲染高度起算，得 ' + show(w));
    w.css.min = 450; w.fireResize();
    ok(w.input.style.height === '450px' && w.handle.attrs['aria-valuemin'] === '450' && w.handle.attrs['aria-valuenow'] === '450' && layoutOf(w).composerManualH === 450, '手动高度低于新下限时抬到下限并持久化，得 ' + show(w));
    w.css.min = 96; w.css.max = 600; w.fireResize();
    ok(w.input.style.height === '450px' && w.handle.attrs['aria-valuemin'] === '96' && w.handle.attrs['aria-valuenow'] === '450', '下限回落后保留合法手动高度，得 ' + show(w));
    key(w, 'Home');
    ok(w.input.style.height === '96px' && w.handle.attrs['aria-valuenow'] === '96', '动态上下限下 Home 仍到最小值，得 ' + show(w));
  } else if (name === 'markup') {
    const html = fs.readFileSync(path.join(__dirname, '../../../index.html'), 'utf8');
    const start = html.indexOf('class="composer-card"');
    const end = html.indexOf('id="terminal-panel"', start);
    const card = start >= 0 && end > start ? html.slice(start, end) : '';
    ok(start >= 0 && end > start, 'index.html 应有 composer-card 且包在终端面板之前');
    for (const id of ['input', 'btn-upload', 'btn-send', 'btn-update-task', 'btn-continue']) {
      ok(card.includes('id="' + id + '"'), '#' + id + ' 应位于输入卡内部');
    }
    ok(!html.includes('composer-inner'), '旧 composer-inner 结构已移除');
    ok(card.indexOf('id="input"') < card.indexOf('id="btn-upload"') && card.indexOf('id="btn-upload"') < card.indexOf('id="btn-send"'), '输入框与工具条顺序应保留在当前阅读顺序');
    const hiddenAt = (id) => new RegExp('id="' + id + '"[^>]*class="[^"]*\\bhidden\\b').test(html);
    ok(hiddenAt('composer') && hiddenAt('composer-splitter'), '首屏 #composer 与 #composer-splitter 默认带 hidden，快照到达前不先露出输入区');
  } else {
    fails.push('未知场景 ' + name);
  }
  if (fails.length) { console.error('COMPOSER-SMOKE-FAIL [' + name + '] ' + JSON.stringify(fails)); process.exit(1); }
  console.log('COMPOSER-SMOKE-OK [' + name + ']');
}

if (process.argv[2] === '--case') {
  runCase(process.argv[3]);
} else {
  const failed = [];
  for (const c of CASES) {
    const r = spawnSync(process.execPath, [__filename, '--case', c], { stdio: 'inherit' });
    const code = r.status === null || r.status === undefined ? 1 : r.status;
    if (code !== 0) failed.push(c);
  }
  if (failed.length) { console.error('COMPOSER-SMOKE-FAIL cases=' + failed.join(',')); process.exit(1); }
  console.log('COMPOSER-SMOKE-OK');
}
