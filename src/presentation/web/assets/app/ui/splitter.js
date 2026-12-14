/* 目的：通用可拖拽分隔条（VS Code/Zed 式）——指针拖拽 + 键盘 + 双击复位 + 夹取上下限。
 * 管：pointer 捕获拖拽、role=separator 与 aria 取值、方向键步进、双击复位。
 * 不管：尺寸语义与持久化（调用方给 get/set/reset）、具体布局（sidebar/composer/terminal）。
 * 联动：调用方传 handle 元素与尺寸回调；令牌化上下限由调用方给。 */

/**
 * @param {{ handle: any, orientation: 'vertical'|'horizontal', get: () => number,
 *   set: (px: number) => void, min: number, max: number, reset?: () => void, onResize?: (px: number) => void }} opts
 */
export function attachSplitter(opts) {
  const { handle, orientation, get, set, min, max, reset, onResize } = opts;
  const clamp = (v) => Math.max(min, Math.min(max, Math.round(v)));
  function apply(v) {
    const c = clamp(v);
    set(c);
    handle.setAttribute('aria-valuenow', String(c));
    if (onResize) onResize(c);
  }
  handle.setAttribute('role', 'separator');
  handle.setAttribute('aria-orientation', orientation);
  handle.setAttribute('aria-valuemin', String(min));
  handle.setAttribute('aria-valuemax', String(max));
  handle.tabIndex = 0;

  let dragging = false, startPos = 0, startSize = 0;
  const posOf = (e) => (orientation === 'vertical' ? e.clientX : e.clientY);
  handle.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    dragging = true; startPos = posOf(e); startSize = get();
    if (handle.setPointerCapture) handle.setPointerCapture(e.pointerId);
    e.preventDefault();
  });
  handle.addEventListener('pointermove', (e) => {
    if (!dragging) return;
    const delta = posOf(e) - startPos;
    // 竖向分隔条拖右变宽；横向分隔条在面板顶边，拖上变高。
    apply(startSize + (orientation === 'vertical' ? delta : -delta));
  });
  const end = (e) => {
    if (!dragging) return;
    dragging = false;
    if (handle.releasePointerCapture && e.pointerId != null) { try { handle.releasePointerCapture(e.pointerId); } catch (err) { /* 指针已失效 */ } }
  };
  handle.addEventListener('pointerup', end);
  handle.addEventListener('pointercancel', end);
  handle.addEventListener('keydown', (e) => {
    const step = e.shiftKey ? 64 : 16;
    let v = get();
    if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') v -= step;
    else if (e.key === 'ArrowRight' || e.key === 'ArrowDown') v += step;
    else if (e.key === 'Home') v = min;
    else if (e.key === 'End') v = max;
    else return;
    e.preventDefault();
    apply(v);
  });
  handle.addEventListener('dblclick', () => { if (reset) reset(); });
  apply(get());
}
