/* 目的：表单类组件（文本 / 数字 / 多行 / 下拉 / 勾选 / 单选、带标签的字段、字符串名单的 chips 编辑件、只读枚举 chip 组、空态提示）。
 * 管：建节点；下拉原地换选项并保留当前选中（值已不在选项里时退回第一个）。
 * 不管：校验规则、选项从哪来、保存。
 * 联动：样式类 `.field-input` / `.wf-field` / `.chk` / `.chk-box` / `.chip-list` / `.chip-group` / `.reg-empty` 在 `assets/style.css` 与 `assets/ui.css`。 */

export function createForms(dom, overlays, icons) {
  const doc = dom.doc;

  function textInput(placeholder, type) {
    const i = doc.createElement('input');
    i.className = 'field-input'; i.placeholder = placeholder || ''; i.autocomplete = 'off';
    if (type) i.type = type;
    return i;
  }

  /// 帮助图标：lead / detail 都只进感叹号按钮里的说明，不再有常显的首层说明。
  function helpNode(copy) {
    return copy && (copy.lead || copy.detail) && overlays ? overlays.help(copy) : null;
  }

  /// 标签行：帮助图标在前、标签文字在后（全站统一，扫读时先看到「这里有说明」）。
  function labelNode(labelText, copy) {
    const lab = doc.createElement('div'); lab.className = 'wf-label';
    const h = helpNode(copy);
    if (h) { lab.appendChild(h); lab.dataset.help = '1'; }
    const text = doc.createElement('span');
    text.className = 'wf-label-text'; text.textContent = labelText;
    lab.appendChild(text);
    return lab;
  }

  /// 常显说明只留给 safety（不可逆 / 安全类）；lead / detail 都只走标签前的帮助图标。
  function attachNotes(wrap, copy) {
    if (!copy) return wrap;
    if (copy.safety) {
      const s = doc.createElement('p');
      s.className = 'detail-safety' + (copy.safetyKind ? ' ' + copy.safetyKind : '');
      s.textContent = copy.safety;
      wrap.appendChild(s);
    }
    return wrap;
  }

  function field(labelText, input, helpCopy) {
    const wrap = doc.createElement('div'); wrap.className = 'wf-field';
    wrap.appendChild(labelNode(labelText, helpCopy));
    wrap.appendChild(input);
    return attachNotes(wrap, helpCopy);
  }

  /**
   * 分组标题：整行居中、字号比字段标签大一档；帮助图标仍在文字之前。
   * 设置页的分组标题统一走这里，页面只给文字与可选的帮助文案。
   */
  function sectionTitle(text, helpCopy) {
    const h = doc.createElement('div'); h.className = 'form-sec-title';
    const help = helpNode(helpCopy);
    if (help) h.appendChild(help);
    const label = doc.createElement('span'); label.className = 'form-sec-title-text'; label.textContent = text;
    h.appendChild(label);
    return h;
  }

  /**
   * 把说明挂到已有字段上：仍用字段已有的标签行，把帮助图标放到标签文字之前。
   * 控件工厂（numberInput 等）先建好节点，调用方拿到 copy 再挂；lead / detail 只走帮助图标，
   * safety 仍按 attachNotes 常显。
   */
  function attachHelp(wrap, copy) {
    if (!wrap || !copy) return wrap;
    let lab = null;
    for (const n of wrap.children || wrap.childNodes || []) {
      if (n.className === 'wf-label') { lab = n; break; }
    }
    if (lab && (copy.lead || copy.detail) && !(lab.dataset && lab.dataset.help)) {
      let textEl = null;
      for (const n of lab.children || []) {
        if (n.className === 'wf-label-text') { textEl = n; break; }
      }
      if (!textEl) {
        textEl = doc.createElement('span');
        textEl.className = 'wf-label-text'; textEl.textContent = lab.textContent;
      }
      lab.innerHTML = '';
      lab.appendChild(helpNode(copy));
      lab.appendChild(textEl);
      if (lab.dataset) lab.dataset.help = '1';
    }
    return attachNotes(wrap, copy);
  }

  /// 输入框后缀单位：单位跟在控件后面说，不写进标签括号（如「可回收缓存总预算 [GiB]」）。
  function unitInput(input, unit) {
    const wrap = doc.createElement('span'); wrap.className = 'wf-unit';
    wrap.appendChild(input);
    const suffix = doc.createElement('span');
    suffix.className = 'wf-unit-suffix'; suffix.textContent = unit;
    wrap.appendChild(suffix);
    return wrap;
  }

  /**
   * 数字输入 + 标签 + 边界：返回 `{input, wrap}`（`wrap` 才是要挂进表单的节点）。
   * opts.unit = 控件后的单位；opts.help = 帮助图标里的说明（同 field 的第三参数）。
   */
  function numberInput(labelText, value, min, max, opts) {
    const o = opts || {};
    const input = textInput('', 'number');
    input.min = String(min); input.max = String(max);
    input.value = String(value === undefined || value === null ? '' : value);
    return { input, wrap: field(labelText, o.unit ? unitInput(input, o.unit) : input, o.help) };
  }

  function areaInput(placeholder) {
    const t = doc.createElement('textarea');
    t.className = 'field-input'; t.rows = 3; t.placeholder = placeholder || '';
    return t;
  }

  function selectInput(options, value) {
    const s = doc.createElement('select');
    s.className = 'field-input';
    for (const o of options) {
      const op = doc.createElement('option');
      op.value = o.value; op.textContent = o.label;
      s.appendChild(op);
    }
    if (value != null) s.value = value;
    return s;
  }

  function syncSelect(sel, options, current) {
    const want = current === undefined || current === null ? sel.value : current;
    sel.innerHTML = '';
    for (const o of options) {
      const op = doc.createElement('option');
      op.value = o.value; op.textContent = o.label;
      sel.appendChild(op);
    }
    const has = options.some((o) => o.value === want);
    sel.value = has ? want : (options.length ? options[0].value : '');
    return sel.value;
  }

  /// 勾选 / 单选的文字行：帮助图标在最前（与字段标签同一口径），文字在后。
  function choiceLine(labelText, helpCopy) {
    const line = doc.createElement('span'); line.className = 'chk-line';
    const h = helpNode(helpCopy);
    if (h) line.appendChild(h);
    const text = doc.createElement('span'); text.className = 'chk-label'; text.textContent = labelText;
    line.appendChild(text);
    return line;
  }

  function choice(type, labelText, checked, note, helpCopy) {
    const wrap = doc.createElement('label'); wrap.className = 'chk';
    const box = doc.createElement('input'); box.type = type; box.checked = !!checked;
    const mark = doc.createElement('span'); mark.className = 'chk-box';
    if (mark.setAttribute) mark.setAttribute('aria-hidden', 'true');
    const text = doc.createElement('span'); text.className = 'chk-text';
    text.appendChild(choiceLine(labelText, helpCopy));
    if (note) {
      const small = doc.createElement('span'); small.className = 'chk-note'; small.textContent = note;
      text.appendChild(small);
    }
    wrap.appendChild(box); wrap.appendChild(mark); wrap.appendChild(text);
    return { wrap, box };
  }

  /** 勾选：note 只给当前问题 / 状态；说明类文案放 helpCopy，只进帮助图标。 */
  function checkbox(labelText, checked, note, helpCopy) { return choice('checkbox', labelText, checked, note, helpCopy); }

  /**
   * 设置项里的开关行：左标签（帮助图标在前）+ 右勾选，与其它字段同一两列几何。
   * 标签仍进 aria-label，读屏读到的是同一句话；不重复画两遍文字。
   */
  function checkRow(labelText, checked, helpCopy) {
    const box = doc.createElement('input'); box.type = 'checkbox'; box.checked = !!checked;
    box.className = 'field-check';
    if (box.setAttribute) box.setAttribute('aria-label', labelText);
    const control = doc.createElement('label'); control.className = 'chk chk-only';
    const mark = doc.createElement('span'); mark.className = 'chk-box';
    if (mark.setAttribute) mark.setAttribute('aria-hidden', 'true');
    control.appendChild(box); control.appendChild(mark);
    return { wrap: field(labelText, control, helpCopy), box };
  }

  /** 单选：同 `group` 即互斥；`disabled` = 这一项此刻不可选。 */
  function radio(labelText, checked, group, disabled, note, helpCopy) {
    const r = choice('radio', labelText, checked, note, helpCopy);
    r.box.name = group; r.box.disabled = !!disabled;
    return r;
  }

  /// 说明块：面板里的段落容器，cls 决定是分区标题、提示行还是错误提示。
  function div(cls, text) {
    const d = doc.createElement('div'); d.className = cls;
    if (text != null) d.textContent = text;
    return d;
  }

  /// 旁注 / 提示：kind 是 err / warn / ok 时带对应配色（样式类 .cfg-hint）。
  function hint(text, kind) {
    return div('cfg-hint' + (kind ? ' ' + kind : ''), text);
  }

  function emptyHint(text) {
    const e = doc.createElement('div'); e.className = 'reg-empty'; e.textContent = text;
    return e;
  }

  /**
   * 一条**字符串名单**的 chips 编辑件（约定文档路径这类自由条目）：已选画成可移除的 chips，
   * 末尾一个输入框 + 「添加」（回车同效）。界面不判条目存在性——名单是**候选**，存不存在由后端判。
   * opts: { values, onChange, placeholder, addLabel, emptyText } → { node, get, set }。
   */
  function chipList(opts) {
    const o = opts || {};
    const box = doc.createElement('div');
    box.className = 'chip-list';
    let values = (Array.isArray(o.values) ? o.values : []).slice();

    function render() {
      box.innerHTML = '';
      if (!values.length) {
        const empty = doc.createElement('span');
        empty.className = 'chip-list-empty';
        empty.textContent = o.emptyText || '（没有条目）';
        box.appendChild(empty);
      }
      for (const v of values) {
        const chip = doc.createElement('span'); chip.className = 'chip';
        const label = doc.createElement('span'); label.className = 'chip-label'; label.textContent = v;
        const x = doc.createElement('button');
        x.type = 'button'; x.className = 'chip-x';
        x.setAttribute('aria-label', '移除 ' + v);
        if (x.dataset) x.dataset.tip = '移除 ' + v;
        if (icons && icons.icon) x.appendChild(icons.icon('close')); else x.textContent = '×';
        x.onclick = () => { values = values.filter((id) => id !== v); commit(); };
        chip.appendChild(label); chip.appendChild(x);
        box.appendChild(chip);
      }
      const input = doc.createElement('input');
      input.className = 'chip-add-input'; input.type = 'text';
      input.placeholder = o.placeholder || '';
      const add = doc.createElement('button');
      add.type = 'button'; add.className = 'chip-add';
      add.textContent = o.addLabel || '+ 添加';
      const submit = () => {
        const v = String(input.value || '').trim();
        if (!v || values.includes(v)) return;
        values.push(v); input.value = '';
        commit();
      };
      add.onclick = submit;
      input.addEventListener('keydown', (e) => { if (e && e.key === 'Enter') { e.preventDefault(); submit(); } });
      box.appendChild(input); box.appendChild(add);
    }

    function commit() {
      render();
      if (o.onChange) o.onChange(values.slice());
    }

    render();
    return {
      node: box,
      get: () => values.slice(),
      set: (v) => { values = (Array.isArray(v) ? v : []).slice(); render(); },
    };
  }

  /**
   * 只读枚举 chip 组：超过上限时保留头尾，中间用省略 chip；悬停看未显示项，读屏带未显示数量。
   * items: (string | {label, tip})[]；opts: { label?, max?, cls?, emptyText? }；max 缺省 6，传 0 关闭上限。
   */
  function chipGroup(items, opts) {
    const o = opts || {};
    const node = doc.createElement('div');
    node.className = 'chip-group' + (o.cls ? ' ' + o.cls : '');
    if (o.label) {
      const label = doc.createElement('span');
      label.className = 'chip-group-label';
      label.textContent = o.label;
      node.appendChild(label);
    }
    const list = (Array.isArray(items) ? items : []).map((it) => {
      if (it && typeof it === 'object') return { label: String(it.label == null ? '' : it.label), tip: it.tip || '' };
      return { label: String(it == null ? '' : it), tip: '' };
    }).filter((it) => it.label);
    if (!list.length) {
      const empty = doc.createElement('span');
      empty.className = 'chip-group-empty';
      empty.textContent = o.emptyText || '（无）';
      node.appendChild(empty);
      return node;
    }
    const wanted = o.max === undefined || o.max === null ? 6 : Number(o.max);
    const max = wanted > 0 ? Math.floor(wanted) : 0;
    const capped = max >= 3 && list.length > max;
    const tail = capped ? Math.floor((max - 1) / 2) : 0;
    const head = capped ? max - 1 - tail : list.length;
    const chip = (it) => {
      const c = doc.createElement('span');
      c.className = 'chip chip-static';
      c.textContent = it.label;
      if (it.tip) c.dataset.tip = it.tip;
      return c;
    };
    for (const it of list.slice(0, head)) node.appendChild(chip(it));
    if (capped) {
      const hidden = list.slice(head, list.length - tail);
      const more = doc.createElement('span');
      more.className = 'chip chip-static chip-more';
      more.textContent = '…';
      more.dataset.tip = '还有 ' + hidden.length + ' 项：' + hidden.map((it) => it.label).join('、');
      const sr = doc.createElement('span');
      sr.className = 'sr-only';
      sr.textContent = '还有 ' + hidden.length + ' 项';
      more.appendChild(sr);
      node.appendChild(more);
    }
    for (const it of list.slice(list.length - tail)) node.appendChild(chip(it));
    return node;
  }

  return { div, hint, textInput, field, sectionTitle, attachHelp, unitInput, numberInput, areaInput, selectInput, syncSelect, checkbox, checkRow, radio, emptyHint, chipList, chipGroup };
}
