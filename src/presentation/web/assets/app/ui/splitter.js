/* 目的：通用可拖拽分隔条（VS Code/Zed 式）——指针拖拽 + 键盘 + 双击复位 + 夹取上下限。
 * 管：pointer 捕获拖拽（失败时退回 window 监听）、role=separator 与 aria 取值、方向键步进、双击复位。
 * 不管：尺寸语义与持久化（调用方给 get/set/reset）、具体布局（sidebar/composer/terminal）。
 * 联动：调用方传 handle 元素与尺寸回调；令牌化上下限由调用方给。 */

/**
 * @param {{ handle: any, orientation: 'vertical'|'horizontal', get: () => number,
 *   set: (px: number) => void, min: number | (() => number), max: number | (() => number),
 *   reset?: () => void, onResize?: (px: number) => void }} opts
 */
export function attachSplitter(opts) {
  const { handle, orientation, get, set, reset, onResize } = opts;
  const minOpt = opts.min;
  const maxOpt = opts.max;
  const minOf = typeof minOpt === 'function' ? minOpt : () => minOpt;
  const maxOf = typeof maxOpt === 'function' ? maxOpt : () => maxOpt;
  const clamp = (v) => Math.max(minOf(), Math.min(maxOf(), Math.round(v)));
  function paint(c) {
    handle.setAttribute('aria-valuenow', String(c));
    handle.setAttribute('aria-valuemin', String(minOf()));
    handle.setAttribute('aria-valuemax', String(maxOf()));
  }
  function apply(v) {
    const c = clamp(v);
    set(c);
    paint(c);
    if (onResize) onResize(c);
  }
  // 只按当前值同步 aria（不改尺寸、不写盘）；初始化、autoGrow、复位都走这里。
  function sync() {
    const c = clamp(get());
    paint(c);
    return c;
  }
  handle.setAttribute('role', 'separator');
  handle.setAttribute('aria-orientation', orientation);
  handle.tabIndex = 0;

  let dragging = false, activePointerId = null, startPos = 0, startSize = 0, windowHooked = false;
  const view = () => (handle.ownerDocument && handle.ownerDocument.defaultView) || null;
  const posOf = (e) => (orientation === 'vertical' ? e.clientX : e.clientY);
  // 指针身份不明的桩事件放行；真实事件只认按下那一根指针。
  const samePointer = (e) => activePointerId == null || e.pointerId == null || e.pointerId === activePointerId;

  function moveTo(e) {
    if (!dragging || !samePointer(e)) return;
    const delta = posOf(e) - startPos;
    // 竖向分隔条拖右变宽；横向分隔条在面板顶边，拖上变高。
    apply(startSize + (orientation === 'vertical' ? delta : -delta));
  }
  function end(e) {
    if (!dragging) return;
    if (e && !samePointer(e)) return;
    dragging = false;
    unhookWindow();
    const id = activePointerId;
    activePointerId = null;
    if (handle.releasePointerCapture && id != null) { try { handle.releasePointerCapture(id); } catch (err) { /* 指针已失效 */ } }
  }
  // pointer capture 不可用或抛错时，改在 window 上听完这一轮拖动。
  function hookWindow() {
    if (windowHooked) return;
    const v = view();
    if (!v || !v.addEventListener) return;
    windowHooked = true;
    v.addEventListener('pointermove', moveTo);
    v.addEventListener('pointerup', end);
    v.addEventListener('pointercancel', end);
  }
  function unhookWindow() {
    if (!windowHooked) return;
    windowHooked = false;
    const v = view();
    if (v && v.removeEventListener) {
      v.removeEventListener('pointermove', moveTo);
      v.removeEventListener('pointerup', end);
      v.removeEventListener('pointercancel', end);
    }
  }

  handle.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || e.isPrimary === false) return;
    dragging = true;
    activePointerId = e.pointerId == null ? null : e.pointerId;
    startPos = posOf(e);
    startSize = get();
    e.preventDefault();
    let captured = false;
    try {
      if (handle.setPointerCapture && e.pointerId != null) { handle.setPointerCapture(e.pointerId); captured = true; }
    } catch (err) { /* 捕获失败：改走 window 监听 */ }
    if (!captured) hookWindow();
  });
  handle.addEventListener('pointermove', moveTo);
  handle.addEventListener('pointerup', end);
  handle.addEventListener('pointercancel', end);
  handle.addEventListener('lostpointercapture', end);
  handle.addEventListener('keydown', (e) => {
    const step = e.shiftKey ? 64 : 16;
    let v = get();
    // 横向分隔条在面板顶边：上移 = 变高；竖向分隔条向右 = 变宽。
    const grow = orientation === 'horizontal' ? 'ArrowUp' : 'ArrowRight';
    const shrink = orientation === 'horizontal' ? 'ArrowDown' : 'ArrowLeft';
    if (e.key === grow) v += step;
    else if (e.key === shrink) v -= step;
    else if (e.key === 'Home') v = minOf();
    else if (e.key === 'End') v = maxOf();
    else return;
    e.preventDefault();
    apply(v);
  });
  handle.addEventListener('dblclick', () => { if (reset) { reset(); sync(); } });
  sync();
  return { sync };
}
