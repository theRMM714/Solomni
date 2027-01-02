/* 目的：设置中心的分页内容——供应商、模型、思考等级、设置表单与多选一弹层。
 * 管：这些页的控件搭建、读取与提交（经 app.* 调登记处与设置动作）。
 * 不管：弹层栈本身、设置中心的分页框架（见同目录 hub.js）、保存后的全局重绘。
 * 联动：hub.js 组装分页并调用本文件；本文件经 app 调用 openModalLayer / refreshState；数据来自 state 投影。
 */
import { settingsCopy } from './copy.js';

let doc, state, api, ui, app;
let icon, btn, busyButton, textInput, field, sectionTitle, numberInput, areaInput, selectInput, syncSelect, checkbox, checkRow, emptyHint, chipGroup;
/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, state, api, ui, app } = deps);
  ({ icon, btn, busyButton, textInput, field, sectionTitle, numberInput, areaInput, selectInput, syncSelect, checkbox, checkRow, emptyHint, chipGroup } = ui);
  Object.assign(root, { providersPage, thinkingTagsEditor, thinkingMapEditor, modelsPage, coreModelBlock, settingsForm, parseSettingLines, collectSettings, saveSettings, SETTINGS_PAGES, choiceModal, buildInstallUpdatesPage });
}
/* ---------- 设置①：供应商登记（录入 / 修改 / 删除） ---------- */
function providersPage(c) {
    const listWrap = doc.createElement('div'); listWrap.className = 'reg-list';
    const idIn = textInput('id');
    const urlIn = textInput('base_url');
    const keyIn = textInput('api_key（保存后不回显）', 'password');
    const save = btn('登记 / 更新', 'btn btn-primary btn-block');
    let formBaseline = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
    let formDirty = false;
    const markDirty = () => { formDirty = true; };
    const clearFields = () => { idIn.value = ''; urlIn.value = ''; keyIn.value = ''; };
    const bindFresh = () => {
      clearFields();
      formBaseline = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
      formDirty = false;
      if (c.syncRegistryBaseline) c.syncRegistryBaseline();
    };
    for (const el of [idIn, urlIn, keyIn]) if (el && el.addEventListener) {
      el.addEventListener('input', markDirty);
      el.addEventListener('change', markDirty);
    }
    if ((state.vault && state.vault !== 'unlocked') || state.vaultError) {
      c.body.appendChild(ui.callout({ tone: 'warn', title: state.vault === 'stale' ? '密钥库已失效' : '密钥库已锁定', text: '供应商 key 不能保存；' + (state.vaultError || '请输入恢复口令解锁，或显式重新读取密钥库。') }));
      const reload = btn('重新读取密钥库', 'btn');
      reload.onclick = async () => { try { await c.mutate('reload_secrets', {}); c.setMsg('已重新读取密钥库'); rebuild(); } catch (e) { c.setMsg('重新读取失败：' + e.message, true); } };
      c.body.appendChild(reload);
      const unlock = btn('用恢复口令解锁', 'btn');
      unlock.onclick = async () => {
        const passphrase = await ui.promptBox('解锁密钥 vault', '恢复口令（不会回显）', '', '解锁');
        if (!passphrase) return;
        try {
          await c.mutate('unlock_secrets', { passphrase });
          c.setMsg('密钥 vault 已解锁');
          rebuild();
        } catch (e) { c.setMsg('解锁失败：' + e.message, true); }
      };
      c.body.appendChild(unlock);
    }

    function rebuild() {
      listWrap.innerHTML = '';
      if (!state.providers.length) { listWrap.appendChild(emptyHint('（暂无供应商）')); return; }
      const listBaseline = state.registryVersion;
      for (const p of state.providers) {
        const row = doc.createElement('div'); row.className = 'reg-item';
        const main = doc.createElement('div'); main.className = 'reg-main';
        const id = doc.createElement('div'); id.className = 'reg-id'; id.textContent = p.id;
        const sub = doc.createElement('div'); sub.className = 'reg-sub'; sub.textContent = p.base_url;
        main.appendChild(id); main.appendChild(sub);
        const acts = doc.createElement('div'); acts.className = 'reg-acts';
        const edit = btn('编辑', 'link-btn');
        edit.onclick = () => {
          idIn.value = p.id; urlIn.value = p.base_url; keyIn.value = '';
          formDirty = true;
          c.setMsg('编辑 ' + p.id + '：api_key 需重新填写');
        };
        const del = btn('删除', 'link-btn danger');
        del.onclick = async () => {
          try {
            await c.mutate('remove_provider', { id: p.id, expected_version: listBaseline });
            rebuild();
            c.setMsg('已删除 ' + p.id);
          } catch (e) { c.setMsg(e.message, true); }
        };
        acts.appendChild(edit); acts.appendChild(del);
        row.appendChild(main); row.appendChild(acts);
        listWrap.appendChild(row);
      }
    }

    save.onclick = async () => {
      if ((state.vault && state.vault !== 'unlocked') || state.vaultError) { c.setMsg('密钥库已锁定 / 失效：请先显式重新加载或解锁，再保存供应商密钥', true); return; }
      const id = idIn.value.trim(), url = urlIn.value.trim(), key = keyIn.value;
      if (!id || !url || !key) { c.setMsg('id / base_url / api_key 均不能为空', true); return; }
      try {
        await c.mutate('upsert_provider', { id, base_url: url, api_key: key, expected_version: formBaseline });
        bindFresh();
        rebuild();
        c.setMsg('已保存：' + id);
      } catch (e) { c.setMsg(e.message, true); }
    };

    // 供应商变了：模型页的供应商下拉 / 发现区靠这条通知同步（它们可能已经建好并缓存）。
    c.onRegistryChange(() => {
      const current = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
      if (!formDirty) {
        // 控件空白（真正无输入）时重填并推进基线；用户直接改过值（即便触发事件前）保留旧基线，保存只能冲突。
        if (!idIn.value && !urlIn.value && !keyIn.value) bindFresh();
      } else if (current !== formBaseline) c.setMsg(settingsCopy.registryConflictDirty, true);
      rebuild();
    });
    if (typeof c.registerConflictReload === 'function') c.registerConflictReload(() => { bindFresh(); rebuild(); }, ['upsert_provider', 'remove_provider']);
    rebuild();
    c.body.appendChild(sectionTitle('已登记供应商'));
    c.body.appendChild(listWrap);
    const form = doc.createElement('div'); form.className = 'form-col';
    form.appendChild(field('id', idIn));
    form.appendChild(field('base_url', urlIn));
    form.appendChild(field('api_key', keyIn));
    form.appendChild(save);
    c.body.appendChild(sectionTitle('登记 / 更新供应商'));
    c.body.appendChild(form);
}

/* ---------- 思考等级标签 / 模型档位映射 ---------- */
/** 思考等级标签编辑器：标签就是档位，顺序即界面顺序，界面显示与模型映射都用这一串。
 *  约束：非空、不重复、无首尾空白、无控制字符（与后端校验一致）；不限制字符集。 */
function thinkingTagsEditor(levels) {
  const node = doc.createElement('div');
  node.className = 'tag-editor';
  const chips = doc.createElement('div');
  chips.className = 'mod-chips';
  const addRow = doc.createElement('div');
  addRow.className = 'wf-inline';
  const input = textInput('新档位');
  input.className = 'field-input tag-input';
  const add = btn('+ 添加档位', 'mod-add');
  const errBox = doc.createElement('div'); errBox.className = 'callout-host hidden';
  const control = /[\u0000-\u001f\u007f-\u009f]/;
  addRow.appendChild(input); addRow.appendChild(add);
  node.appendChild(chips); node.appendChild(errBox);

  const ids = [];
  for (const l of levels || []) {
    const id = String((l && l.id) || '').trim();
    if (!id || ids.indexOf(id) >= 0) continue;
    ids.push(id);
  }

  function showError(text) {
    errBox.innerHTML = '';
    if (!text) { errBox.className = 'callout-host hidden'; return; }
    errBox.className = 'callout-host';
    errBox.appendChild(ui.callout({ tone: 'error', title: '思考等级无效', text: text }));
  }
  function render() {
    chips.innerHTML = '';
    if (!ids.length) {
      const empty = doc.createElement('span');
      empty.className = 'mod-chips-empty';
      empty.textContent = '（还没有档位：至少加一个）';
      chips.appendChild(empty);
      chips.appendChild(addRow);
      return;
    }
    for (const id of ids) {
      const chip = doc.createElement('span');
      chip.className = 'mod-chip';
      const label = doc.createElement('span');
      label.className = 'mod-chip-label';
      label.textContent = id;
      chip.dataset.tip = id;
      const x = btn('', 'mod-chip-x');
      x.dataset.tip = '移除 ' + id;
      x.setAttribute('aria-label', '移除 ' + id);
      x.appendChild(ui.icon('close'));
      x.onclick = () => {
        const i = ids.indexOf(id);
        if (i >= 0) ids.splice(i, 1);
        showError('');
        render();
      };
      chip.appendChild(label); chip.appendChild(x);
      chips.appendChild(chip);
    }
    chips.appendChild(addRow);
  }
  function addLevel() {
    const raw = String(input.value || '').trim();
    if (!raw) { showError('思考档位不能为空'); return; }
    if (ids.indexOf(raw) >= 0) { showError('思考档位已存在：' + raw); return; }
    if (control.test(raw)) { showError('思考档位不能包含控制字符'); return; }
    ids.push(raw);
    input.value = '';
    showError('');
    render();
    if (typeof input.focus === 'function') input.focus();
  }
  add.onclick = addLevel;
  input.addEventListener('keydown', (e) => {
    if (e && e.key === 'Enter') addLevel();
  });
  function validate() {
    if (!ids.length) {
      showError('思考等级至少要有一个档位');
      return '思考等级至少要有一个档位';
    }
    for (const id of ids) {
      if (control.test(id)) {
        const msg = '思考档位不能包含控制字符：' + id;
        showError(msg);
        return msg;
      }
    }
    showError('');
    return '';
  }
  function list() {
    return ids.map((id) => ({ id }));
  }
  function set(levels) {
    ids.splice(0, ids.length);
    for (const l of levels || []) {
      const id = String((l && l.id) || '').trim();
      if (id && ids.indexOf(id) < 0) ids.push(id);
    }
    showError('');
    render();
  }
  render();
  return { node, list, validate, set };
}

/** 模型思考映射：一行 = 左选档位、右填请求体片段；已映射的档位在其它行不可再选。
 *  约束：每行值非空；{...} 必须是 JSON 对象；默认档只能从已映射的档里选（后端同一条）。 */
function thinkingMapEditor() {
  const mapping = doc.createElement('div');
  mapping.className = 'think-editor';
  const rowsBox = doc.createElement('div');
  rowsBox.className = 'think-rows';
  const empty = ui.hint('（还没有映射：这个模型不发思考参数）');
  const addRow = doc.createElement('div');
  addRow.className = 'wf-inline';
  const add = btn('+ 添加映射', 'mod-add');
  addRow.appendChild(add);
  const defSel = selectInput([{ value: '', label: '（不指定：随供应商默认）' }], '');
  const defaultField = field('思考默认档', defSel, settingsCopy.thinkingDefault);
  mapping.appendChild(rowsBox);
  mapping.appendChild(empty);
  mapping.appendChild(addRow);

  const rows = [];
  const catalog = () => app.thinkingLevels();
  function findLevel(id) {
    return catalog().find((l) => l.id === id) || null;
  }
  function optionFor(id) {
    const l = findLevel(id);
    return { value: id, label: l ? id : id + '（已不在目录）' };
  }
  function usedByOthers(row) {
    const used = new Set();
    for (const r of rows) if (r !== row && r.level) used.add(r.level);
    return used;
  }
  function optionsFor(row) {
    const used = usedByOthers(row);
    const opts = [];
    if (!row.level) opts.push({ value: '', label: '（选择档位）' });
    for (const l of catalog()) {
      if (used.has(l.id) && l.id !== row.level) continue;
      if (!opts.some((o) => o.value === l.id)) opts.push({ value: l.id, label: l.id });
    }
    if (row.level && !findLevel(row.level) && !opts.some((o) => o.value === row.level)) {
      opts.push({ value: row.level, label: row.level + '（已不在目录）' });
    }
    if (!opts.length) opts.push({ value: '', label: '（没有可用档位）' });
    return opts;
  }
  function createRow(level, value) {
    const row = { level: level || '', value: value || '', sel: null, input: null, node: null };
    const node = doc.createElement('div');
    node.className = 'think-row';
    const sel = selectInput([], row.level);
    const eq = doc.createElement('span');
    eq.className = 'think-eq';
    eq.textContent = '=';
    const input = textInput('参数（如 high 或 {"thinking":{"type":"disabled"}}）');
    input.className = 'field-input think-value';
    input.value = row.value;
    input.addEventListener('input', () => { row.value = input.value; });
    const del = btn('', 'link-btn danger');
    del.dataset.tip = '移除这一行';
    del.setAttribute('aria-label', '移除这一行');
    del.appendChild(ui.icon('close'));
    del.onclick = () => removeRow(row);
    sel.onchange = () => { row.level = sel.value; syncAll(); };
    node.appendChild(sel); node.appendChild(eq); node.appendChild(input); node.appendChild(del);
    row.node = node; row.sel = sel; row.input = input;
    rowsBox.appendChild(node);
    rows.push(row);
    return row;
  }
  function removeRow(row) {
    const i = rows.indexOf(row);
    if (i >= 0) rows.splice(i, 1);
    if (row.node && row.node.parentNode) row.node.parentNode.removeChild(row.node);
    syncAll();
  }
  function syncRow(row) {
    const v = syncSelect(row.sel, optionsFor(row), row.level);
    if (v !== row.level) row.level = v;
  }
  function defaultOptions() {
    const opts = [{ value: '', label: '（不指定：随供应商默认）' }];
    for (const row of rows) {
      if (!row.level || opts.some((o) => o.value === row.level)) continue;
      opts.push(optionFor(row.level));
    }
    return opts;
  }
  function syncDefault(want) {
    return syncSelect(defSel, defaultOptions(), want === undefined ? defSel.value : want);
  }
  function syncRows() {
    for (const row of rows) syncRow(row);
    empty.style.display = rows.length ? 'none' : '';
    const cat = catalog();
    const unused = cat.filter((l) => !rows.some((r) => r.level === l.id));
    if (!cat.length) {
      add.disabled = true;
      add.textContent = '+ 添加映射';
      // 禁用态保留原生 title（指针事件被浏览器抑制）。
      add.title = '先在设置页添加思考等级';
    } else if (!unused.length) {
      add.disabled = true;
      add.textContent = '（档位都已映射）';
      add.title = '所有思考等级都已映射';
    } else {
      add.disabled = false;
      add.textContent = '+ 添加映射';
      add.title = '再添加一行映射';
    }
  }
  function syncAll() {
    syncRows();
    syncDefault(defSel.value);
  }
  function addMapping() {
    const used = new Set(rows.map((r) => r.level).filter(Boolean));
    const next = catalog().find((l) => !used.has(l.id));
    if (!next) return;
    createRow(next.id, '');
    syncAll();
  }
  add.onclick = addMapping;

  function setSpec(spec) {
    rowsBox.innerHTML = '';
    rows.length = 0;
    defSel.value = '';
    const map = (spec && spec.levels) || {};
    const ids = catalog().map((l) => l.id);
    const known = ids.filter((id) => Object.prototype.hasOwnProperty.call(map, id));
    const unknown = Object.keys(map).filter((id) => ids.indexOf(id) < 0).sort();
    for (const id of known.concat(unknown)) {
      const raw = map[id];
      createRow(id, typeof raw === 'string' ? raw : JSON.stringify(raw));
    }
    syncRows();
    syncDefault((spec && spec.default) || '');
  }
  function refresh() { syncAll(); }
  function read() {
    const levels = {};
    const seen = new Set();
    for (const row of rows) {
      const level = String(row.level || '').trim();
      const raw = String(row.value || '').trim();
      if (!level) return { error: '有一行还没选思考档位' };
      if (seen.has(level)) return { error: '思考档位 ' + level + ' 重复' };
      seen.add(level);
      if (!raw) return { error: '思考档位 ' + level + ' 的映射不能为空' };
      if (raw.charAt(0) === '{') {
        try {
          const obj = JSON.parse(raw);
          if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
            return { error: '思考档位 ' + level + ' 的映射必须是 JSON 对象' };
          }
          levels[level] = obj;
        } catch (e) {
          return { error: '思考档位 ' + level + ' 的 JSON 不合法：' + e.message };
        }
      } else {
        levels[level] = raw;
      }
    }
    const want = String(defSel.value || '').trim();
    if (want && !seen.has(want)) return { error: '思考默认档 ' + want + ' 没有映射' };
    return { spec: { default: want || null, levels } };
  }

  setSpec({ default: null, levels: {} });
  return { mapping, defaultField, setSpec, refresh, read };
}

/* ---------- 设置②：模型登记（录入 / 修改 / 删除 + 供应商模型发现） ---------- */
function modelsPage(c, coreBody) {
    const listWrap = doc.createElement('div'); listWrap.className = 'reg-list';
    const discWrap = doc.createElement('div'); discWrap.className = 'reg-list';
    const coreWrap = coreBody || doc.createElement('div');
    const idIn = textInput('id');
    const nameIn = textInput('展示名');
    const apiIn = textInput('真正发给供应商的模型串');
    const providerSel = selectInput(state.providers.map((p) => ({ value: p.id, label: p.id })), null);
    const noteIn = textInput('能力说明');
    // 上下文窗口：0 / 留空 = 用户不填；自动压缩按 128K 兜底（见后端 DEFAULT_CONTEXT_TOKENS）。
    const ctxIn = numberInput('上下文窗口', 0, 0, 2000000,
      { unit: 'tokens', help: settingsCopy.modelContext });
    // 工具调用形态：标准 / 仅 shell 都保存前实测；手写信封显式选择，不测试。
    const toolsSel = selectInput([
      { value: 'standard', label: '标准' },
      { value: 'shell-only', label: '仅 shell' },
      { value: 'envelope', label: '手写信封' },
    ], 'standard');
    // 思考强度：一行 = 左选档位、右填映射值；默认档只能从已映射的档里选。
    const thinkEditor = thinkingMapEditor();
    const save = btn('登记 / 更新', 'btn btn-primary btn-block');
    let formBaseline = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
    let formDirty = false;
    const markDirty = () => { formDirty = true; };
    for (const el of [idIn, nameIn, apiIn, providerSel, noteIn, ctxIn.input, toolsSel]) if (el && el.addEventListener) {
      el.addEventListener('input', markDirty);
      el.addEventListener('change', markDirty);
    }

    function syncProviderSelect() {
      syncSelect(providerSel, state.providers.map((p) => ({ value: p.id, label: p.id })), providerSel.value);
    }
    const clearModelForm = () => {
      idIn.value = ''; nameIn.value = ''; apiIn.value = ''; noteIn.value = ''; ctxIn.input.value = 0;
      const first = (state.providers && state.providers[0]) ? state.providers[0].id : '';
      syncSelect(providerSel, state.providers.map((p) => ({ value: p.id, label: p.id })), first);
      toolsSel.value = 'standard';
      thinkEditor.setSpec({ default: null, levels: {} });
      formDirty = false;
    };
    const bindFreshModel = () => {
      clearModelForm();
      formBaseline = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
      if (c.syncRegistryBaseline) c.syncRegistryBaseline();
    };

    function refreshCore() {
      coreWrap.innerHTML = '';
      coreModelBlock({ body: coreWrap, setMsg: c.setMsg, mutate: c.mutate }, false);
    }

    function rebuild() {
      listWrap.innerHTML = '';
      if (!state.models.length) { listWrap.appendChild(emptyHint('（暂无模型）')); return; }
      const listBaseline = state.registryVersion;
      for (const m of state.models) {
        const row = doc.createElement('div'); row.className = 'reg-item';
        const main = doc.createElement('div'); main.className = 'reg-main';
        const id = doc.createElement('div'); id.className = 'reg-id'; id.textContent = m.id;
        if (m.is_core) {
          const badge = doc.createElement('span'); badge.className = 'reg-core'; badge.textContent = '核心';
          id.appendChild(badge);
        }
        const tLevels = Object.keys((m.thinking && m.thinking.levels) || {});
        const tDefault = (m.thinking && m.thinking.default) || '随供应商默认';
        const chips = [];
        if (m.name && m.name !== m.id) chips.push({ label: '名称 ' + m.name });
        if (m.api_model && m.api_model !== m.id) chips.push({ label: '接口 ' + m.api_model });
        chips.push({ label: '供应商 ' + (m.provider || '未填') });
        chips.push({ label: '工具调用 ' + (m.tools === 'standard' ? '标准' : m.tools === 'shell-only' ? '仅 shell' : '手写信封') });
        chips.push(m.context
          ? { label: '窗口 ' + app.fmtTokens(m.context) + ' tokens', tip: m.context + ' tokens' }
          : { label: '窗口 128K 兜底', tip: '未填，压缩按 128K 兜底' });
        chips.push(tLevels.length
          ? { label: '思考 ' + tDefault, tip: '默认 ' + tDefault + '（' + tLevels.join(' / ') + '）' }
          : { label: '思考 未登记', tip: '未登记（不发思考参数）' });
        const sub = chipGroup(chips, { cls: 'reg-chips', max: 6 });
        const note = doc.createElement('div'); note.className = 'reg-note'; note.textContent = m.note || '';
        main.appendChild(id); main.appendChild(sub); main.appendChild(note);
        const acts = doc.createElement('div'); acts.className = 'reg-acts';
        if (!m.is_core) {
          // 登记完就有这条：不必再去上面的核心默认块里找同一个模型。
          const setCore = btn('设为核心', 'link-btn');
          setCore.onclick = async () => {
            try {
              await c.mutate('set_core_model', { id: m.id, expected_version: listBaseline });
              c.setMsg('核心 AI 默认模型：' + m.id);
            } catch (e) { c.setMsg(e.message, true); }
          };
          acts.appendChild(setCore);
        }
        const edit = btn('编辑', 'link-btn');
        edit.onclick = () => {
          idIn.value = m.id; nameIn.value = m.name; apiIn.value = m.api_model;
          providerSel.value = m.provider; noteIn.value = m.note || '';
          ctxIn.input.value = m.context || 0;
          toolsSel.value = m.tools || 'standard';
          thinkEditor.setSpec(m.thinking || { default: null, levels: {} });
          formDirty = true;
          c.setMsg('编辑 ' + m.id);
        };
        const del = btn('删除', 'link-btn danger');
        del.onclick = async () => {
          try {
            await c.mutate('remove_model', { id: m.id, expected_version: listBaseline });
            c.setMsg('已删除 ' + m.id);
          } catch (e) { c.setMsg(e.message, true); }
        };
        // 实测这条通道支不支持原生工具调用（要真实网络）：结论由后端如实回报，只写确定的结论。
        const probe = btn('测工具调用', 'link-btn');
        probe.onclick = async () => {
          probe.disabled = true;
          c.setMsg('正在实测 ' + m.id + ' 的工具调用支持（要发两条最小请求）…');
          try {
            const r = await c.mutate('probe_model_tools', { id: m.id, expected_version: listBaseline });
            const what = r.outcome === 'supported' ? '支持原生工具调用'
              : r.outcome === 'unsupported' ? '**不支持**原生工具调用（供应商拒了带 tools 的请求）'
              : '无法判定（供应商接受了 tools，但这次没有发起调用）';
            c.setMsg(what + '｜' + (r.detail || '') + '｜登记处现在是「' +
              (r.mode === 'standard' ? '标准' : r.mode === 'shell-only' ? '仅 shell' : '手写信封') + '」，下一次生成起生效');
          } catch (e) { c.setMsg(e.message, true); }
        };
        // 实测「工具调用历史怎么发回去」的几种写法（要真实网络；只报事实、不改登记处）。
        const probeReplay = btn('测发送形状', 'link-btn');
        probeReplay.onclick = async () => {
          probeReplay.disabled = true;
          c.setMsg('正在实测 ' + m.id + ' 的发送形状（历史 / 声明 / 配对三组判据，各发一次）…');
          try {
            const r = await api('POST', app.commandUrl('probe_request_shape'), { id: m.id });
            // 第二判据的含义随判据组变：history=读没读懂、callable=调不调得动、pairing=没有第二判据。
            const lines = (r.shapes || []).map((s) => {
              let verdict;
              if (!s.accepted) verdict = s.check === 'pairing' ? '拒(配对)' : (s.check === 'callable' ? '拒(声明)' : '被拒');
              else if (s.second === null || s.second === undefined) verdict = s.check === 'pairing' ? '收（只判收）' : '收';
              else if (s.second) verdict = s.check === 'history' ? '收+读懂' : (s.check === 'callable' ? '收+调得动' : '收+成立');
              else verdict = s.check === 'history' ? '收未懂' : (s.check === 'callable' ? '收+调不动' : '收+不成立');
              return verdict + '  ' + s.name + '  ' + (s.detail || '');
            });
            c.setMsg('发送形状（' + m.id + '）：\n' + lines.join('\n'));
          } catch (e) { c.setMsg(e.message, true); }
        };
        acts.appendChild(probeReplay); acts.appendChild(probe); acts.appendChild(edit); acts.appendChild(del);
        row.appendChild(main); row.appendChild(acts);
        listWrap.appendChild(row);
      }
    }

    function rebuildDiscover() {
      discWrap.innerHTML = '';
      if (!state.providers.length) { discWrap.appendChild(emptyHint('（暂无供应商，先登记供应商）')); return; }
      for (const p of state.providers) {
        const row = doc.createElement('div'); row.className = 'disc-row';
        const label = doc.createElement('span'); label.className = 'disc-id'; label.textContent = p.id;
        const go = btn('获取模型列表', 'link-btn');
        const chips = doc.createElement('div'); chips.className = 'chips';
        go.onclick = async () => {
          chips.innerHTML = '';
          c.setMsg('正在拉取 ' + p.id + ' 的模型列表…');
          try {
            const r = await api('POST', app.commandUrl('discover_models'), { id: p.id });
            const list = r.models || [];
            if (!list.length) { chips.appendChild(emptyHint('（未返回模型）')); }
            for (const name of list) {
              const chip = btn(name, 'chip');
              chip.onclick = () => {
                apiIn.value = name; providerSel.value = p.id;
                c.setMsg('已填入 api_model：' + name + '（供应商 ' + p.id + '）');
              };
              chips.appendChild(chip);
            }
            c.setMsg('获取到 ' + list.length + ' 个模型，点选填入 api_model');
          } catch (e) { c.setMsg(e.message, true); }
        };
        row.appendChild(label); row.appendChild(go); row.appendChild(chips);
        discWrap.appendChild(row);
      }
    }

    save.onclick = async () => {
      const think = thinkEditor.read();
      if (think.error) { c.setMsg(think.error, true); return; }
      const body = {
        id: idIn.value.trim(), name: nameIn.value.trim(), api_model: apiIn.value.trim(),
        provider: providerSel.value, note: noteIn.value.trim(),
        context: Number(ctxIn.input.value) || 0,
        tools: toolsSel.value,
        thinking: think.spec,
      };
      if (!body.id || !body.name || !body.api_model || !body.provider) {
        c.setMsg('id / 名字 / api_model / 供应商 均不能为空', true); return;
      }
      try {
        if (body.tools === 'standard' || body.tools === 'shell-only') {
          c.setMsg('正在保存：先实测原生工具调用与发送形状（几条最小请求，可能要几秒）…');
        }
        await c.mutate('upsert_model', { ...body, expected_version: formBaseline });
        bindFreshModel();
        c.setMsg('已保存：' + body.id +
          (state.core ? '' : '（还没有核心默认模型：点这一行的「设为核心」即可）'));
      } catch (e) { c.setMsg(e.message, true); }
    };

    // 登记处任何变化都只同步列表 / 下拉 / 核心块，不重建表单（轮询也会走到这里）。
    c.onRegistryChange(() => {
      const current = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
      if (!formDirty) {
        const pristine = !idIn.value && !nameIn.value && !apiIn.value && !noteIn.value && !Number(ctxIn.input.value);
        if (pristine) bindFreshModel();
      } else if (current !== formBaseline) c.setMsg(settingsCopy.registryConflictDirty, true);
      rebuild();
      rebuildDiscover();
      syncProviderSelect();
      refreshCore();
      thinkEditor.refresh();
    });
    if (typeof c.registerConflictReload === 'function') c.registerConflictReload(() => {
      bindFreshModel();
      rebuild();
      rebuildDiscover();
      syncProviderSelect();
      refreshCore();
      thinkEditor.refresh();
    }, ['upsert_model', 'remove_model', 'set_core_model', 'probe_model_tools']);
    rebuild(); rebuildDiscover(); syncProviderSelect(); refreshCore();
    if (!coreBody) c.body.appendChild(coreWrap);
    c.body.appendChild(sectionTitle('已登记模型'));
    c.body.appendChild(listWrap);
    const form = doc.createElement('div'); form.className = 'form-col';
    form.appendChild(field('id', idIn));
    form.appendChild(field('展示名', nameIn));
    form.appendChild(field('api_model', apiIn, settingsCopy.modelApi));
    form.appendChild(field('供应商', providerSel));
    form.appendChild(field('note', noteIn, settingsCopy.modelNote));
    // numberInput 返回 { input, wrap }，而 wrap **已经带标签**——直接把 wrap 挂上去
    //（传对象给 field 会让 appendChild 抛异常，整个表单就建不起来）。
    form.appendChild(ctxIn.wrap);
    form.appendChild(field('工具调用', toolsSel, settingsCopy.modelTools));
    form.appendChild(field('思考档位映射', thinkEditor.mapping, settingsCopy.thinkingMapping));
    form.appendChild(thinkEditor.defaultField);
    form.appendChild(save);
    c.body.appendChild(sectionTitle('登记 / 更新模型'));
    c.body.appendChild(form);
    c.body.appendChild(sectionTitle('从供应商获取模型'));
    c.body.appendChild(discWrap);
}

/* ---------- 设置③：核心 AI 默认模型 ---------- */
function coreModelBlock(c, subscribe) {
    const sel = selectInput(app.modelOptions(state.core), state.core);
    const save = btn('保存', 'btn btn-primary btn-block');
    let baseVersion = state.registryVersion;
    const sync = () => { baseVersion = state.registryVersion; syncSelect(sel, app.modelOptions(state.core), state.core || sel.value); };
    if (subscribe !== false && typeof c.onRegistryChange === 'function') c.onRegistryChange(sync);
    save.onclick = async () => {
      const id = sel.value;
      if (!id) { c.setMsg('请先登记模型', true); return; }
      try {
        await c.mutate('set_core_model', { id, expected_version: baseVersion });
        sync();
        c.setMsg('核心 AI 默认模型：' + id);
      } catch (e) { c.setMsg(e.message, true); }
    };
    if (!state.models.length) c.body.appendChild(emptyHint('（未登记模型，先到「模型登记」添加）'));
    c.body.appendChild(field('核心 AI 默认模型', sel));
    c.body.appendChild(save);
}

/* ---------- 设置④：基本设置 ---------- */
/// 设置 1–4 页共用的控件：一次建全，切页只切显示——保存是全量写，不能因为没建过某页丢改动。
function settingsForm() {
  const stream = checkRow('流式传输', state.settings.streaming, settingsCopy.streaming);
  const cot = checkRow('思维链显示', state.settings.show_reasoning, settingsCopy.reasoning);
  const to = numberInput('首响应超时', state.settings.llm_timeout_secs, 10, 3600,
    { unit: '秒', help: settingsCopy.firstResponseTimeout });
  const pct = numberInput('自动压缩阈值', state.settings.compact_at_percent, 0, 100,
    { unit: '%', help: settingsCopy.compactAt });
  const keep = numberInput('压缩保留比例', state.settings.compact_keep_percent, 0, 100,
    { unit: '%', help: settingsCopy.compactKeep });
  const compactModels = [{ value: '', label: '默认（会话同模型）' }].concat(
    (state.models || []).map((m) => ({
      value: m.id,
      label: m.name + '（' + m.id + (m.context ? ' · ' + m.context + ' tokens' : '') + '）',
    })),
  );
  if (state.settings.compact_model && !compactModels.some((o) => o.value === state.settings.compact_model)) {
    compactModels.push({ value: state.settings.compact_model, label: state.settings.compact_model + '（登记处已无此模型）' });
  }
  const compactModel = selectInput(compactModels, state.settings.compact_model || '');
  const promptHistory = numberInput('请求记录保留条数', state.settings.prompt_history == null ? 5 : state.settings.prompt_history, 0, 50,
    { unit: '条', help: settingsCopy.promptHistory });
  const guests = numberInput('虚拟机并发上限', state.settings.max_guests, 0, 64,
    { unit: '台', help: settingsCopy.guestLimits });
  const lim = state.settings.limits || {};
  const outbound = numberInput('出站请求并发上限', lim.outbound == null ? 8 : lim.outbound, 0, 64,
    { help: settingsCopy.ioOutbound });
  const outboundBg = numberInput('后台进程数量限制', lim.outbound_background == null ? 2 : lim.outbound_background, 0, 64,
    { help: settingsCopy.ioBackground });
  const processes = numberInput('进程并发上限', lim.processes == null ? 8 : lim.processes, 0, 64,
    { help: settingsCopy.ioProcesses });
  const perOwner = numberInput('单个 owner 进程占用数', lim.processes_per_owner == null ? 4 : lim.processes_per_owner, 0, 64,
    { help: settingsCopy.ioOwner });
  const loopback = numberInput('回环请求并发上限', lim.loopback == null ? 16 : lim.loopback, 0, 256,
    { help: settingsCopy.ioLoopback });
  // 外部工具：登记值可写、留空 = 按项目内补齐的那份自动发现（与自检同一份解析，界面不另算）。
  const toolPath = (label, value) => {
    const input = textInput('留空 = 自动发现项目内补齐的那份');
    input.value = value || '';
    return { input, wrap: field(label, input, settingsCopy.externalTools) };
  };
  const qemuPath = toolPath('QEMU 可执行文件', state.settings.qemu_path);
  const virtiofsdPath = toolPath('共享档 helper：virtiofsd', state.settings.virtiofsd_path);
  const smbdPath = toolPath('共享档 helper：smbd', state.settings.smbd_path);
  const sb = state.settings.sandbox || {};
  const machine = sb.machine || {};
  // 思考等级目录：标签即档位，顺序即界面顺序。模型登记只能引用这里的标签。
  const thinkLevels = thinkingTagsEditor(app.thinkingLevels());
  // 沙箱策略按会话选；这里只剩「这台机器允许写目录 ACL」这一项机器授权。
  const writeAcl = checkRow('允许 Windows 写本机目录 ACL', !!(machine.windows && machine.windows.write_acl), settingsCopy.aclScope);
  const st = state.settings.storage || {};
  const stPeriodic = checkRow('启用全局周期回收', st.periodic_gc !== false, settingsCopy.storagePeriodic);
  const stInterval = numberInput('全局自动回收间隔', st.gc_interval_minutes == null ? 15 : st.gc_interval_minutes, 15, 10080,
    { unit: '分钟', help: settingsCopy.storageGcInterval });
  const stCap = numberInput('可回收缓存总预算', st.cache_cap_gib == null ? 20 : st.cache_cap_gib, 0, 4096,
    { unit: 'GiB', help: settingsCopy.storageBudget });
  const stKeep = numberInput('缓存保留天数', st.cache_keep_days == null ? 30 : st.cache_keep_days, 0, 3650,
    { unit: '天', help: settingsCopy.storageKeepDays });
  const stVolume = numberInput('构建缓存卷大小', st.build_volume_gib == null ? 16 : st.build_volume_gib, 1, 1024,
    { unit: 'GiB', help: settingsCopy.storageVolume });
  const stFree = numberInput('宿主最低剩余空间', st.min_free_gib == null ? 2 : st.min_free_gib, 0, 1024,
    { unit: 'GiB', help: settingsCopy.storageMinFree });
  const stLog = numberInput('日志保留天数', st.log_keep_days == null ? 14 : st.log_keep_days, 0, 3650,
    { unit: '天', help: settingsCopy.storageLogDays });
  const form = { stream, cot, to, pct, keep, compactModel, promptHistory, guests, outbound, outboundBg, processes, perOwner, loopback, qemuPath, virtiofsdPath, smbdPath, thinkLevels, writeAcl, stPeriodic, stInterval, stCap, stKeep, stVolume, stFree, stLog, baselineVersion: state.registryVersion, dirty: false };
  form.syncFromState = () => {
    const s = state.settings || {};
    stream.box.checked = s.streaming !== false;
    cot.box.checked = s.show_reasoning !== false;
    to.input.value = s.llm_timeout_secs == null ? 300 : s.llm_timeout_secs;
    pct.input.value = s.compact_at_percent == null ? 70 : s.compact_at_percent;
    keep.input.value = s.compact_keep_percent == null ? 15 : s.compact_keep_percent;
    const modelOpts = [{ value: '', label: '默认（会话同模型）' }].concat(
      (state.models || []).map((m) => ({ value: m.id, label: m.name + '（' + m.id + (m.context ? ' · ' + m.context + ' tokens' : '') + '）' })),
    );
    if (s.compact_model && !modelOpts.some((o) => o.value === s.compact_model)) {
      modelOpts.push({ value: s.compact_model, label: s.compact_model + '（登记处已无此模型）' });
    }
    syncSelect(compactModel, modelOpts, s.compact_model || '');
    promptHistory.input.value = s.prompt_history == null ? 5 : s.prompt_history;
    guests.input.value = s.max_guests;
    const lim = s.limits || {};
    outbound.input.value = lim.outbound == null ? 8 : lim.outbound;
    outboundBg.input.value = lim.outbound_background == null ? 2 : lim.outbound_background;
    processes.input.value = lim.processes == null ? 8 : lim.processes;
    perOwner.input.value = lim.processes_per_owner == null ? 4 : lim.processes_per_owner;
    loopback.input.value = lim.loopback == null ? 16 : lim.loopback;
    qemuPath.input.value = s.qemu_path || '';
    virtiofsdPath.input.value = s.virtiofsd_path || '';
    smbdPath.input.value = s.smbd_path || '';
    thinkLevels.set(app.thinkingLevels());
    const machine = (s.sandbox && s.sandbox.machine) || {};
    writeAcl.box.checked = !!(machine.windows && machine.windows.write_acl);
    const st = s.storage || {};
    stPeriodic.box.checked = st.periodic_gc !== false;
    stInterval.input.value = st.gc_interval_minutes == null ? 15 : st.gc_interval_minutes;
    stCap.input.value = st.cache_cap_gib == null ? 20 : st.cache_cap_gib;
    stKeep.input.value = st.cache_keep_days == null ? 30 : st.cache_keep_days;
    stVolume.input.value = st.build_volume_gib == null ? 16 : st.build_volume_gib;
    stFree.input.value = st.min_free_gib == null ? 2 : st.min_free_gib;
    stLog.input.value = st.log_keep_days == null ? 14 : st.log_keep_days;
    form.dirty = false;
  };
  const markDirty = () => { form.dirty = true; };
  for (const value of Object.values(form)) {
    if (!value || typeof value !== 'object') continue;
    for (const el of [value, value.box, value.input, value.node]) {
      if (el && typeof el.addEventListener === 'function') {
        el.addEventListener('input', markDirty);
        el.addEventListener('change', markDirty);
      }
    }
  }
  return form;
}

function parseSettingLines(text) {
  return String(text || '').split(/[\n,]/).map((s) => s.trim()).filter((s) => s.length > 0);
}

/// 1–4 页共用一份提交体（set_settings 是部分更新，未提交字段保留现值）。
function collectSettings(f) {
  return {
    streaming: f.stream.box.checked,
    show_reasoning: f.cot.box.checked,
    thinking: { levels: f.thinkLevels.list() },
    llm_timeout_secs: Number(f.to.input.value) || 300,
    compact_at_percent: Number(f.pct.input.value) || 0,
    compact_keep_percent: Number(f.keep.input.value) || 0,
    compact_model: f.compactModel.value || '',
    prompt_history: Number(f.promptHistory.input.value) || 0,
    max_guests: Number(f.guests.input.value) || 0,
    limits: {
      outbound: Number(f.outbound.input.value) || 0,
      outbound_background: Number(f.outboundBg.input.value) || 0,
      processes: Number(f.processes.input.value) || 0,
      processes_per_owner: Number(f.perOwner.input.value) || 0,
      loopback: Number(f.loopback.input.value) || 0,
    },
    // 登记值：提交即写盘；清空（空串）就是回到按项目内补齐自动发现。
    qemu_path: String(f.qemuPath.input.value || '').trim(),
    virtiofsd_path: String(f.virtiofsdPath.input.value || '').trim(),
    smbd_path: String(f.smbdPath.input.value || '').trim(),
    storage: {
      periodic_gc: f.stPeriodic.box.checked,
      gc_interval_minutes: Number(f.stInterval.input.value) || 15,
      cache_cap_gib: Number(f.stCap.input.value) || 0,
      cache_keep_days: Number(f.stKeep.input.value) || 0,
      build_volume_gib: Number(f.stVolume.input.value) || 16,
      min_free_gib: Number(f.stFree.input.value) || 0,
      log_keep_days: Number(f.stLog.input.value) || 0,
    },
    sandbox: {
      machine: { windows: { write_acl: f.writeAcl.box.checked } },
    },
  };
}

async function saveSettings(c, f, saveBtn) {
  const bad = f.thinkLevels.validate();
  if (bad) { c.setMsg(bad, true); return; }
  const reset = busyButton(saveBtn, '保存中…');
  try {
    await c.mutate('set_settings', { ...collectSettings(f), expected_version: f.baselineVersion });
    f.syncFromState();
    f.baselineVersion = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
    c.setMsg('已保存');
    ui.toast('ok', '设置已保存');
  } catch (e) {
    c.setMsg(e.message, true);
  } finally {
    reset();
  }
}

/* ---------- 设置中心：左侧分页、右侧单页、底栏统一保存 ----------
 * 1–4 页共享同一份 AppSettings（set_settings 是部分更新，未提交字段保留现值）：控件一次建全，切页只切显示。
 * 5–9 页是即时的登记 / 启停操作，不显示保存栏。 */
const SETTINGS_PAGES = [
  { id: 'generate', group: '设置', label: '生成与上下文', icon: 'cpu' },
  { id: 'sandbox', group: '设置', label: '沙箱围栏', icon: 'shield' },
  { id: 'resources', group: '设置', label: '资源与进程', icon: 'dot' },
  { id: 'storage', group: '设置', label: '存储空间', icon: 'folder' },
  { id: 'providers', group: '登记', label: '供应商', icon: 'box' },
  { id: 'models', group: '登记', label: '模型与核心默认', icon: 'dot' },
  { id: 'agents', group: '登记', label: 'agent 管理', icon: 'users' },
  { id: 'mcp', group: '登记', label: 'MCP 连接', icon: 'dot' },
  { id: 'modules', group: '登记', label: '模块与服务', icon: 'folder' },
  { id: 'runtimes', group: '登记', label: '运行包', icon: 'box' },
  { id: 'updates', group: '设置', label: '安装与更新', icon: 'dot' },
];

/* ---------- 设置 · 安装与更新：虚拟根与 guest-tools 独立层的状态与用户确认安装 ---------- */
function buildInstallUpdatesPage(c) {
  let updateBaseline = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
  const wrap = doc.createElement('div');
  const intro = doc.createElement('div');
  intro.textContent = '虚拟根与 guest-tools 工具层各自独立安装和更新；更新只影响之后启动的 guest，旧版本保留。';
  wrap.appendChild(intro);
  const vmUpdateCheck = checkRow('启动时检查更新', state.settings.check_updates !== false);
  wrap.appendChild(vmUpdateCheck.wrap);
  const vmUpdateMsg = doc.createElement('div');
  wrap.appendChild(vmUpdateMsg);
  vmUpdateCheck.box.onchange = async () => {
    const want = !!vmUpdateCheck.box.checked;
    vmUpdateCheck.box.disabled = true;
    vmUpdateMsg.textContent = '保存中…';
    try {
      await c.mutate('set_settings', { check_updates: want, expected_version: updateBaseline });
      updateBaseline = c.captureRegistryVersion ? c.captureRegistryVersion() : state.registryVersion;
      state.settings.check_updates = want;
      vmUpdateMsg.textContent = want ? '启动产品时会检查更新。' : '已关闭：启动产品时不再检查更新。';
    } catch (e) {
      vmUpdateCheck.box.checked = !want;
      vmUpdateMsg.textContent = '保存失败：' + e.message;
    } finally { vmUpdateCheck.box.disabled = false; }
  };

  wrap.appendChild(sectionTitle('虚拟根'));
  const baseList = doc.createElement('div');
  wrap.appendChild(baseList);
  const baseMsg = doc.createElement('div');
  wrap.appendChild(baseMsg);
  let guests = [];
  let deps = [];
  let jobRunning = false;

  function baseDepOf(g) {
    return deps.find((d) => d.guest === g.guest && d.install === g.install) || null;
  }

  function renderBases() {
    baseList.innerHTML = '';
    if (!guests.length) {
      baseList.appendChild(ui.hint('还没有读到虚拟根清单（provision 里没有已登记的虚拟根）。'));
      return;
    }
    for (const g of guests) {
      const dep = baseDepOf(g);
      const row = doc.createElement('div'); row.className = 'cfg-line';
      const head = doc.createElement('div');
      const state = !dep ? '清单里没有基础条目' : dep.stale ? '需要更新' : dep.present ? '已安装' : '未安装';
      head.textContent = (g.label || g.guest) + '（' + g.guest + '） · ' + state;
      row.appendChild(head);
      if (!g.ready) {
        const missing = doc.createElement('div'); missing.className = 'cfg-dir';
        missing.textContent = '还缺：' + ((g.missing || []).join('、') || '未知依赖');
        row.appendChild(missing);
      }
      const need = !dep || !dep.present || dep.stale;
      const action = btn(need ? (dep && dep.stale ? '更新虚拟根' : '安装虚拟根') : '重新安装虚拟根', need ? 'btn btn-primary' : 'btn');
      action.disabled = !dep || jobRunning;
      action.onclick = () => installBase(g, dep);
      row.appendChild(action);
      baseList.appendChild(row);
    }
  }

  async function loadBases() {
    baseMsg.textContent = '检查虚拟根…';
    try {
      const [tiers, st] = await Promise.all([
        api('GET', '/api/tiers?worktree=1'),
        api('GET', '/api/setup/status?since=0'),
      ]);
      guests = (tiers && tiers.tiers && tiers.tiers.guests) || [];
      deps = (st && st.deps) || [];
      jobRunning = !!(st && st.job && st.job.running);
      renderBases();
      baseMsg.textContent = jobRunning ? '已有安装作业在跑，等它完成后再安装。' : '';
    } catch (e) { baseMsg.textContent = '读不到虚拟根状态：' + e.message; }
  }

  async function installBase(g, dep) {
    if (!dep) return;
    if (!globalThis.confirm('安装虚拟根「' + g.guest + '」？会下载并解包进项目内。')) return;
    baseMsg.textContent = '正在开始安装虚拟根…';
    try {
      await api('POST', '/api/setup/ensure', { policy: 'vm', deps: [dep.id], confirm: true });
      baseMsg.textContent = '安装已开始，进度在补齐窗口里。';
      // 复用已有补齐作业的进度窗口：起好作业后再开，它会直接接着显示当前作业。
      app.openSetupModal({ policy: 'vm', name: g.label || g.guest }, loadBases);
    } catch (e) { baseMsg.textContent = '安装虚拟根失败：' + e.message; }
  }

  wrap.appendChild(sectionTitle('guest-tools 工具层'));
  const status = doc.createElement('div');
  wrap.appendChild(status);
  const toolsMsg = doc.createElement('div');
  wrap.appendChild(toolsMsg);
  const row = doc.createElement('div'); row.className = 'wf-inline';
  const check = btn('检查更新', 'btn');
  const install = btn('立即更新', 'btn btn-primary');
  install.disabled = true;
  row.appendChild(check); row.appendChild(install);
  wrap.appendChild(row);
  let candidate = null;
  function render(data) {
    candidate = data && data.available ? data.candidate : null;
    const cur = data && data.installed ? data.installed.version : '未安装';
    if (!candidate) { status.textContent = '已安装 ' + cur + '；没有适用于本机的更新。'; install.disabled = true; }
    else { status.textContent = '已安装 ' + cur + '；可用 ' + candidate.version + '（' + Math.round(candidate.size / 1048576) + ' MiB）。'; install.disabled = false; }
    const more = [];
    if (data && data.guest && data.guest.available && data.guest.candidate) more.push('虚拟根 ' + data.guest.candidate.version);
    if (more.length) status.textContent += ' 远端有更新：' + more.join('、') + '。';
    renderMini(data);
  }
  async function loadTools() {
    toolsMsg.textContent = '检查中…';
    try { const data = await api('GET', '/api/guest-tools'); render(data); toolsMsg.textContent = ''; }
    catch (e) { toolsMsg.textContent = e.message; }
  }
  async function loadAll() { await Promise.all([loadBases(), loadTools()]); }
  check.onclick = loadAll;
  install.onclick = async () => {
    if (!candidate) return;
    if (!globalThis.confirm('更新 guest-tools 到 ' + candidate.version + '？只影响之后启动的 guest。')) return;
    install.disabled = true; toolsMsg.textContent = '下载、校验并安装中…';
    try { await api('POST', '/api/guest-tools/install', { confirm: true }); toolsMsg.textContent = '更新完成；新 guest 生效。'; await loadAll(); }
    catch (e) { toolsMsg.textContent = e.message; install.disabled = false; }
  };
  wrap.appendChild(sectionTitle('solomni-mini（VM guest 的 Linux CLI）'));
  const miniStatus = doc.createElement('div');
  wrap.appendChild(miniStatus);
  const miniMsg = doc.createElement('div');
  wrap.appendChild(miniMsg);
  const miniBtn = btn('安装 solomni-mini', 'btn btn-primary');
  miniBtn.disabled = true;
  wrap.appendChild(miniBtn);
  let miniCandidate = null;
  function renderMini(data) {
    const m = data && data.solomni_mini;
    miniCandidate = m && m.available ? m.candidate : null;
    if (!m || !m.candidate) { miniStatus.textContent = '频道暂无适用于 linux-x86_64 的 solomni-mini。'; miniBtn.disabled = true; return; }
    if (!miniCandidate) { miniStatus.textContent = '已安装的 solomni-mini 与频道 hash 一致（' + m.candidate.version + '）。'; miniBtn.disabled = true; return; }
    miniStatus.textContent = '远端有 solomni-mini 更新 ' + m.candidate.version + '；安装后下一次启动 VM 生效。';
    miniBtn.textContent = '安装 solomni-mini ' + m.candidate.version;
    miniBtn.disabled = false;
  }
  miniBtn.onclick = async () => {
    if (!miniCandidate) return;
    if (!globalThis.confirm('安装 solomni-mini ' + miniCandidate.version + '？下载校验后替换本机 guest CLI。')) return;
    miniBtn.disabled = true; miniMsg.textContent = '下载、校验并解包中…';
    try { await api('POST', '/api/solomni-mini/install', { confirm: true }); miniMsg.textContent = '已安装；新启动的 VM 生效。'; await loadTools(); }
    catch (e) { miniMsg.textContent = e.message; }
  };
  c.body.appendChild(wrap);
  loadAll();
}

/* ---------- 通用：多选一弹层（顶替原生 confirm 的三选） ---------- */
function choiceModal(title, question, actions) {
  // 叠在现有弹层之上：从向导里弹出来时，选完能回到向导（不丢已填内容）。
  ui.openModalLayer(title, (c) => {
    c.body.appendChild(question && typeof question === 'object'
      ? ui.detail(question)
      : (() => { const q = doc.createElement('div'); q.className = 'wf-label'; q.textContent = question; return q; })());
    const row = doc.createElement('div'); row.className = 'wf-inline';
    for (const a of actions) {
      const b = btn(a[0], a[1] || 'btn');
      b.onclick = () => { c.close(); a[2](); };
      row.appendChild(b);
    }
    c.body.appendChild(row);
  });
}
