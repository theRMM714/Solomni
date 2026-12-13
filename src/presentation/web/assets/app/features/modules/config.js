/* 目的：模块配置表单——按 GET /api/modules/{id}/config 的声明渲染分组与字段，保存走 set_module_config。
 * 管：分组、字段类型（string / integer / number / boolean / enum 单选 / enum 多选 / list）、
 *     秘密字段掩码与清除、show_if 条件显示、说明收进帮助图标、保存与重置。
 * 不管：声明与校验（核心）、秘密值（只写不回显）、模块启停与信任（modules.js）。
 * 联动：modules.js 在模块卡片里挂载；动作入口 /api/actions/{id}；样式沿用 cfg-* / wf-* / chk。 */

export function moduleConfig(m, deps) {
  const { doc, api, ui, app } = deps;
  const sec = doc.createElement('div');
  sec.className = 'svc-sec';
  const head = doc.createElement('div');
  head.className = 'svc-row';
  const title = doc.createElement('span');
  title.className = 'svc-name';
  title.textContent = '配置';
  head.appendChild(title);
  const open = ui.btn('展开', 'btn');
  head.appendChild(open);
  sec.appendChild(head);
  let body = null;
  let loading = false;

  open.onclick = async () => {
    if (body) {
      body.classList.toggle('hidden');
      open.textContent = body.classList.contains('hidden') ? '展开' : '收起';
      return;
    }
    if (loading) return;
    loading = true;
    body = doc.createElement('div');
    sec.appendChild(body);
    body.appendChild(ui.emptyHint('加载中…'));
    try {
      const data = await api('GET', '/api/modules/' + encodeURIComponent(m.id) + '/config');
      body.innerHTML = '';
      render(body, data);
      open.textContent = '收起';
    } catch (e) {
      body.innerHTML = '';
      body.appendChild(ui.hint('读取配置失败：' + e.message, 'err'));
    } finally {
      loading = false;
    }
  };

  /** 一次渲染：声明 + 有效值 + 秘密字段状态。 */
  function render(box, data) {
    const groups = Array.isArray(data.groups) ? data.groups : [];
    const values = data.values || {};
    const secrets = data.secrets || {};
    const controls = [];
    const saveBar = doc.createElement('div');
    saveBar.className = 'svc-row';
    const status = doc.createElement('span');
    status.className = 'cfg-hint';
    if (data.vault === 'locked') {
      box.appendChild(ui.hint('密钥 vault 已锁定：涉密字段保存会失败；请先用 secret unlock 解锁，或用恢复口令解锁', 'warn'));
    }

    for (const group of groups) {
      const groupTitle = ui.div('cfg-sec-title', group.label);
      if (group.desc) groupTitle.appendChild(ui.help({ detail: group.desc }));
      box.appendChild(groupTitle);
      for (const f of group.fields || []) {
        const c = control(f, values[f.key], secrets[f.key]);
        controls.push(c);
        box.appendChild(c.node);
      }
    }

    // show_if：引用的字段值等于 equals 才显示；任何控件变化都重算一次（表单很小，全部重算最稳）。
    const apply = () => {
      for (const c of controls) {
        const f = c.field;
        if (!f.show_if) continue;
        const target = controls.find((x) => x.field.key === f.show_if.field);
        const current = target ? target.read() : undefined;
        const want = f.show_if.equals;
        const shown = current === want || (typeof current === 'number' && typeof want === 'number' && current === want);
        c.node.classList.toggle('hidden', !shown);
      }
    };
    for (const c of controls) {
      if (c.onChange) c.onChange(apply);
    }
    apply();

    const save = ui.btn('保存', 'btn btn-primary');
    save.onclick = async () => {
      const payload = { module: m.id, values: {}, secrets: {}, clear: [] };
      for (const c of controls) {
        const f = c.field;
        if (f.secret) {
          const v = c.readSecret();
          if (!v) continue;
          if (v.clear) payload.clear.push(f.key);
          else if (v.value !== undefined && v.value !== '') payload.secrets[f.key] = v.value;
          continue;
        }
        const v = c.read();
        if (v === undefined) continue;
        payload.values[f.key] = v;
      }
      status.textContent = '保存中…';
      status.className = 'cfg-hint';
      try {
        await api('POST', app.actionUrl('set_module_config'), payload);
        status.textContent = '已保存';
        status.className = 'cfg-hint ok';
        // 重新拉一次：缺省值、秘密字段“已配置”状态都以服务端为准。
        const fresh = await api('GET', '/api/modules/' + encodeURIComponent(m.id) + '/config');
        box.innerHTML = '';
        render(box, fresh);
      } catch (e) {
        status.textContent = '保存失败：' + e.message;
        status.className = 'cfg-hint err';
      }
    };

    const reset = ui.btn('重置', 'btn');
    let armed = false;
    let timer = 0;
    reset.onclick = async () => {
      if (!armed) {
        armed = true;
        reset.textContent = '确认重置（会清掉秘密值）';
        timer = setTimeout(() => { armed = false; reset.textContent = '重置'; }, 4000);
        return;
      }
      clearTimeout(timer);
      armed = false;
      reset.textContent = '重置';
      status.textContent = '重置中…';
      status.className = 'cfg-hint';
      try {
        await api('POST', app.actionUrl('reset_module_config'), { module: m.id });
        const fresh = await api('GET', '/api/modules/' + encodeURIComponent(m.id) + '/config');
        box.innerHTML = '';
        render(box, fresh);
      } catch (e) {
        status.textContent = '重置失败：' + e.message;
        status.className = 'cfg-hint err';
      }
    };

    saveBar.appendChild(save);
    saveBar.appendChild(reset);
    saveBar.appendChild(status);
    box.appendChild(saveBar);
  }

  /** 一个字段的控件：返回 { node, field, read, readSecret, onChange }。 */
  function control(f, current, secretState) {
    const label = f.label || f.key;
    const note = f.desc || '';
    if (f.secret) {
      const configured = !!(secretState && secretState.configured);
      const clear = ui.checkbox('清除此值', false);
      if (f.type === 'list') {
        // 多 key：值不回显，只能整组替换或清除；空表 = 保持原值。
        const chips = ui.chipList({
          values: [],
          placeholder: configured ? '已配置：输入新 key 回车可整组替换' : '输入一个 key 后回车',
          emptyText: configured ? '（已配置；留空保持不变）' : '（没有条目）',
        });
        const wrap = doc.createElement('div');
        wrap.className = 'wf-field';
        const lab = doc.createElement('div');
        lab.className = 'wf-label';
        lab.textContent = label + (f.required ? '（必填）' : '');
        if (note) lab.appendChild(ui.help({ detail: note }));
        wrap.appendChild(lab);
        wrap.appendChild(chips.node);
        wrap.appendChild(clear.wrap);
        return {
          node: wrap,
          field: f,
          onChange: null,
          read: () => undefined,
          readSecret: () => {
            const picked = chips.get();
            return { value: picked.length ? picked : undefined, clear: clear.box.checked };
          },
        };
      }
      const input = ui.textInput(configured ? '已配置（留空保持不变）' : '未配置', 'password');
      const wrap = doc.createElement('div');
      wrap.appendChild(ui.field(label + (f.required ? '（必填）' : ''), input, note ? { detail: note } : undefined));
      wrap.appendChild(clear.wrap);
      return {
        node: wrap,
        field: f,
        onChange: null,
        read: () => undefined,
        readSecret: () => ({
          value: input.value === '' ? undefined : input.value,
          clear: clear.box.checked,
        }),
      };
    }
    if (f.type === 'enum' && f.multiple) {
      const box = doc.createElement('div');
      box.className = 'wf-field';
      const lab = doc.createElement('div');
      lab.className = 'wf-label';
      lab.textContent = label + (f.required ? '（必填）' : '');
      if (note) lab.appendChild(ui.help({ detail: note }));
      box.appendChild(lab);
      const checks = [];
      const picked = new Set(Array.isArray(current) ? current : []);
      for (const v of f.values || []) {
        const c = ui.checkbox(v, picked.has(v));
        checks.push({ v, box: c.box });
        box.appendChild(c.wrap);
      }
      return {
        node: box,
        field: f,
        onChange: (fn) => checks.forEach((c) => c.box.addEventListener('change', fn)),
        read: () => checks.filter((c) => c.box.checked).map((c) => c.v),
        readSecret: () => null,
      };
    }
    if (f.type === 'enum') {
      const values = f.values || [];
      const cur = typeof current === 'string' ? current : (f.default != null ? String(f.default) : '');
      const sel = ui.selectInput(values.map((v) => ({ value: v, label: v })), cur);
      return wrapControl(ui.field(label + (f.required ? '（必填）' : ''), sel, note ? { detail: note } : undefined), f, () => sel.value, sel);
    }
    if (f.type === 'boolean') {
      const c = ui.checkbox(label, current === true);
      if (note) c.wrap.appendChild(ui.help({ detail: note }));
      return wrapControl(c.wrap, f, () => c.box.checked, c.box);
    }
    if (f.type === 'integer' || f.type === 'number') {
      const n = ui.numberInput(label + (f.required ? '（必填）' : ''), current != null ? current : '', f.min != null ? f.min : '', f.max != null ? f.max : '');
      return wrapControl(n.wrap, f, () => (n.input.value === '' ? undefined : Number(n.input.value)), n.input);
    }
    if (f.type === 'list') {
      const chips = ui.chipList({
        values: Array.isArray(current) ? current : [],
        placeholder: '添加一项后回车',
        emptyText: '（没有条目）',
      });
      const wrap = doc.createElement('div');
      wrap.className = 'wf-field';
      const lab = doc.createElement('div');
      lab.className = 'wf-label';
      lab.textContent = label + (f.required ? '（必填）' : '');
      if (note) lab.appendChild(ui.help({ detail: note }));
      wrap.appendChild(lab);
      wrap.appendChild(chips.node);
      return {
        node: wrap,
        field: f,
        onChange: (fn) => chips.node.addEventListener('change', fn),
        read: () => chips.get(),
        readSecret: () => null,
      };
    }
    const input = ui.textInput('');
    if (current != null) input.value = String(current);
    return wrapControl(ui.field(label + (f.required ? '（必填）' : ''), input, note ? { detail: note } : undefined), f, () => input.value, input, true);
  }

  function wrapControl(node, f, read, el, stringFallback) {
    return {
      node,
      field: f,
      onChange: (fn) => {
        el.addEventListener('input', fn);
        el.addEventListener('change', fn);
      },
      read: () => {
        const v = read();
        if (v === undefined || v === null) return stringFallback ? '' : undefined;
        return v;
      },
      readSecret: () => null,
    };
  }

  return sec;
}
