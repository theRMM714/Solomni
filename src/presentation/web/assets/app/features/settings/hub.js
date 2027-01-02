/* 目的：设置中心的分页框架（左侧分页、右侧单页、底栏统一保存）与各入口。
 * 管：分页切换、共享设置表单的挂载、底栏保存；agent 管理页的列表骨架。
 * 不管：各页内容（pages.js / runtime.js / storage.js）、弹层栈（ui/modal.js）。
 * 联动：侧栏与向导调用 openSettingsHub；本文件按页调用各页构建函数。
 */
import { settingsCopy } from './copy.js';

let g, doc, state, ui, app, api;
const mcpCopy = settingsCopy.mcp;
function fillCopy(tpl, vars) {
  return String(tpl).replace(/\{(\w+)\}/g, (m, k) => Object.prototype.hasOwnProperty.call(vars, k) ? String(vars[k]) : m);
}
let btn, emptyHint;
/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ g, doc, state, ui, app, api } = deps);
  ({ btn, emptyHint } = ui);
  Object.assign(root, { openSettingsHub, agentsPage, mcpPage, openMcpDetail, mcpPending, mcpApprovalText });
}
function openSettingsHub(page, layered = false) {
  const open = layered ? ui.openModalLayer : ui.openModal;
  open('设置', (c) => {
    const hub = doc.createElement('div');
    hub.className = 'settings-hub';
    const nav = doc.createElement('nav');
    nav.className = 'settings-nav';
    nav.setAttribute('aria-label', '设置分页');
    const panes = doc.createElement('div');
    panes.className = 'settings-panes';
    const foot = doc.createElement('div');
    foot.className = 'settings-foot';
    const form = app.settingsForm();
    c.onRegistryChange(() => {
      const current = state.registryVersion;
      if (!form.dirty) {
        // 基线跟当前显示控件绑定：无改动时先完整重填，再推进到同一新快照版本。
        form.syncFromState();
        form.baselineVersion = current;
        if (c.syncRegistryBaseline) c.syncRegistryBaseline();
      } else if (form.baselineVersion !== current) c.setMsg('登记处已在外部修改：设置表单有未保存输入，未自动覆盖；请点“重新读取最新数据”后再保存', true);
    });
    if (typeof c.registerConflictReload === 'function') c.registerConflictReload(() => {
      form.syncFromState();
      form.baselineVersion = state.registryVersion;
      if (c.syncRegistryBaseline) c.syncRegistryBaseline();
    }, ['set_settings']);
    const save = btn('保存', 'btn btn-primary');
    save.onclick = () => app.saveSettings(c, form, save);
    const hint = doc.createElement('span');
    hint.className = 'settings-foot-hint';
    hint.textContent = '设置页共用同一份保存（全量写入）';
    foot.appendChild(hint);
    foot.appendChild(save);
    const registryErrorHost = doc.createElement('div');
    registryErrorHost.className = 'settings-error-host';
    const renderRegistryError = () => {
      registryErrorHost.innerHTML = '';
      if (state.registryError) {
        registryErrorHost.appendChild(ui.callout({
          tone: 'error',
          title: '登记处配置错误',
          text: state.registryError + '（已保留最后一次可用数据；写动作已停用，请修复配置后重新读取）',
          actions: [{ label: '重新读取', cls: 'btn btn-primary', onClick: () => { if (app.refreshDomainState) app.refreshDomainState().catch(() => {}); } }],
        }));
      }
      save.disabled = !!state.registryError;
    };
    c.onRegistryChange(renderRegistryError);
    renderRegistryError();
    const main = doc.createElement('div');
    main.className = 'settings-main';
    main.appendChild(registryErrorHost);
    main.appendChild(panes);
    main.appendChild(foot);
    hub.appendChild(nav);
    hub.appendChild(main);

    const built = new Map();
    // 分页也拿得到弹窗级的登记处订阅与写动作入口（否则分页刷新只能各写一套）。
    const ctxOf = (pane) => ({
      body: pane,
      setMsg: c.setMsg,
      onRegistryChange: c.onRegistryChange,
      onModulesChange: c.onModulesChange,
      mutate: c.mutate,
      captureRegistryVersion: c.captureRegistryVersion,
      captureModulesVersion: c.captureModulesVersion,
      syncRegistryBaseline: c.syncRegistryBaseline,
      syncModulesBaseline: c.syncModulesBaseline,
      lastFailed: null,
      resolveConflict: c.resolveConflict,
      registerConflictReload: c.registerConflictReload,
    });
    const builders = {
      generate: (pane, ctx) => app.buildGeneratePage(ctx, form),
      sandbox: (pane, ctx) => app.buildSandboxPage(ctx, form),
      resources: (pane, ctx) => app.buildResourcesPage(ctx, form),
      storage: (pane, ctx) => app.buildStoragePage(ctx, form),
      runtimes: (pane, ctx) => app.buildRuntimesPage(ctx),
      providers: (pane, ctx) => app.providersPage(ctx),
      models: (pane, ctx) => {
        // 核心默认块放在模型页顶部：登记 / 删除 / 设核心后由 modelsPage 自己的订阅统一刷新。
        const core = doc.createElement('div');
        core.className = 'settings-core';
        pane.appendChild(core);
        app.modelsPage(ctx, core);
      },
      agents: (pane, ctx) => agentsPage(ctx),
      mcp: (pane, ctx) => mcpPage(ctx),
      modules: (pane, ctx) => app.modulesPage(ctx),
      updates: (pane, ctx) => app.buildInstallUpdatesPage(ctx),
    };
    const settingsIds = new Set(['generate', 'sandbox', 'resources', 'storage']);

    let group = '';
    for (const p of app.SETTINGS_PAGES) {
      if (p.group !== group) {
        group = p.group;
        const g = doc.createElement('div');
        g.className = 'settings-nav-group';
        g.textContent = group;
        nav.appendChild(g);
      }
      const b = doc.createElement('button');
      b.type = 'button';
      b.className = 'settings-nav-item';
      b.dataset.id = p.id;
      b.appendChild(ui.icon(p.icon));
      const label = doc.createElement('span');
      label.textContent = p.label;
      b.appendChild(label);
      b.onclick = () => show(p.id);
      nav.appendChild(b);
    }

    function show(id) {
      if (!builders[id]) id = 'generate';
      for (const b of nav.children) {
        if (!b.dataset || !b.dataset.id) continue;
        b.className = 'settings-nav-item' + (b.dataset.id === id ? ' active' : '');
      }
      let pane = built.get(id);
      if (!pane) {
        pane = doc.createElement('section');
        pane.className = 'settings-page';
        pane.dataset.id = id;
        panes.appendChild(pane);
        builders[id](pane, ctxOf(pane));
        built.set(id, pane);
      }
      for (const ch of panes.children) {
        ch.className = 'settings-page' + (ch.dataset.id === id ? '' : ' hidden');
      }
      foot.className = settingsIds.has(id) ? 'settings-foot' : 'settings-foot hidden';
      c.setMsg('');
    }

    c.body.appendChild(hub);
    show(page || 'generate');
  }, true);
}

/* ---------- 设置⑤：agent 管理（列表 / 新建 / 编辑 / 删除） ---------- */
function agentsPage(c) {
    const listWrap = doc.createElement('div'); listWrap.className = 'reg-list';
    const toolbar = doc.createElement('div'); toolbar.className = 'wf-inline';
    const add = btn('+ 新建 agent', 'btn btn-primary');
    const savedMsg = (name, pending) => '已保存 agent：' + name + (pending && pending.length ? '（注意：' + pending.length + ' 个 MCP 连接工具定义待确认，模型看不到其工具；请到 设置 → MCP 连接 确认后新建 / 重建会话）' : '');
    add.onclick = () => app.openAgentEditor({ onSaved: (name, pending) => c.setMsg(savedMsg(name, pending)) });
    toolbar.appendChild(add);
    function renderList() {
      const listVersion = state.registryVersion;
      listWrap.innerHTML = '';
      if (!state.agents.length) { listWrap.appendChild(emptyHint('（还没有 agent：点「+ 新建 agent」）')); return; }
      for (const a of state.agents) {
        listWrap.appendChild(app.agentCard(a, {
          onEdit: () => app.openAgentEditor({
            agent: a,
            onSaved: (name, pending) => c.setMsg(savedMsg(name, pending)),
          }),
          onRemove: async () => {
            try {
              await c.mutate('remove_agent', { name: a.name, expected_version: listVersion });
              c.setMsg('已删除 ' + a.name);
            } catch (e) { c.setMsg(e.message, true); }
          },
        }));
      }
    }
    c.onRegistryChange(renderList);
    renderList();
    c.body.appendChild(toolbar);
    c.body.appendChild(listWrap);
}

/* ---------- 设置 · MCP 连接（核心级）：列表 / 增删改 / 启停 / 查看与确认操作定义 ---------- */
function mcpApprovalCode(c) { return (c && c.approval_code) || ''; }
function mcpPending(c) {
  if (!c) return false;
  const code = mcpApprovalCode(c);
  return code === 'unconfirmed' || code === 'pending' || c.pending === true;
}
function mcpApprovalText(c) {
  const code = mcpApprovalCode(c);
  if (code === 'confirmed') return '已确认';
  if (code === 'kept_old') return '已保留旧清单';
  if (code === 'pending') return '待确认：工具定义有变更';
  return '未确认：工具定义待确认';
}
function mcpApprovalBadge(c) {
  const code = mcpApprovalCode(c) || 'unconfirmed';
  const span = doc.createElement('span');
  span.className = 'mcp-approval-badge ' + code;
  span.textContent = mcpApprovalText(c);
  return span;
}
async function fetchMcpDetail(id) {
  const r = await api('GET', '/api/mcp-connections/' + encodeURIComponent(id));
  return r && r.connection ? r.connection : null;
}
function mcpConfirmSuccessMessage(id) {
  return fillCopy(mcpCopy.confirmSuccess, { id });
}
function mcpKeepOldMessage(id) {
  return fillCopy(mcpCopy.keepOldSuccess, { id });
}
function mcpPage(c) {
  const bannerWrap = doc.createElement('div'); bannerWrap.className = 'mcp-banner';
  const listWrap = doc.createElement('div'); listWrap.className = 'reg-list';
  const toolbar = doc.createElement('div'); toolbar.className = 'wf-inline';
  const add = btn('+ 新建 MCP 连接', 'btn btn-primary');
  add.onclick = () => openMcpEditor(null, c);
  toolbar.appendChild(add);
  function renderBanner(list) {
    bannerWrap.innerHTML = '';
    const pending = list.filter(mcpPending);
    if (!pending.length) return;
    bannerWrap.appendChild(ui.callout({
      tone: 'warn',
      title: fillCopy(mcpCopy.pendingTitle, { n: pending.length }),
      text: mcpCopy.bannerText,
      actions: pending.slice(0, 3).map((p) => ({
        label: '确认 ' + p.id,
        cls: 'btn btn-primary',
        onClick: () => openMcpDetail(p.id, c),
      })),
    }));
  }
  function renderList() {
    if (c.syncResidentsBaseline) c.syncResidentsBaseline();
    listWrap.innerHTML = '';
    renderVaultNotice();
    const list = state.mcp_connections || [];
    renderBanner(list);
    if (!list.length) { listWrap.appendChild(emptyHint('（还没有 MCP 连接：点「+ 新建 MCP 连接」添加）')); return; }
    for (const item of list) {
      const pending = mcpPending(item);
      const row = doc.createElement('div'); row.className = 'reg-item' + (pending ? ' mcp-unconfirmed' : '');
      const main = doc.createElement('div'); main.className = 'reg-main';
      const head = doc.createElement('div'); head.className = 'reg-id mcp-row-head';
      const title = doc.createElement('span');
      title.textContent = item.id + ' · ' + item.transport + ' · ' + (item.state || '未启动');
      head.appendChild(title);
      head.appendChild(mcpApprovalBadge(item));
      main.appendChild(head);
      const note = doc.createElement('div'); note.className = 'reg-note';
      note.textContent = (item.target || '') +
        ' · 密钥' + (item.key_configured ? '已配置' : '未配置') +
        (item.operations && item.operations.length ? ' · 工具：' + item.operations.join('、') : '') +
        (item.enabled ? '' : ' · 已禁用') +
        (item.definition_changed ? ' · 定义已变更（待显式重启）' : '');
      main.appendChild(note);
      if (pending) {
        const warn = doc.createElement('div'); warn.className = 'mcp-warn-line';
        warn.textContent = mcpApprovalCode(item) === 'pending' ? mcpCopy.listWarnPending : mcpCopy.listWarnUnconfirmed;
        main.appendChild(warn);
      }
      if (item.definition_changed) { const warn = doc.createElement('div'); warn.className = 'mcp-warn-line'; warn.textContent = '连接定义已在外部变化：当前运行实例仍用启动时定义；需显式重启连接以应用新定义。'; main.appendChild(warn); }
      if (item.reason) { const why = doc.createElement('div'); why.className = 'wf-why'; why.textContent = item.reason; main.appendChild(why); }
      if (item.refresh_problem) { const why = doc.createElement('div'); why.className = 'wf-why'; why.textContent = '刷新验证失败（调用已冻结）：' + item.refresh_problem; main.appendChild(why); }
      const acts = doc.createElement('div'); acts.className = 'wf-inline';
      if (pending) {
        const confirm = btn('确认工具定义', 'btn btn-primary mcp-confirm-btn');
        confirm.onclick = () => openMcpDetail(item.id, c);
        acts.appendChild(confirm);
      }
      const running = item.state === '运行中';
      const toggle = btn(item.enabled ? '禁用' : '启用', 'link-btn');
      toggle.onclick = async () => {
        try {
          await c.mutate('control_mcp_connection', { id: item.id, action: item.enabled ? 'disable' : 'enable' });
          if (c.syncResidentsBaseline) c.syncResidentsBaseline();
        } catch (e) { c.setMsg(e.message, true); }
      };
      acts.appendChild(toggle);
      const runBtn = btn(running ? '停止' : '启动', 'link-btn');
      runBtn.disabled = !item.enabled && !running;
      runBtn.onclick = async () => {
        try {
          await c.mutate('control_mcp_connection', { id: item.id, action: running ? 'stop' : 'start' });
          if (c.syncResidentsBaseline) c.syncResidentsBaseline();
        } catch (e) { c.setMsg(e.message, true); }
      };
      acts.appendChild(runBtn);
      const view = btn(pending ? '查看定义' : (item.approval_code === 'kept_old' ? '查看定义 / 旧清单' : '查看定义'), 'link-btn');
      view.onclick = () => openMcpDetail(item.id, c);
      acts.appendChild(view);
      const edit = btn('编辑', 'link-btn');
      edit.onclick = () => openMcpEditor(item, c);
      acts.appendChild(edit);
      const del = btn('删除', 'link-btn danger');
      del.onclick = async () => {
        const ok = await ui.confirmBox('删除 MCP 连接 ' + item.id, '删除会停掉实例、清掉操作信任记录与加密 vault 里的密钥；仍被 agent 引用时会被拒绝。继续？', '删除');
        if (!ok) return;
        try {
          await c.mutate('remove_mcp_connection', { id: item.id });
          if (c.syncResidentsBaseline) c.syncResidentsBaseline();
          c.setMsg('已删除 ' + item.id);
        } catch (e) { c.setMsg(e.message, true); }
      };
      acts.appendChild(del);
      row.appendChild(main); row.appendChild(acts);
      listWrap.appendChild(row);
    }
  }
  function renderVaultNotice() {
    const old = bannerWrap.querySelector('.mcp-vault-notice');
    if (old && old.remove) old.remove();
    if ((!state.vault || state.vault === 'unlocked') && !state.vaultError) return;
    const box = doc.createElement('div'); box.className = 'mcp-vault-notice';
    const text = state.vaultError || '密钥库已锁定：涉密写入已停用，请显式解锁或重新读取后再继续。';
    box.appendChild(ui.callout({ tone: 'warn', title: state.vault === 'stale' ? '密钥库已失效' : '密钥库不可用', text }));
    const reload = btn('重新读取密钥库', 'btn');
    reload.onclick = async () => { try { await c.mutate('reload_secrets', {}); if (c.syncResidentsBaseline) c.syncResidentsBaseline(); c.setMsg('已重新读取密钥库'); renderList(); } catch (e) { c.setMsg(e.message, true); } };
    box.appendChild(reload);
    bannerWrap.appendChild(box);
  }
  c.onRegistryChange(renderList);
  if (c.onModulesChange) c.onModulesChange(renderList);
  if (typeof c.registerConflictReload === 'function') {
    c.registerConflictReload(() => { if (c.syncResidentsBaseline) c.syncResidentsBaseline(); renderList(); renderVaultNotice(); }, ['upsert_mcp_connection', 'remove_mcp_connection', 'control_mcp_connection']);
  }
  renderVaultNotice();
  renderList();
  c.body.appendChild(bannerWrap);
  c.body.appendChild(toolbar);
  c.body.appendChild(listWrap);
}

async function afterMcpSaved(id, enabled, editing, c) {
  const base = '已保存 MCP 连接：' + id;
  if (!enabled) {
    let detail = null;
    try { detail = await fetchMcpDetail(id); } catch (e) { detail = null; }
    if (detail && !mcpPending(detail)) {
      const tail = detail.approval_code === 'kept_old' ? '（保留旧清单）' : '';
      if (c.setMsg) c.setMsg(fillCopy(mcpCopy.savedDisabledConfirmed, { id, tail }));
    } else if (c.setMsg) {
      c.setMsg(fillCopy(mcpCopy.savedDisabledPending, { id }));
    }
    return;
  }
  if (c.setMsg) c.setMsg(fillCopy(mcpCopy.autoStarting, { id }));
  try {
    await c.mutate('control_mcp_connection', { id, action: 'start' });
    if (c.syncResidentsBaseline) c.syncResidentsBaseline();
  } catch (e) {
    if (c.setMsg) c.setMsg(fillCopy(mcpCopy.autoStartFailed, { id, why: e.message }), true);
    return;
  }
  let detail = null;
  try { detail = await fetchMcpDetail(id); }
  catch (e) {
    if (c.setMsg) c.setMsg(fillCopy(mcpCopy.autoDetailFailed, { id, why: e.message }), true);
    return;
  }
  if (!detail) {
    if (c.setMsg) c.setMsg(fillCopy(mcpCopy.autoNoDetail, { id }), true);
    return;
  }
  if (editing && !mcpPending(detail)) {
    if (c.setMsg) c.setMsg(fillCopy(mcpCopy.savedRestartedConfirmed, { id }));
    return;
  }
  if (c.setMsg) c.setMsg(fillCopy(mcpCopy.savedStartedConfirm, { id }));
  openMcpDetail(id, c, { detail: detail });
}

function openMcpEditor(existing, c) {
  const editing = !!existing;
  ui.openModalLayer(editing ? '编辑 MCP 连接' : '新建 MCP 连接', (m) => {
    const idIn = ui.textInput('连接 id（ASCII 字母数字、_、-；不得与模块 id 冲突）');
    idIn.value = existing ? existing.id : '';
    idIn.disabled = editing;
    const transportSel = ui.selectInput([
      { value: 'http', label: 'Streamable HTTP（http）' },
      { value: 'stdio', label: 'stdio（本地命令，宿主权限）' },
    ], existing ? existing.transport : 'http');
    const urlIn = ui.textInput('HTTP 端点 URL（transport=http）');
    urlIn.value = existing && existing.transport === 'http' ? (existing.target || '') : '';
    const commandIn = ui.textInput('stdio 启动命令（transport=stdio）');
    commandIn.value = existing && existing.transport === 'stdio' ? (existing.target || '') : '';
    const authSel = ui.selectInput([
      { value: 'none', label: 'none（无鉴权）' },
      { value: 'bearer', label: 'bearer（Authorization: Bearer）' },
      { value: 'header', label: 'header（自定义鉴权头）' },
    ], existing ? (existing.auth || 'none') : 'none');
    const headerIn = ui.textInput('自定义鉴权头名（auth=header）');
    headerIn.value = existing ? (existing.header || '') : '';
    const keyIn = ui.textInput(editing ? 'API key（留空 = 保留原密钥；永不回显）' : 'API key（只进加密 vault；可留空）', 'password');
    const timeoutIn = ui.textInput('单次请求超时秒数（1..600）', 'number');
    timeoutIn.min = '1'; timeoutIn.max = '600';
    timeoutIn.value = String(existing ? existing.timeout_secs : 60);
    const enabled = ui.checkbox('默认启用', existing ? existing.enabled : true);
    m.body.appendChild(ui.field('连接 id', idIn));
    m.body.appendChild(ui.field('传输', transportSel));
    m.body.appendChild(ui.field('HTTP 端点 URL', urlIn));
    m.body.appendChild(ui.field('stdio 命令', commandIn));
    m.body.appendChild(ui.field('鉴权（仅 http）', authSel));
    m.body.appendChild(ui.field('鉴权头名（auth=header）', headerIn));
    m.body.appendChild(ui.field('静态 API key', keyIn));
    m.body.appendChild(ui.field('超时（秒）', timeoutIn));
    m.body.appendChild(enabled.wrap);
    const save = btn(editing ? '保存修改' : '登记连接', 'btn btn-primary btn-block');
    save.onclick = async () => {
      const id = idIn.value.trim();
      if (!id) { m.setMsg('连接 id 不能为空', true); return; }
      const timeoutRaw = timeoutIn.value.trim();
      const timeout = timeoutRaw === '' ? undefined : Number(timeoutRaw);
      if (timeout !== undefined && (!Number.isInteger(timeout) || timeout < 1 || timeout > 600)) {
        m.setMsg('超时必须是 1..600 的整数秒', true); return;
      }
      const enabledNow = !!enabled.box.checked;
      const payload = {
        id,
        transport: transportSel.value,
        url: urlIn.value.trim(),
        command: commandIn.value.trim(),
        auth: authSel.value,
        header: headerIn.value.trim(),
        api_key: keyIn.value,
        enabled: enabledNow,
      };
      if (timeout !== undefined) payload.timeout_secs = timeout;
      if ((payload.api_key || payload.auth !== 'none') && ((state.vault && state.vault !== 'unlocked') || state.vaultError)) { m.setMsg('密钥库已锁定 / 失效：请先显式重新加载或解锁，再保存连接密钥', true); return; }
      try {
        await m.mutate('upsert_mcp_connection', payload);
      } catch (e) { m.setMsg(e.message, true); return; }
      if (c && c.syncResidentsBaseline) c.syncResidentsBaseline();
      m.close();
      await afterMcpSaved(id, enabledNow, editing, c);
    };
    m.body.appendChild(save);
    const cancel = btn('取消', 'btn btn-block'); cancel.onclick = m.close;
    m.body.appendChild(cancel);
  }, true);
}

async function openMcpDetail(id, c, opts) {
  const o = opts || {};
  ui.openModalLayer('MCP 连接：' + id, async (m) => {
    const box = doc.createElement('div'); box.className = 'form-col';
    box.textContent = '读取中…';
    m.body.appendChild(box);
    let detail = o.detail || null;
    if (!detail) {
      try { detail = await fetchMcpDetail(id); }
      catch (e) { box.textContent = '读取失败：' + e.message; return; }
    }
    if (!detail) { box.textContent = '未读到连接详情'; return; }
    box.innerHTML = '';
    const head = doc.createElement('div'); head.className = 'reg-id mcp-row-head';
    const headText = doc.createElement('span');
    headText.textContent = detail.id + ' · ' + detail.transport + ' · ' + detail.target + ' · ' + detail.state;
    head.appendChild(headText);
    head.appendChild(mcpApprovalBadge(detail));
    box.appendChild(head);
    const meta = doc.createElement('div'); meta.className = 'reg-note';
    meta.textContent = '密钥' + (detail.key_configured ? '已配置' : '未配置') + ' · 鉴权 ' + detail.auth + (detail.header ? '（' + detail.header + '）' : '') + ' · 超时 ' + detail.timeout_secs + ' 秒';
    box.appendChild(meta);
    const pending = mcpPending(detail);
    if (pending) {
      box.appendChild(ui.callout({
        tone: 'warn',
        title: detail.approval_code === 'pending' ? mcpCopy.detailPendingTitle : mcpCopy.detailUnconfirmedTitle,
        text: detail.approval_code === 'pending' ? mcpCopy.detailPendingText : mcpCopy.detailUnconfirmedText,
        note: mcpCopy.detailNote,
      }));
    }
    if (detail.reason) { const p = doc.createElement('div'); p.className = 'reg-note'; p.textContent = detail.reason; box.appendChild(p); }
    if (detail.refresh_problem) { const p = doc.createElement('div'); p.className = 'wf-why'; p.textContent = '刷新验证失败（调用已冻结）：' + detail.refresh_problem; box.appendChild(p); }
    const addList = (title, items) => {
      const h = doc.createElement('div'); h.className = 'form-sec-title'; h.textContent = title + '（' + items.length + '）'; box.appendChild(h);
      if (!items.length) { box.appendChild(emptyHint('（无）')); return; }
      for (const it of items) {
        const op = it.operation || it;
        const line = doc.createElement('div'); line.className = 'reg-note';
        line.textContent = '· ' + (op.name || it.name || '') + '：' + (op.description || it.kind || '');
        box.appendChild(line);
      }
    };
    addList('已批准基线', detail.approved || []);
    addList('当前发现', detail.discovered || []);
    const h = doc.createElement('div'); h.className = 'form-sec-title'; h.textContent = '差异（' + (detail.changes || []).length + '）'; box.appendChild(h);
    if (!(detail.changes || []).length) box.appendChild(emptyHint('（无差异）'));
    else for (const ch of detail.changes) {
      const line = doc.createElement('div'); line.className = 'reg-note';
      line.textContent = '· ' + ch.name + ' [' + ch.kind + ']' + (ch.description_changed ? ' 说明变更' : '') + (ch.parameters_changed ? ' 参数变更' : '');
      box.appendChild(line);
    }
    const acts = doc.createElement('div'); acts.className = 'wf-inline mcp-detail-acts';
    const approve = btn('确认当前定义', 'btn btn-primary');
    approve.onclick = async () => {
      try {
        await m.mutate('control_mcp_connection', { id, action: 'approve' });
        if (c && c.syncResidentsBaseline) c.syncResidentsBaseline();
        const msg = mcpConfirmSuccessMessage(id);
        if (c && typeof c.setMsg === 'function') c.setMsg(msg); else m.setMsg(msg);
        if (typeof o.onChanged === 'function') o.onChanged();
        m.close();
      } catch (e) { m.setMsg(e.message, true); }
    };
    acts.appendChild(approve);
    const canKeep = detail.approval_code === 'pending' || detail.approval_code === 'kept_old' || ((detail.approved || []).length > 0 && (detail.changes || []).length > 0);
    if (canKeep) {
      const keep = btn('保留旧清单', 'btn');
      keep.onclick = async () => {
        try {
          await m.mutate('control_mcp_connection', { id, action: 'keep_old' });
          if (c && c.syncResidentsBaseline) c.syncResidentsBaseline();
          const msg = mcpKeepOldMessage(id);
          if (c && typeof c.setMsg === 'function') c.setMsg(msg); else m.setMsg(msg);
          if (typeof o.onChanged === 'function') o.onChanged();
          m.close();
        } catch (e) { m.setMsg(e.message, true); }
      };
      acts.appendChild(keep);
    }
    box.appendChild(acts);
    const close = btn(pending ? '稍后确认' : '关闭', 'btn btn-block');
    close.onclick = () => {
      if (pending && c && typeof c.setMsg === 'function') c.setMsg(fillCopy(mcpCopy.closedStillPending, { id }));
      m.close();
    };
    box.appendChild(close);
  }, true);
}