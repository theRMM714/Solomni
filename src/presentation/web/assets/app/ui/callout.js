/* 目的：统一提示卡（Callout）组件——表单、设置、弹层与顶部状态带共用的语义提示。
 * 管：按 info / ok / warn / error 四态生成图标、标题、正文、条目、说明与操作区；默认在内容列水平居中，内部左对齐。
 * 不管：业务文案与跳转动作（调用方给）；一次性模态提示（ui.notice）与翻转 toast（ui.toast）的语义。
 * 联动：样式类 `.callout` 在 `assets/ui.css`，宽度令牌 `--w-callout` 在 `assets/tokens.css`，陈列见 `assets/dev/gallery.js`。 */

const TONES = { info: 'info', ok: 'check', warn: 'alert', error: 'alert' };

/// 建一张提示卡：默认宽度居中；密度 banner 时铺满状态带、内容仍收在居中列内。
export function createCallout(dom, icons, btn) {
  const { el, attr } = dom;

  function callout(opts) {
    const o = opts || {};
    const tone = Object.prototype.hasOwnProperty.call(TONES, o.tone) ? o.tone : 'info';
    const node = el('div', 'callout callout-' + tone + (o.density === 'banner' ? ' callout-banner' : ''));
    attr(node, 'role', tone === 'error' ? 'alert' : 'status');

    const mark = el('span', 'callout-mark');
    mark.appendChild(icons.icon(o.icon || TONES[tone]));
    node.appendChild(mark);

    const main = el('div', 'callout-main');
    if (o.title) main.appendChild(el('div', 'callout-title', o.title));
    if (o.text) main.appendChild(el('div', 'callout-text', o.text));

    const items = Array.isArray(o.items) ? o.items.filter(Boolean) : [];
    if (items.length) {
      const list = el('ul', 'callout-list');
      for (const item of items) {
        const li = el('li', 'callout-item');
        if (item && typeof item === 'object') {
          if (item.label) li.appendChild(el('span', 'callout-item-label', item.label));
          if (item.detail) li.appendChild(el('span', 'callout-item-detail', item.detail));
        } else {
          li.appendChild(el('span', 'callout-item-detail', String(item)));
        }
        list.appendChild(li);
      }
      main.appendChild(list);
    }

    if (o.note) main.appendChild(el('div', 'callout-note', o.note));

    const actions = Array.isArray(o.actions) ? o.actions.filter(Boolean) : [];
    if (actions.length) {
      const row = el('div', 'callout-actions');
      for (const action of actions) {
        if (!action || !action.label) continue;
        const b = btn(action.label, action.cls || 'btn');
        if (typeof action.onClick === 'function') b.onclick = action.onClick;
        row.appendChild(b);
      }
      if (row.children.length) main.appendChild(row);
    }

    node.appendChild(main);
    return node;
  }

  return { callout };
}
