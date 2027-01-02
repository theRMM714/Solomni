/* 目的：主区弹层，可叠层（向导 → agent 编辑 → 模块选择器）；closeModal 保持「全关再开一层」的旧语义。
 * 管：层的堆叠顺序、Esc / 点遮罩只关最上面一层、关层时统一退订、共享上下文的 setMsg / close / onRegistryChange / mutate。
 * 不管：各弹层里放什么；登记处写操作的具体 URL 与刷新（经 app.commandUrl / app.refreshState 晚绑定）。
 * 联动：由 app/main.js 装配；关闭判据用 ui/overlays.js 的 bindDismiss，按钮用 ui/buttons.js。 */

let doc, api, ui, app, state;
let btn;
const commandUrl = (...a) => app.commandUrl(...a);
const onRegistryChange = (...a) => app.onRegistryChange(...a);
const refreshState = (...a) => app.refreshState(...a);
const refreshDomainState = (...a) => app.refreshDomainState(...a);
const REGISTRY_ACTIONS = new Set(['upsert_provider', 'remove_provider', 'upsert_model', 'remove_model', 'set_core_model', 'probe_model_tools', 'upsert_agent', 'remove_agent', 'set_settings']);
const MODULE_ACTIONS = new Set(['set_module_enabled', 'set_service_enabled', 'set_module_config', 'reset_module_config', 'trust_module', 'untrust_module']);
const isConflictText = (e) => { const m = String((e && e.message) || e || ''); return m.includes('版本已变化') || m.includes('已在外部修改') || m.includes('请刷新后重试'); };
const $ = (sel) => doc.querySelector(sel);

let modalLayers = [];

function detachNode(n) {
  if (!n) return;
  if (n.parentNode && n.parentNode.removeChild) n.parentNode.removeChild(n);
  else if (typeof n.remove === 'function') n.remove();
}

/** 关掉这一层及其上面的所有层；closeModal 就是从最底层开始关。 */
function closeModalLayer(layer) {
  const at = modalLayers.indexOf(layer);
  if (at < 0) return;
  while (modalLayers.length > at) {
    const top = modalLayers.pop();
    if (top.unbind) top.unbind();
    for (const off of top.disposers.splice(0)) {
      try { off(); } catch (e) { console.warn("退订失败：", e); }
    }
    detachNode(top.overlay);
  }
  const root = $('#modal-root');
  if (!modalLayers.length) {
    root.innerHTML = '';
    root.className = 'modal-root';
  }
}

/** 关掉所有弹层（原有 closeModal 的语义）。 */
function closeModal() {
  if (!modalLayers.length) {
    const root = $('#modal-root');
    if (root) { root.innerHTML = ''; root.className = 'modal-root'; }
    return;
  }
  closeModalLayer(modalLayers[0]);
}

/** 叠一层（没有下层时就是普通弹层）。返回的 ctx.close 只关自己这一层。 */
function openModalLayer(title, build, wide) {
  const root = $('#modal-root');
  root.className = 'modal-root open';
  const overlay = doc.createElement('div'); overlay.className = 'modal-overlay';
  const panel = doc.createElement('div'); panel.className = 'modal-panel' + (wide ? ' wide' : '');
  const head = doc.createElement('div'); head.className = 'modal-head';
  const h = doc.createElement('div'); h.className = 'modal-title'; h.textContent = title;
  const close = ui.iconButton({ icon: 'close', label: '关闭', cls: 'modal-close' });
  const layer = { overlay, disposers: [], unbind: null };
  const closeThis = () => closeModalLayer(layer);
  close.onclick = closeThis;
  head.appendChild(h); head.appendChild(close);
  const body = doc.createElement('div'); body.className = 'modal-body';
  const msg = doc.createElement('div'); msg.className = 'modal-msg';
  // 操作区固定在弹层底部：正文再长也不把「创建」推到首屏之外。
  const foot = doc.createElement('div'); foot.className = 'modal-foot';
  panel.appendChild(head); panel.appendChild(body); panel.appendChild(msg); panel.appendChild(foot);
  overlay.appendChild(panel);
  root.appendChild(overlay);
  layer.unbind = ui.bindDismiss(overlay, panel, closeThis);
  modalLayers.push(layer);
  const ctx = {
    body,
    foot,
    // 视图打开时的基线版本：写动作不从未知的最新全局值现取；表单可显式带上渲染时的版本。
    formDirty: false,
    registryBase: { version: state.registryVersion, error: state.registryError },
    modulesBase: { version: state.modulesVersion, error: state.modulesError },
    captureRegistryVersion: () => state.registryVersion,
    captureModulesVersion: () => state.modulesVersion,
    syncRegistryBaseline: () => { ctx.registryBase = { version: state.registryVersion, error: state.registryError }; return ctx.registryBase; },
    syncModulesBaseline: () => { ctx.modulesBase = { version: state.modulesVersion, error: state.modulesError }; return ctx.modulesBase; },
    lastFailed: null,
    setMsg: (t, isErr) => {
      msg.textContent = t || '';
      msg.className = isErr ? 'modal-msg err' : 'modal-msg';
      if (isErr && isConflictText(t) && ctx.lastFailed) {
        const retryBtn = doc.createElement('button');
        retryBtn.type = 'button';
        retryBtn.className = 'btn conflict-retry-btn';
        retryBtn.textContent = '刷新并重试';
        retryBtn.onclick = () => { ctx.retryConflict().catch(() => {}); };
        msg.appendChild(retryBtn);
      }
    },
    close: closeThis,
    // 订阅登记处变化；关层时统一退订。
    onRegistryChange: (fn) => {
      const off = onRegistryChange(fn);
      layer.disposers.push(off);
      return off;
    },
    onModulesChange: (fn) => {
      const off = app.onModulesChange ? app.onModulesChange(fn) : () => {};
      layer.disposers.push(off);
      return off;
    },
    // 动作写入口：登记处 / 模块动作自动带视图基线 expected_version；成功后只按域刷新。
    mutate: async (action, rawBody) => {
      let body = rawBody;
      const isModuleAction = MODULE_ACTIONS.has(action)
        || (action === 'control_resident' && body && (body.action === 'enable' || body.action === 'disable'));
      if (REGISTRY_ACTIONS.has(action)) {
        if (state.registryError) {
          const err = new Error('登记处配置非法，写动作已停用：请先修复配置并刷新（' + state.registryError + '）');
          throw err;
        }
        if (body && typeof body === 'object' && body.expected_version === undefined) {
          body = { ...body, expected_version: ctx.registryBase.version };
        }
      } else if (isModuleAction) {
        if (state.modulesError) {
          const err = new Error('模块清单 / 状态文件非法，写动作已停用：请先修复配置并刷新（' + state.modulesError + '）');
          throw err;
        }
        if (body && typeof body === 'object' && body.expected_version === undefined) {
          body = { ...body, expected_version: ctx.modulesBase.version };
        }
      }
      try {
        const out = await api('POST', commandUrl(action), body);
        ctx.lastFailed = null;
        ctx.formDirty = false;
        if (refreshDomainState) { try { await refreshDomainState(); } catch { /* refresh failed */ } }
        else { try { await refreshState(); } catch { /* refresh failed */ } }
        ctx.syncRegistryBaseline();
        ctx.syncModulesBaseline();
        return out;
      } catch (e) {
        if (isConflictText(e)) {
          ctx.lastFailed = { action, body: rawBody };
          if (refreshDomainState) { try { await refreshDomainState(); } catch { /* 刷新失败由下一次兜底重试 */ } }
          e.versionConflict = true;
        }
        throw e;
      }
    },
    retryConflict: async () => {
      const failed = ctx.lastFailed;
      if (!failed) return null;
      ctx.setMsg('正在刷新基线并重试…');
      if (refreshDomainState) { try { await refreshDomainState(); } catch { /* 继续用已有版本 */ } }
      let body = failed.body;
      if (REGISTRY_ACTIONS.has(failed.action)) body = { ...body, expected_version: state.registryVersion };
      else if (MODULE_ACTIONS.has(failed.action) || (failed.action === 'control_resident' && body && (body.action === 'enable' || body.action === 'disable'))) {
        body = { ...body, expected_version: state.modulesVersion };
      }
      try {
        const out = await api('POST', commandUrl(failed.action), body);
        ctx.lastFailed = null;
        ctx.formDirty = false;
        if (refreshDomainState) { try { await refreshDomainState(); } catch { /* refresh failed */ } } else { try { await refreshState(); } catch { /* refresh failed */ } }
        ctx.syncRegistryBaseline();
        ctx.syncModulesBaseline();
        ctx.setMsg('已刷新基线并重试成功');
        return out;
      } catch (e) {
        if (isConflictText(e)) { ctx.lastFailed = failed; e.versionConflict = true; }
        ctx.setMsg(e.message, true);
        throw e;
      }
    },
  };
  const markDirty = () => { ctx.formDirty = true; };
  if (body.addEventListener) {
    body.addEventListener('input', markDirty);
    body.addEventListener('change', markDirty);
    body.addEventListener('click', markDirty);
  }
  // 外部更新到达：没有用户交互的弹层同步新基线；有输入则保留旧基线并在提交时按冲突处理。
  ctx.onRegistryChange(() => {
    if (!ctx.formDirty) ctx.registryBase = { version: state.registryVersion, error: state.registryError };
  });
  ctx.onModulesChange(() => {
    if (!ctx.formDirty) ctx.modulesBase = { version: state.modulesVersion, error: state.modulesError };
  });
  build(ctx);
  return ctx;
}

/** 开一层新的主弹层（保留原有替换语义）。 */
function openModal(title, build, wide) {
  closeModal();
  return openModalLayer(title, build, wide);
}

export function mount(root, deps) {
  ({ doc, api, ui, app, state } = deps);
  btn = ui.btn;
  Object.defineProperty(root, "modalLayers", { get: () => modalLayers, configurable: true, enumerable: true });
  Object.assign(root, { detachNode, closeModalLayer, closeModal, openModalLayer, openModal });
}
