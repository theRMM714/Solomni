/* splitter 冒烟：夹取、键盘步进、指针拖拽（捕获/失败回退/指针身份/lostpointercapture）、双击复位、aria 与初始化不写尺寸。 */
const { attachSplitter } = require('./splitter.js');
const fails = [];
const ok = (cond, msg) => { if (!cond) fails.push(msg); };
function makeHandle() {
  return { attrs: {}, listeners: {}, tabIndex: -1, captured: 0, released: 0,
    setAttribute(k, v) { this.attrs[k] = String(v); },
    addEventListener(t, f) { (this.listeners[t] = this.listeners[t] || []).push(f); },
    setPointerCapture() { this.captured++; }, releasePointerCapture() { this.released++; } };
}
const key = (h, k, shift) => h.listeners.keydown[0]({ key: k, shiftKey: !!shift, preventDefault() {} });
const down = (h, ev) => h.listeners.pointerdown[0](Object.assign({ button: 0, pointerId: 1, preventDefault() {} }, ev));
const move = (h, ev) => h.listeners.pointermove[0](Object.assign({ pointerId: 1 }, ev));
const up = (h, ev) => h.listeners.pointerup[0](Object.assign({ pointerId: 1 }, ev));

// ---- 竖向：初始化只同步 aria，不调用 set（不写盘） ----
let size = 264; let setCalls = 0;
const h = makeHandle();
attachSplitter({ handle: h, orientation: 'vertical', get: () => size, set: (px) => { size = px; setCalls++; },
  min: 200, max: 480, reset: () => { size = 264; } });
ok(h.attrs.role === 'separator', 'role=separator');
ok(h.attrs['aria-orientation'] === 'vertical', 'aria-orientation');
ok(h.attrs['aria-valuemin'] === '200' && h.attrs['aria-valuemax'] === '480', 'aria 上下限');
ok(h.attrs['aria-valuenow'] === '264', '初始 aria-valuenow=get()，得 ' + h.attrs['aria-valuenow']);
ok(setCalls === 0, '初始化不调用 set（不写盘），实际 ' + setCalls);
ok(h.tabIndex === 0, '可聚焦');
key(h, 'ArrowRight'); ok(size === 280, '右移 +16，得 ' + size);
ok(h.attrs['aria-valuenow'] === '280', '键盘后 aria 更新，得 ' + h.attrs['aria-valuenow']);
key(h, 'ArrowLeft'); ok(size === 264, '左移 -16，得 ' + size);
for (let i = 0; i < 40; i++) key(h, 'ArrowRight');
ok(size === 480, '夹取上限 480，得 ' + size);
for (let i = 0; i < 60; i++) key(h, 'ArrowLeft');
ok(size === 200, '夹取下限 200，得 ' + size);
h.listeners.dblclick[0](); ok(size === 264, '双击复位 264，得 ' + size);
ok(h.attrs['aria-valuenow'] === '264', '双击复位后 aria 同步 264，得 ' + h.attrs['aria-valuenow']);
h.listeners.keydown[0]({ key: 'End', preventDefault() {} }); ok(size === 480, 'End → 上限 480，得 ' + size);
h.listeners.keydown[0]({ key: 'Home', preventDefault() {} }); ok(size === 200, 'Home → 下限 200，得 ' + size);
h.listeners.dblclick[0]();

// 拖拽：捕获 + 指针身份 + lostpointercapture 结束
down(h, { clientX: 100 });
ok(h.captured === 1, '拖拽捕获指针');
move(h, { clientX: 150, pointerId: 2 }); ok(size === 264, '别的指针 move 被忽略，得 ' + size);
move(h, { clientX: 150, pointerId: 1 }); ok(size === 314, '拖右 +50，得 ' + size);
up(h, { pointerId: 2 }); ok(h.released === 0 && h.captured === 1, '别的指针 up 不结束拖拽');
move(h, { clientX: 160, pointerId: 1 }); ok(size === 324, '活动指针继续生效，得 ' + size);
up(h, { pointerId: 1 });
ok(h.released === 1, '松开释放指针');
ok(h.attrs['aria-valuenow'] === '324', '拖动后 aria=324，得 ' + h.attrs['aria-valuenow']);
down(h, { clientX: 200, pointerId: 3 });
move(h, { clientX: 220, pointerId: 3 }); const afterLostMove = size;
ok(h.listeners.lostpointercapture && h.listeners.lostpointercapture.length === 1, '注册 lostpointercapture');
h.listeners.lostpointercapture[0]({ pointerId: 3 });
move(h, { clientX: 320, pointerId: 3 });
ok(size === afterLostMove, 'lostpointercapture 后不再跟随 move，得 ' + size);
up(h, { pointerId: 3 });

// capture 抛错：不冒泡；改在 window 上听完拖动，结束后撤监听
let wsize = 264; let wsets = 0;
const h2 = makeHandle();
h2.setPointerCapture = () => { throw new Error('InvalidPointerId 模拟'); };
const wl = {};
const win = {
  addEventListener(t, f) { (wl[t] = wl[t] || []).push(f); },
  removeEventListener(t, f) { if (wl[t]) wl[t] = wl[t].filter((x) => x !== f); },
};
h2.ownerDocument = { defaultView: win };
attachSplitter({ handle: h2, orientation: 'vertical', get: () => wsize, set: (px) => { wsize = px; wsets++; }, min: 200, max: 480 });
ok(wsets === 0, 'capture 失败场景初始化也不 set');
let threw = false; try { down(h2, { clientX: 100, pointerId: 7 }); } catch (e) { threw = true; }
ok(!threw, 'setPointerCapture 抛错不得冒泡');
ok((wl.pointermove || []).length === 1 && (wl.pointerup || []).length === 1 && (wl.pointercancel || []).length === 1, '捕获失败时在 window 上挂 move/up/cancel');
wl.pointermove[0]({ clientX: 160, pointerId: 7 }); ok(wsize === 324, 'window pointermove 生效，得 ' + wsize);
wl.pointerup[0]({ pointerId: 7 });
ok(wsize === 324 && (wl.pointermove || []).length === 0 && (wl.pointerup || []).length === 0, 'window pointerup 后撤掉监听');
down(h2, { button: 2, clientX: 100, pointerId: 8 });
ok((wl.pointermove || []).length === 0, '非左键按下不开始拖拽');

// ---- 横向：ArrowUp 变大 / ArrowDown 变小；拖动仍上拖变高 ----
let hh = 300; let hsets = 0; const hv = makeHandle();
attachSplitter({ handle: hv, orientation: 'horizontal', get: () => hh, set: (px) => { hh = px; hsets++; },
  min: 120, max: 800, reset: () => { hh = 300; } });
ok(hv.attrs['aria-orientation'] === 'horizontal', 'aria-orientation=horizontal');
ok(hv.attrs['aria-valuemin'] === '120' && hv.attrs['aria-valuemax'] === '800', '横向 aria 上下限');
ok(hv.attrs['aria-valuenow'] === '300', '横向初始 aria=300，得 ' + hv.attrs['aria-valuenow']);
ok(hsets === 0, '横向初始化不 set');
key(hv, 'ArrowDown'); ok(hh === 284, '横向下键应缩小 -16，得 ' + hh);
key(hv, 'ArrowUp'); ok(hh === 300, '横向上键应增大 +16，得 ' + hh);
for (let i = 0; i < 40; i++) key(hv, 'ArrowUp');
ok(hh === 800, '横向夹取上限 800，得 ' + hh);
for (let i = 0; i < 60; i++) key(hv, 'ArrowDown');
ok(hh === 120, '横向夹取下限 120，得 ' + hh);
hv.listeners.dblclick[0](); ok(hh === 300, '横向双击复位 300，得 ' + hh);
ok(hv.attrs['aria-valuenow'] === '300', '横向复位后 aria=300，得 ' + hv.attrs['aria-valuenow']);
hv.listeners.pointerdown[0]({ button: 0, clientY: 200, pointerId: 2, preventDefault() {} });
hv.listeners.pointermove[0]({ clientY: 150, pointerId: 2 }); ok(hh === 350, '横向上拖 +50，得 ' + hh);
hv.listeners.pointerup[0]({ pointerId: 2 });

// ---- 上下限可用取值函数传入；同步时不把当前值写回，键盘仍按最新上下限夹取 ----
let ds = 300; let dmin = 100; let dmax = 500;
const dh = makeHandle();
const dyn = attachSplitter({ handle: dh, orientation: 'horizontal', get: () => ds, set: (px) => { ds = px; },
  min: () => dmin, max: () => dmax });
ok(dh.attrs['aria-valuemin'] === '100' && dh.attrs['aria-valuemax'] === '500', '动态上下限初始化写入 aria');
dmin = 200; dmax = 400; dyn.sync();
ok(dh.attrs['aria-valuemin'] === '200' && dh.attrs['aria-valuemax'] === '400' && dh.attrs['aria-valuenow'] === '300', '上下限变化后 sync 更新 min/max，当前值不动');
key(dh, 'Home'); ok(ds === 200 && dh.attrs['aria-valuenow'] === '200', '动态下限下的 Home 取到 200，得 ' + ds);
dmin = 260; key(dh, 'Home'); ok(ds === 260 && dh.attrs['aria-valuemin'] === '260', '最新下限被读取并夹取到 260，得 ' + ds);
key(dh, 'End'); ok(ds === 400 && dh.attrs['aria-valuemax'] === '400', '动态上限下 End 取到 400，得 ' + ds);

if (fails.length) { console.error('SPLITTER-SMOKE-FAIL', fails); process.exit(1); }
console.log('SPLITTER-SMOKE-OK');
