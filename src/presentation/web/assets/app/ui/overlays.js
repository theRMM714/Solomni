/* 目的：浮层类组件（折叠、浮层菜单、toast、弹层关闭判据与弹层栈、锚定小卡片）。
 * 管：建节点、定位（夹在视口内）、点外面 / Esc 关闭；弹层栈保证 Esc 只关最上面一层；
 *   统一悬停（data-tip 锚定小卡片，悬停 / 聚焦显示，离开 / 失焦收起）。
 * 不管：浮层里装什么、关掉之后做什么（调用方的回调）；禁用态节点的原生 title 保留（浏览器对 disabled 控件不派发指针事件）。
 * 联动：挂载点 `#menu-root` / `#toast-root` 在 `assets/index.html`；样式在 `assets/ui.css`；
 *   弹层关闭判据见 `docs/presentation/web/README.md` 的「弹层关闭判据」。 */

export function createOverlays(dom, icons) {
  const { el, attr, doc } = dom;
  const g = dom.g;

  function fold(opts) {
    const o = opts || {};
    const d = el('details', 'fold' + (o.cls ? ' ' + o.cls : ''));
    if (o.open) d.open = true;
    const s = el('summary');
    s.appendChild(icons.icon('chevron-right'));
    s.appendChild(el('span', 'fold-label', o.label || ''));
    if (o.count != null) s.appendChild(el('span', 'fold-count', String(o.count)));
    d.appendChild(s);
    if (o.body) {
      const body = el('div', 'fold-body');
      body.appendChild(o.body);
      d.appendChild(body);
    }
    if (typeof o.onToggle === 'function') d.addEventListener('toggle', () => o.onToggle(!!d.open));
    return d;
  }

  /**
   * 说明按钮：圆框感叹号，点开锚定小卡片。放在字段标题旁（forms 的 label 行）
   * 或一段说明的末尾；里面装 lead / detail / safety，安全类文案仍由调用方常显、不藏。
   */
  function help(o) {
    const opts = o || {};
    const label = opts.label || '说明';
    const b = el('button', 'help-btn');
    b.type = 'button';
    attr(b, 'aria-label', label);
    attr(b, 'aria-expanded', 'false');
    b.appendChild(icons.icon('bang'));
    b.addEventListener('click', (e) => {
      if (e.preventDefault) e.preventDefault();
      if (e.stopPropagation) e.stopPropagation();
      if (openPopover && openPopover.anchor === b) { closePopover(); return; }
      const body = el('div', 'help-body');
      // 字段的 lead / detail 都只在帮助里读；每次点开时取现值，类型等动态说明换了会跟着变。
      const text = [opts.lead, opts.detail].filter(Boolean).join('\n\n');
      if (text) body.appendChild(el('p', 'help-text', text));
      if (opts.safety) {
        body.appendChild(el('p', 'detail-safety' + (opts.safetyKind ? ' ' + opts.safetyKind : ''), opts.safety));
      }
      popover(b, body, { label });
    });
    return b;
  }

  /**
   * 分层说明：lead 是第一层（做决定所需），detail 只藏在感叹号按钮里，safety 永远可见。
   * 返回一个块，可直接 append 到弹层正文或没有标题可挂的说明处。
   */
  function detail(o) {
    const opts = o || {};
    const wrap = el('div', 'detail');
    const line = el('div', 'detail-line');
    if (opts.detail) {
      // detail() 的 lead 仍在其旁边常显，所以帮助里只放 detail，别重复同一句。
      line.appendChild(help({ detail: opts.detail, label: opts.helpLabel || '说明' }));
    }
    if (opts.lead) line.appendChild(el('p', 'detail-lead', opts.lead));
    if (line.children.length) wrap.appendChild(line);
    if (opts.safety) {
      wrap.appendChild(el('p', 'detail-safety' + (opts.safetyKind ? ' ' + opts.safetyKind : ''), opts.safety));
    }
    return wrap;
  }

  let openMenu = null;
  function closeMenu() {
    if (!openMenu) return;
    const m = openMenu;
    openMenu = null;
    if (m._cleanup) m._cleanup();
    if (m.parentNode && m.parentNode.removeChild) m.parentNode.removeChild(m);
    else if (m.remove) m.remove();
  }

  function menu(anchor, items) {
    closeMenu();
    hideTip(); // 菜单与悬停 tip 不并存：打开菜单先收 tip
    const m = el('div', 'menu');
    attr(m, 'role', 'menu');
    for (const it of (items || [])) {
      if (it.sep) { m.appendChild(el('div', 'menu-sep')); continue; }
      const b = el('button', 'menu-item' + (it.danger ? ' danger' : ''));
      b.type = 'button';
      attr(b, 'role', 'menuitem');
      if (it.icon) b.appendChild(icons.icon(it.icon));
      b.appendChild(el('span', '', it.label || ''));
      if (it.disabled) {
        b.disabled = true;
        // 禁用态保留原生 title：指针事件被浏览器抑制，统一悬停小卡片收不到。
        if (it.reason) b.title = it.reason;
      }
      if (typeof it.onClick === 'function' && !it.disabled) {
        b.onclick = () => { closeMenu(); it.onClick(); };
      }
      m.appendChild(b);
    }
    const r = anchor && typeof anchor.getBoundingClientRect === 'function'
      ? anchor.getBoundingClientRect()
      : { left: 0, top: 0, bottom: 0 };
    const root = doc.querySelector('#menu-root') || doc.body;
    if (root) root.appendChild(m);
    // 菜单优先贴锚点下方；下方放不下就翻到上方（状态栏靠近视口底部，不翻会被裁掉）。
    const box = typeof m.getBoundingClientRect === 'function' ? m.getBoundingClientRect() : null;
    const vh = g.innerHeight || 600;
    const mh = (box && box.height) || Math.min(320, 44 * (items || []).length);
    let top = r.bottom + 4;
    if (top + mh > vh - 8) top = Math.max(8, r.top - mh - 4);
    if (m.style) {
      m.style.left = Math.round(r.left) + 'px';
      m.style.top = Math.round(top) + 'px';
    }
    openMenu = m;
    const onDown = (e) => { if (e.target !== m && !m.contains?.(e.target)) closeMenu(); };
    const onKey = (e) => {
      if (e.key === 'Escape') {
        if (e.stopPropagation) e.stopPropagation();
        closeMenu();
      }
    };
    if (doc.addEventListener) {
      doc.addEventListener('pointerdown', onDown, true);
      doc.addEventListener('keydown', onKey, true);
    }
    m._cleanup = () => {
      if (doc.removeEventListener) {
        doc.removeEventListener('pointerdown', onDown, true);
        doc.removeEventListener('keydown', onKey, true);
      }
    };
    return m;
  }

  function toast(kind, text) {
    const root = doc.querySelector('#toast-root');
    if (!root) return null;
    const n = el('div', 'toast ' + (kind || ''), text);
    attr(n, 'role', 'status');
    root.appendChild(n);
    while ((root.children || []).length > 3) {
      const first = root.children[0];
      if (root.removeChild) root.removeChild(first); else break;
    }
    g.setTimeout(() => {
      if (n.parentNode && n.parentNode.removeChild) n.parentNode.removeChild(n);
      else if (n.remove) n.remove();
    }, 2400);
    return n;
  }

  /* 弹层关闭判据：按下与松开都在遮罩上才算「点外面」。纯函数，冒烟直接测四种组合。 */
  function dismisses(overlay, downTarget, clickTarget) {
    return !!overlay && downTarget === overlay && clickTarget === overlay;
  }

  /* 弹层栈：Esc 只关最上面那层（notice 盖在 modal 上时不会一起关）。 */
  const layers = [];
  function bindDismiss(overlay, panel, close) {
    let down = null;
    const onDown = (e) => { down = e.target; };
    const onClick = (e) => {
      if (dismisses(overlay, down, e.target)) close();
      down = null;
    };
    const onKey = (e) => {
      if (e.key === 'Escape' && layers[layers.length - 1] === overlay) close();
    };
    overlay.addEventListener('pointerdown', onDown);
    overlay.addEventListener('click', onClick);
    if (doc.addEventListener) doc.addEventListener('keydown', onKey);
    layers.push(overlay);
    return () => {
      const i = layers.lastIndexOf(overlay);
      if (i >= 0) layers.splice(i, 1);
      if (overlay.removeEventListener) {
        overlay.removeEventListener('pointerdown', onDown);
        overlay.removeEventListener('click', onClick);
      }
      if (doc.removeEventListener) doc.removeEventListener('keydown', onKey);
    };
  }

  /* 锚定小卡片分两层：pinned（点击打开的固定卡：状态 chip 详情、help 说明）与 tip（data-tip 悬停 / 聚焦提示）。
   * 两层各有自己的状态与生命周期：pinned 打开期间不弹 tip、也不被 tip 顶掉；hideTip 只收 tip；
   * 菜单打开期间不弹 tip，打开菜单先收 tip。两层都挂 #menu-root，共用同一套视口夹取与关闭判据。 */
  let openPopover = null;
  let openTip = null;

  /// 挂在卡片上的统一交互：点外面 / Esc / 视口滚动收起，按视口夹取位置；返回清理函数与重定位。
  function mountCard(anchor, content, opts, onDismiss) {
    const o = opts || {};
    const node = el('div', 'popover' + (o.cls ? ' ' + o.cls : ''));
    attr(node, 'role', 'dialog');
    if (o.label) attr(node, 'aria-label', o.label);
    node.appendChild(content);
    const root = doc.querySelector('#menu-root') || doc.body;
    root.appendChild(node);
    // 锚点可能被整帧重建换掉：沿用最后一次量到的位置，别把卡片弹到 0,0。
    let lastRect = null;
    const place = () => {
      const now = anchor && typeof anchor.getBoundingClientRect === 'function'
        ? anchor.getBoundingClientRect()
        : null;
      if (now && (now.width || now.height || now.top || now.bottom)) lastRect = now;
      const r = lastRect || now || { left: 8, right: 128, top: 40, bottom: 64 };
      const box = typeof node.getBoundingClientRect === 'function'
        ? node.getBoundingClientRect()
        : { width: 360, height: 240 };
      const pw = box.width || 360;
      const ph = box.height || 240;
      const vw = g.innerWidth || 800;
      const vh = g.innerHeight || 600;
      let top = o.placement === 'bottom' ? r.bottom + 8 : r.top - ph - 8;
      // 上面放不下就翻到下面；无论翻到哪边，整张卡都夹在视口里（底边不越界）。
      if (o.placement !== 'bottom' && top < 8) top = r.bottom + 8;
      top = Math.max(8, Math.min(top, vh - ph - 8));
      const left = Math.max(8, Math.min(r.left, vw - pw - 8));
      if (node.style) {
        node.style.left = Math.round(left) + 'px';
        node.style.top = Math.round(top) + 'px';
      }
    };
    place();
    const onDown = (e) => {
      if (e.target === node || (node.contains && node.contains(e.target))) return;
      if (e.target === anchor || (anchor && anchor.contains && anchor.contains(e.target))) return;
      onDismiss();
    };
    const onKey = (e) => {
      if (e.key === 'Escape') {
        if (e.stopPropagation) e.stopPropagation();
        onDismiss();
      }
    };
    // 卡片外的滚动 → 收起（卡片是 fixed，锚点会跑）；卡片自己的滚动（长回执）不关。
    // #stream 的滚动不移动状态栏等容器外的锚点：不关；锚点就在 #stream 里才关。
    const onViewport = (e) => {
      const t = e && e.target;
      if (t && (t === node || (node.contains && node.contains(t)))) return;
      const stream = streamRoot(t);
      if (stream && !(stream.contains && stream.contains(anchor))) return;
      onDismiss();
    };
    if (doc.addEventListener) {
      doc.addEventListener('pointerdown', onDown, true);
      doc.addEventListener('keydown', onKey, true);
    }
    if (typeof g.addEventListener === 'function') {
      g.addEventListener('resize', place);
      g.addEventListener('scroll', onViewport, true);
    }
    return {
      node,
      place,
      cleanup: () => {
        if (doc.removeEventListener) {
          doc.removeEventListener('pointerdown', onDown, true);
          doc.removeEventListener('keydown', onKey, true);
        }
        if (typeof g.removeEventListener === 'function') {
          g.removeEventListener('resize', place);
          g.removeEventListener('scroll', onViewport, true);
        }
      },
    };
  }

  /// 滚动目标是否落在 #stream 子树里（#stream 的滚动不移动容器外的锚点）。
  function streamRoot(t) {
    let cur = t;
    while (cur) {
      if (cur.id === 'stream') return cur;
      cur = cur.parentNode || null;
    }
    return null;
  }

  function closePopover() {
    hideTip();
    if (!openPopover) return;
    const p = openPopover;
    openPopover = null;
    if (p._cleanup) p._cleanup();
    if (typeof p.onClose === 'function') p.onClose();
    if (p.node && p.node.parentNode) p.node.parentNode.removeChild(p.node);
    else if (p.node && p.node.remove) p.node.remove();
    if (p.anchor && p.anchor.setAttribute) p.anchor.setAttribute('aria-expanded', 'false');
  }

  function popover(anchor, content, opts) {
    const o = opts || {};
    hideTip();
    closePopover();
    const card = mountCard(anchor, content, o, closePopover);
    if (anchor && anchor.setAttribute) anchor.setAttribute('aria-expanded', 'true');
    openPopover = { anchor, node: card.node, onClose: o.onClose, _cleanup: card.cleanup };
    return { node: card.node, close: closePopover, place: card.place };
  }

  /* 统一悬停：带非空 data-tip 的节点悬停 / 聚焦时开锚定 tip 小卡片。
   * 顶替浏览器原生 title 与旧 CSS 单行气泡：气泡长在节点上，会被滚动容器（侧栏列表）裁掉；
   * tip 挂 #menu-root，不受容器裁剪。卡片不接鼠标（pointer-events: none），移入即视为离开锚点。
   * pinned 卡片 / 菜单打开期间不弹 tip；pinned 卡片内部的 data-tip 不触发 tip；空 data-tip 忽略。 */
  function hideTip() {
    if (!openTip) return;
    const t = openTip;
    openTip = null;
    if (t._cleanup) t._cleanup();
    if (t.node && t.node.parentNode) t.node.parentNode.removeChild(t.node);
    else if (t.node && t.node.remove) t.node.remove();
    if (t.anchor && t.anchor.setAttribute) t.anchor.setAttribute('aria-expanded', 'false');
  }
  function showTip(t) {
    if (!t) return;
    const text = t.dataset && t.dataset.tip;
    if (!text) return; // 空 data-tip 不弹
    if (openPopover || openMenu) return; // 钉住的卡片 / 菜单打开时，hover 不抢浮层
    if (openTip && openTip.anchor === t) return;
    hideTip();
    const card = mountCard(t, el('div', 'tip-body', text), { cls: 'tip', label: text }, hideTip);
    if (t.setAttribute) t.setAttribute('aria-expanded', 'true');
    openTip = { anchor: t, node: card.node, _cleanup: card.cleanup };
  }
  function tipOf(e) {
    const t = e && e.target;
    if (!t || typeof t.closest !== 'function') return null;
    // 已打开的 pinned 卡片内部的 data-tip 不触发悬停提示（否则悬停先关卡，链接点不到）。
    if (openPopover && openPopover.node && openPopover.node.contains && openPopover.node.contains(t)) return null;
    const hit = t.closest('[data-tip]');
    return hit && hit.dataset && hit.dataset.tip ? hit : null;
  }
  if (doc.addEventListener) {
    doc.addEventListener('pointerover', (e) => { const t = tipOf(e); if (t) showTip(t); else hideTip(); });
    doc.addEventListener('pointerout', (e) => {
      if (!openTip) return;
      const t = openTip.anchor;
      const to = e.relatedTarget;
      if (to && (to === t || (t.contains && t.contains(to)))) return;
      hideTip();
    });
    doc.addEventListener('focusin', (e) => { const t = tipOf(e); if (t) showTip(t); });
    doc.addEventListener('focusout', () => hideTip());
  }

  return { fold, help, detail, menu, closeMenu, toast, dismisses, bindDismiss, popover, closePopover };
}
