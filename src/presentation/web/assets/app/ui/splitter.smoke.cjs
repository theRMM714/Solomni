/* splitter 冒烟：夹取、键盘步进、指针拖拽、双击复位、aria 取值。 */
const { attachSplitter } = require('./splitter.js');
const fails = [];
const ok = (cond, msg) => { if (!cond) fails.push(msg); };
function makeHandle() {
  return { attrs: {}, listeners: {}, tabIndex: -1,
    setAttribute(k, v) { this.attrs[k] = String(v); },
    addEventListener(t, f) { (this.listeners[t] = this.listeners[t] || []).push(f); },
    setPointerCapture() { this.captured = true; }, releasePointerCapture() { this.released = true; } };
}
let size = 264;
const h = makeHandle();
attachSplitter({ handle: h, orientation: 'vertical', get: () => size, set: (px) => { size = px; },
  min: 200, max: 480, reset: () => { size = 264; } });
ok(h.attrs.role === 'separator', 'role=separator');
ok(h.attrs['aria-orientation'] === 'vertical', 'aria-orientation');
ok(h.attrs['aria-valuemin'] === '200' && h.attrs['aria-valuemax'] === '480', 'aria 上下限');
ok(h.tabIndex === 0, '可聚焦');
const key = (k) => h.listeners.keydown[0]({ key: k, preventDefault() {} });
key('ArrowRight'); ok(size === 280, '右移 +16，得 ' + size);
key('ArrowLeft'); ok(size === 264, '左移 -16，得 ' + size);
for (let i = 0; i < 40; i++) key('ArrowRight');
ok(size === 480, '夹取上限 480，得 ' + size);
for (let i = 0; i < 60; i++) key('ArrowLeft');
ok(size === 200, '夹取下限 200，得 ' + size);
h.listeners.dblclick[0](); ok(size === 264, '双击复位 264，得 ' + size);
h.listeners.pointerdown[0]({ button: 0, clientX: 100, pointerId: 1, preventDefault() {} });
ok(h.captured === true, '拖拽捕获指针');
h.listeners.pointermove[0]({ clientX: 150 }); ok(size === 314, '拖右 +50，得 ' + size);
h.listeners.pointerup[0]({ pointerId: 1 }); ok(h.released === true, '松开释放指针');
// 横向：拖上变高（delta 负 → 尺寸增）
let hh = 300; const hv = makeHandle();
attachSplitter({ handle: hv, orientation: 'horizontal', get: () => hh, set: (px) => { hh = px; }, min: 120, max: 800 });
hv.listeners.pointerdown[0]({ button: 0, clientY: 200, pointerId: 2, preventDefault() {} });
hv.listeners.pointermove[0]({ clientY: 150 }); ok(hh === 350, '横向上拖 +50，得 ' + hh);
if (fails.length) { console.error('SPLITTER-SMOKE-FAIL', fails); process.exit(1); }
console.log('SPLITTER-SMOKE-OK');
