/* 目的：模块配置弹层——按 GET /api/modules/{id}/config 的声明渲染分组与字段，保存走 set_module_config。
 * 管：打开配置弹层、分组与字段类型（string / integer / number / boolean / enum 单选 / enum 多选 / list）、
 *     秘密字段掩码与清除、show_if 条件显示、说明收进帮助图标、保存与重置（二次确认）、关闭不发请求。
 * 不管：声明与校验（核心）、秘密值（只写不回显）、模块启停与信任（modules.js）。
 * 联动：modules.js 的配置按钮调用 openModuleConfig；动作入口 /api/commands/{id}；
 *       弹层栈 ui/modal.js；样式沿用 cfg-* / wf-* / chk / mod-cfg。 */

import { isVersionConflict } from '../../stores/state.js';
export function openModuleConfig(m, deps) {
  const { doc, api, ui, app, state } = deps;
  ui.openModalLayer('配置 · ' + m.id, (c) => {
    const box = doc.createElement('div');
    box.className = 'mod-cfg';
    c.body.appendChild(box);
    box.appendChild(ui.emptyHint('加载中…'));

    // 操作区固定在弹层底部：正文再长也不把保存推出首屏。
    const actions = doc.createElement('div');
    actions.className = 'form-actions';
    const status = doc.createElement('span');
    status.className = 'cfg-hint mod-cfg-status';
    const reset = ui.btn('重置', 'btn');
    const cancel = ui.btn('取消', 'btn');
    cancel.onclick = c.close;
    const save = ui.btn('保存', 'btn btn-primary');
    actions.appendChild(status);
    actions.appendChild(reset);
    actions.appendChild(cancel);
    actions.appendChild(save);
    c.foot.appendChild(actions);

    let controls = [];
    let armed = false;
    let timer = 0;
    let baseVersion = c.captureModulesVersion ? c.captureModulesVersion() : (state ? state.modulesVersion : null);
    const bindVersion = (v) => {
      baseVersion = Number.isInteger(v) ? v : (state ? state.modulesVersion : null);
      
    };
    let dirty = false;
    let versionChangedWhileDirty = false;
    const modulesBlocked = () => !!(c.modulesBase && c.modulesBase.error);
    const applyDisabled = () => {
      const blocked = modulesBlocked();
      save.disabled = blocked;
      reset.disabled = blocked;
    };
    const markDirty = () => { dirty = true; };
    if (box.addEventListener) {
      box.addEventListener('input', markDirty);
      box.addEventListener('change', markDirty);
    }
    if (c.onModulesChange) c.onModulesChange(() => {
      if (c.modulesBase) c.modulesBase.error = (state ? state.modulesError : null);
      // 基线只能随完整重填的控件前进：外部变化绝不只改版本号；保留旧基线，保存由后端按冲突拒绝。
      if (baseVersion !== (state ? state.modulesVersion : null)) {
        versionChangedWhileDirty = true;
        hint('模块清单 / 状态 / 配置已在外部修改：当前表单仍是旧数据，请点“重新读取”后再保存', 'err');
      }
      applyDisabled();
    });
    applyDisabled();
    if (c.registerConflictReload) c.registerConflictReload(() => reloadConfig());

    const hint = (text, kind) => {
      status.textContent = text;
      status.className = 'cfg-hint mod-cfg-status' + (kind ? ' ' + kind : '');
    };

    /** 打开时拉一次（GET 只在这里与保存 / 重置成功后发生）。 */
    async function load() {
      box.innerHTML = '';
      box.appendChild(ui.emptyHint('加载中…'));
      try {
        const data = await api('GET', '/api/modules/' + encodeURIComponent(m.id) + '/config');
        box.innerHTML = '';
        dirty = false;
        versionChangedWhileDirty = false;
        bindVersion(data.version);
        render(data);
        applyDisabled();
      } catch (e) {
        box.innerHTML = '';
        box.appendChild(ui.callout({ tone: 'error', title: '读取配置失败', text: e.message }));
      }
    }

    async function reloadConfig() {
      const fresh = await api('GET', '/api/modules/' + encodeURIComponent(m.id) + '/config');
      box.innerHTML = '';
      dirty = false;
      versionChangedWhileDirty = false;
      bindVersion(fresh.version);
      render(fresh);
      applyDisabled();
      hint('');
    }

    /** 一次渲染：声明 + 有效值 + 秘密字段状态。 */
    function render(data) {
      const st = state || {};
      const groups = Array.isArray(data.groups) ? data.groups : [];
      const values = data.values || {};
      const secrets = data.secrets || {};
      const next = [];
      if (modulesBlocked()) {
        box.appendChild(ui.callout({
          tone: 'error',
          title: '模块清单 / 状态文件错误',
          text: c.modulesBase.error + '（已保留最后一次可用数据；保存与重置已停用，请修复文件后重新读取）',
        }));
      }
      if ((data.vault && data.vault !== 'unlocked') || st.vaultError) {
        box.appendChild(ui.callout({ tone: 'warn', title: data.vault === 'stale' ? '密钥库已失效' : '密钥库已锁定', text: '涉密字段保存会失败；' + (st.vaultError || '请先用 secret unlock 解锁，或用恢复口令解锁。') }));
        const reload = ui.btn ? ui.btn('重新读取密钥库', 'btn') : null;
        if (reload && c.mutate) {
          reload.onclick = async () => { try { await c.mutate('reload_secrets', {}); await reloadConfig(); } catch (e) { hint('重新读取失败：' + e.message, 'err'); } };
          box.appendChild(reload);
        }
      }
      for (const group of groups) {
        const groupTitle = ui.div('cfg-sec-title', group.label);
        if (group.desc) groupTitle.appendChild(ui.help({ detail: group.desc }));
        box.appendChild(groupTitle);
        for (const f of group.fields || []) {
          const c = control(f, values[f.key], secrets[f.key]);
          next.push(c);
          box.appendChild(c.node);
        }
      }
      controls = next;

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
    }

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
      if ((Object.keys(payload.secrets).length || payload.clear.length) && (((state || {}).vault && (state || {}).vault !== 'unlocked') || (state || {}).vaultError)) {
        hint('密钥库已锁定 / 失效：请先显式重新加载或解锁，再保存涉密字段', 'err');
        return;
      }
      hint('保存中…');
      try {
        if (c.mutate) await c.mutate('set_module_config', { ...payload, expected_version: baseVersion });
        else await api('POST', app.commandUrl('set_module_config'), { ...payload, expected_version: baseVersion });
        dirty = false;
        c.setMsg('');
        // 重新拉一次完整配置：控件与基线版本一起来自同一份新快照。
        await reloadConfig();
        hint('已保存', 'ok');
      } catch (e) {
        hint('保存失败：' + e.message, 'err');
        if (isVersionConflict(e)) c.setMsg(e.message, true);
      }
    };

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
      hint('重置中…');
      try {
        if (c.mutate) await c.mutate('reset_module_config', { module: m.id, expected_version: baseVersion });
        else await api('POST', app.commandUrl('reset_module_config'), { module: m.id, expected_version: baseVersion });
        dirty = false;
        c.setMsg('');
        await reloadConfig();
        hint('已重置', 'ok');
      } catch (e) {
        hint('重置失败：' + e.message, 'err');
        if (isVersionConflict(e)) c.setMsg(e.message, true);
      }
    };

    /** 一个字段的控件：返回 { node, field, read, readSecret, onChange }。 */
    function control(f, current, secretState) {
      const label = (f.label || f.key) + (f.required ? ' *' : '');
      const note = f.desc || '';
      const help = note ? { detail: note } : undefined;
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
          const wrap = ui.field(label, chips.node, help);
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
        const wrap = ui.field(label, input, help);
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
        const checksBox = doc.createElement('div');
        checksBox.className = 'wf-checks';
        const checks = [];
        const picked = new Set(Array.isArray(current) ? current : []);
        for (const v of f.values || []) {
          const c = ui.checkbox(v, picked.has(v));
          checks.push({ v, box: c.box });
          checksBox.appendChild(c.wrap);
        }
        return {
          node: ui.field(label, checksBox, help),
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
        return wrapControl(ui.field(label, sel, help), f, () => sel.value, sel);
      }
      if (f.type === 'boolean') {
        const c = ui.checkRow(label, current === true, help);
        return wrapControl(c.wrap, f, () => c.box.checked, c.box);
      }
      if (f.type === 'integer' || f.type === 'number') {
        const n = ui.numberInput(label, current != null ? current : '', f.min != null ? f.min : '', f.max != null ? f.max : '', { help });
        return wrapControl(n.wrap, f, () => (n.input.value === '' ? undefined : Number(n.input.value)), n.input);
      }
      if (f.type === 'list') {
        const chips = ui.chipList({
          values: Array.isArray(current) ? current : [],
          placeholder: '添加一项后回车',
          emptyText: '（没有条目）',
        });
        return {
          node: ui.field(label, chips.node, help),
          field: f,
          onChange: (fn) => chips.node.addEventListener('change', fn),
          read: () => chips.get(),
          readSecret: () => null,
        };
      }
      const input = ui.textInput('');
      if (current != null) input.value = String(current);
      return wrapControl(ui.field(label, input, help), f, () => input.value, input, true);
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

    load();
  });
}
